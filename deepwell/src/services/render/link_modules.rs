/*
 * services/render/link_modules.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

use super::compat::CompatHtmlFragments;
use super::list_pages::list_pages_pager_window;
use super::runtime_modules::MemberGatedModuleAccess;
use super::runtime_page_queries::{ViewablePageRef, view_decisions_for_scanned_pages};
use super::service::{
    RenderService, escape_list_pages_html_attr, escape_list_pages_html_text,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Reference, Resource};
use crate::utils::get_category_name;
use ftml::settings::WikitextSettings;
use regex::Regex;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, LazyLock};

const WANTED_PAGES_PER_PAGE: usize = 50;
const MAX_WANTED_PAGES_MODULE_SOURCE_ROWS: usize = 10_000;
const WANTED_PAGES_MODULE_QUERY_LIMIT: usize = MAX_WANTED_PAGES_MODULE_SOURCE_ROWS + 1;
const MAX_BROKEN_REDIRECTS_MODULE_SOURCE_ROWS: usize = 10_000;
const BROKEN_REDIRECTS_MODULE_QUERY_LIMIT: usize =
    MAX_BROKEN_REDIRECTS_MODULE_SOURCE_ROWS + 1;

pub(super) static ORPHANED_PAGES_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+OrphanedPages(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .unwrap()
});
pub(super) static WANTED_PAGES_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+WantedPages(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .unwrap()
});
pub(super) static BROKEN_REDIRECTS_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+BrokenRedirects(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .unwrap()
});

#[derive(Debug, FromQueryResult)]
struct LinkModulePage {
    page_id: i64,
    page_category_id: i64,
    slug: String,
    title: String,
}

#[derive(Debug, FromQueryResult)]
struct WantedPagesModuleSourceRow {
    to_page_slug: String,
    page_id: i64,
    page_category_id: i64,
    slug: String,
    title: String,
}

#[derive(Debug)]
struct WantedPagesModuleTarget {
    slug: String,
    sources: Vec<LinkModulePage>,
}

#[derive(Debug)]
struct BrokenRedirectsModuleTarget {
    slug: String,
    sources: Vec<LinkModulePage>,
}

#[derive(Default)]
struct LinkModulePagesCache {
    orphaned: Option<Arc<Vec<LinkModulePage>>>,
    wanted_initialized: bool,
    wanted: Option<Arc<Vec<WantedPagesModuleTarget>>>,
    broken_redirects_initialized: bool,
    broken_redirects: Option<Arc<Vec<BrokenRedirectsModuleTarget>>>,
}

impl LinkModulePagesCache {
    async fn get_or_init_orphaned<F, Fut>(
        &mut self,
        load: F,
    ) -> Result<Arc<Vec<LinkModulePage>>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<LinkModulePage>>>,
    {
        if let Some(pages) = self.orphaned.as_ref() {
            return Ok(Arc::clone(pages));
        }

        let pages = Arc::new(load().await?);
        self.orphaned = Some(Arc::clone(&pages));
        Ok(pages)
    }

    async fn get_or_init_wanted<F, Fut>(
        &mut self,
        load: F,
    ) -> Result<Option<Arc<Vec<WantedPagesModuleTarget>>>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Option<Vec<WantedPagesModuleTarget>>>>,
    {
        if self.wanted_initialized {
            return Ok(self.wanted.as_ref().map(Arc::clone));
        }

        let targets = load().await?;
        self.wanted_initialized = true;
        if let Some(targets) = targets {
            self.wanted = Some(Arc::new(targets));
        }
        Ok(self.wanted.as_ref().map(Arc::clone))
    }

    async fn get_or_init_broken_redirects<F, Fut>(
        &mut self,
        load: F,
    ) -> Result<Option<Arc<Vec<BrokenRedirectsModuleTarget>>>>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Option<Vec<BrokenRedirectsModuleTarget>>>>,
    {
        if self.broken_redirects_initialized {
            return Ok(self.broken_redirects.as_ref().map(Arc::clone));
        }

        let targets = load().await?;
        self.broken_redirects_initialized = true;
        if let Some(targets) = targets {
            self.broken_redirects = Some(Arc::new(targets));
        }
        Ok(self.broken_redirects.as_ref().map(Arc::clone))
    }
}

fn wanted_pages_scan_exceeded(row_count: usize) -> bool {
    row_count > MAX_WANTED_PAGES_MODULE_SOURCE_ROWS
}

fn broken_redirects_scan_exceeded(row_count: usize) -> bool {
    row_count > MAX_BROKEN_REDIRECTS_MODULE_SOURCE_ROWS
}

fn orphaned_pages_module_sql(current_site_id: i64) -> String {
    format!(
        "SELECT p.page_id, p.page_category_id, p.slug, pr.title \
         FROM page p \
         JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
         WHERE p.site_id = {current_site_id} \
           AND p.deleted_at IS NULL \
           AND NOT EXISTS ( \
             SELECT 1 \
             FROM page_connection pc \
             JOIN page source_page ON source_page.page_id = pc.from_page_id \
             WHERE pc.to_page_id = p.page_id \
               AND pc.from_page_id <> p.page_id \
               AND pc.connection_type = 'link' \
               AND source_page.site_id = p.site_id \
               AND source_page.deleted_at IS NULL \
           ) \
         ORDER BY lower(pr.title), p.slug",
    )
}

async fn filter_viewable_link_module_pages(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    site_id: i64,
    rows: Vec<LinkModulePage>,
) -> Result<Vec<LinkModulePage>> {
    let references = rows
        .iter()
        .map(|row| ViewablePageRef {
            page_id: row.page_id,
            site_id,
            page_category_id: Some(row.page_category_id),
            slug: Some(row.slug.clone()),
        })
        .collect::<Vec<_>>();
    let mut category_permissions = BTreeMap::new();
    let decisions = view_decisions_for_scanned_pages(
        ctx,
        viewer_user_id,
        &references,
        &mut category_permissions,
    )
    .await?;
    Ok(rows
        .into_iter()
        .zip(decisions)
        .filter_map(|(row, viewable)| viewable.then_some(row))
        .collect())
}

fn render_orphaned_pages_module_box(pages: &[LinkModulePage]) -> String {
    let mut output = String::from("\n<h1>List of orphaned pages</h1>\n\n");

    for page in pages {
        output.push_str("\t\t\t<a href=\"/");
        output.push_str(&escape_list_pages_html_attr(&page.slug));
        output.push_str(r#"">"#);
        output.push_str(&escape_list_pages_html_text(&page.title));
        output.push_str(r#"</a> <span style="color: #999">("#);
        output.push_str(&escape_list_pages_html_text(&page.slug));
        output.push_str(")</span>\n\t\t<br/>\n");
    }

    output.push_str("\t\n");
    output
}

fn render_wanted_pages_module_box(targets: &[WantedPagesModuleTarget]) -> String {
    let page_count = targets.len().div_ceil(WANTED_PAGES_PER_PAGE).max(1);
    let paginated = page_count > 1;
    let mut output = String::from("\n        <div class=\"wanted-pages-module\">\n\n\n");

    if paginated {
        push_wanted_pages_pager(&mut output, page_count, "            ");
    }

    output.push_str(concat!(
        "    <table class=\"form grid\" style=\"margin: 1em auto;\">\n",
        "        <tr>\n",
        "            <th>\n",
        "                Linked from            </th>\n",
        "            <th>\n",
        "                Linked to (wanted page name)            </th>\n",
        "        </tr>\n",
    ));

    for target in targets.iter().take(WANTED_PAGES_PER_PAGE) {
        output.push_str(concat!(
            "                    <tr>\n",
            "                <td>\n",
        ));
        for source in &target.sources {
            output.push_str("                                            <a href=\"/");
            output.push_str(&escape_list_pages_html_attr(&source.slug));
            output.push_str("\">");
            output.push_str(&escape_list_pages_html_text(&source.title));
            output.push_str("</a><br/>\n");
        }
        output.push_str(concat!(
            "                                    </td>\n",
            "                <td>\n",
            "                    <a href=\"/",
        ));
        output.push_str(&escape_list_pages_html_attr(&target.slug));
        output.push_str("\" class=\"newpage\">");
        output.push_str(&escape_list_pages_html_text(&target.slug));
        output.push_str(concat!(
            "</a>\n",
            "                </td>\n",
            "            </tr>\n",
        ));
    }

    output.push_str("            </table>\n\n");
    if paginated {
        output.push_str("                ");
        push_wanted_pages_pager(&mut output, page_count, "");
    }
    output.push_str("    </div> \n");
    output
}

fn render_broken_redirects_module_box(targets: &[BrokenRedirectsModuleTarget]) -> String {
    let mut output = String::from(
        "\n        <div class=\"broken-redirects-module\">\n            <h1>List of broken redirects</h1>\n",
    );
    output.push_str(concat!(
        "    <table class=\"form grid\" style=\"margin: 1em auto;\">\n",
        "        <tr>\n",
        "            <th>\n",
        "                Redirected from            </th>\n",
        "            <th>\n",
        "                Broken destination            </th>\n",
        "        </tr>\n",
    ));

    for target in targets {
        output.push_str(concat!(
            "                    <tr>\n",
            "                <td>\n",
        ));
        for source in &target.sources {
            output.push_str("                                            <a href=\"/");
            output.push_str(&escape_list_pages_html_attr(&source.slug));
            output.push_str("\">");
            output.push_str(&escape_list_pages_html_text(&source.title));
            output.push_str("</a><br/>\n");
        }
        output.push_str(concat!(
            "                                    </td>\n",
            "                <td>\n",
            "                    <a href=\"/",
        ));
        output.push_str(&escape_list_pages_html_attr(&target.slug));
        output.push_str("\" class=\"newpage\">");
        output.push_str(&escape_list_pages_html_text(&target.slug));
        output.push_str(concat!(
            "</a>\n",
            "                </td>\n",
            "            </tr>\n",
        ));
    }

    output.push_str("            </table>\n    </div> \n");
    output
}

fn push_wanted_pages_pager(output: &mut String, page_count: usize, prefix: &str) {
    output.push_str(prefix);
    output.push_str(r#"<div class="pager"><span class="pager-no">page 1 of "#);
    output.push_str(&page_count.to_string());
    output.push_str(r#"</span><span class="current">1</span>"#);

    let mut previous = 0;
    for page in list_pages_pager_window(1, page_count) {
        if previous != 0 && page > previous + 1 {
            output.push_str(r#"<span class="dots">...</span>"#);
        }
        if page != 1 {
            push_wanted_pages_pager_target(output, page, &page.to_string());
        }
        previous = page;
    }
    if page_count > 1 {
        push_wanted_pages_pager_target(output, 2, "next &raquo;");
    }
    output.push_str("</div>\n    \n\n");
}

fn push_wanted_pages_pager_target(output: &mut String, page: usize, label: &str) {
    output.push_str(
        r#"<span class="target"><a href="javascript:;" onclick="WIKIDOT.modules.WantedPagesModule.updateList("#,
    );
    output.push_str(&page.to_string());
    output.push_str(", this)\">");
    output.push_str(label);
    output.push_str("</a></span>");
}

async fn broken_redirect_target_viewable(
    ctx: &ServiceContext<'_>,
    viewer_user_id: Option<i64>,
    site_id: i64,
    slug: &str,
    category_permissions: &mut HashMap<String, bool>,
) -> Result<bool> {
    if PermissionService::slug_targets_reserved_admin_page(slug) {
        return PermissionService::check_user_can_access_admin(
            ctx,
            viewer_user_id,
            site_id,
        )
        .await;
    }

    let category_slug = get_category_name(slug);
    if let Some(viewable) = category_permissions.get(category_slug) {
        return Ok(*viewable);
    }

    let viewable = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: viewer_user_id,
            site_id,
            page_reference: None,
        },
        Permission {
            resource_type: Resource::Page,
            resource_category: Some(Reference::Slug(Cow::Borrowed(category_slug))),
            action: Action::View,
        },
    )
    .await?;
    category_permissions.insert(category_slug.to_owned(), viewable);
    Ok(viewable)
}

impl RenderService {
    pub(super) async fn expand_link_listing_modules(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        settings: &WikitextSettings,
        current_site_id: Option<i64>,
        member_gated_module_access: &MemberGatedModuleAccess,
        compat_html: &mut CompatHtmlFragments,
    ) -> Result<String> {
        if !settings.enable_page_syntax {
            return Ok(wikitext);
        }

        let Some(current_site_id) = current_site_id else {
            return Ok(wikitext);
        };

        if !ORPHANED_PAGES_MODULE_REGEX.is_match(&wikitext)
            && !WANTED_PAGES_MODULE_REGEX.is_match(&wikitext)
            && !BROKEN_REDIRECTS_MODULE_REGEX.is_match(&wikitext)
        {
            return Ok(wikitext);
        }

        let member_gated_modules_visible =
            member_gated_module_access.visible(ctx).await?;
        let mut pages_cache = LinkModulePagesCache::default();
        let wikitext = Self::expand_orphaned_pages_modules(
            ctx,
            wikitext,
            current_site_id,
            member_gated_modules_visible,
            compat_html,
            &mut pages_cache,
        )
        .await?;
        let wikitext = Self::expand_wanted_pages_modules(
            ctx,
            wikitext,
            current_site_id,
            member_gated_modules_visible,
            compat_html,
            &mut pages_cache,
        )
        .await?;
        Self::expand_broken_redirects_modules(
            ctx,
            wikitext,
            current_site_id,
            member_gated_module_access.viewer_user_id(),
            member_gated_modules_visible,
            compat_html,
            &mut pages_cache,
        )
        .await
    }

    async fn expand_orphaned_pages_modules(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        current_site_id: i64,
        member_gated_modules_visible: bool,
        compat_html: &mut CompatHtmlFragments,
        pages_cache: &mut LinkModulePagesCache,
    ) -> Result<String> {
        if !ORPHANED_PAGES_MODULE_REGEX.is_match(&wikitext) {
            return Ok(wikitext);
        }
        let mut expanded = String::with_capacity(wikitext.len());
        let mut cursor = 0;

        for captures in ORPHANED_PAGES_MODULE_REGEX.captures_iter(&wikitext) {
            let mtch = captures.get(0).unwrap();
            expanded.push_str(&wikitext[cursor..mtch.start()]);

            if Self::is_inside_wikidot_literal_region(&wikitext, mtch.start()) {
                expanded.push_str(mtch.as_str());
                cursor = mtch.end();
                continue;
            }
            if !member_gated_modules_visible {
                cursor = mtch.end();
                continue;
            }

            let pages = pages_cache
                .get_or_init_orphaned(|| {
                    Self::load_orphaned_pages_module_pages(ctx, current_site_id)
                })
                .await?;
            expanded.push_str(
                &compat_html
                    .push_block_html(render_orphaned_pages_module_box(pages.as_ref())),
            );
            cursor = mtch.end();
        }

        expanded.push_str(&wikitext[cursor..]);
        Ok(expanded)
    }

    async fn expand_wanted_pages_modules(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        current_site_id: i64,
        member_gated_modules_visible: bool,
        compat_html: &mut CompatHtmlFragments,
        pages_cache: &mut LinkModulePagesCache,
    ) -> Result<String> {
        if !WANTED_PAGES_MODULE_REGEX.is_match(&wikitext) {
            return Ok(wikitext);
        }
        let mut expanded = String::with_capacity(wikitext.len());
        let mut cursor = 0;

        for captures in WANTED_PAGES_MODULE_REGEX.captures_iter(&wikitext) {
            let mtch = captures.get(0).unwrap();
            expanded.push_str(&wikitext[cursor..mtch.start()]);

            if Self::is_inside_wikidot_literal_region(&wikitext, mtch.start()) {
                expanded.push_str(mtch.as_str());
                cursor = mtch.end();
                continue;
            }
            if !member_gated_modules_visible {
                cursor = mtch.end();
                continue;
            }

            let Some(targets) = pages_cache
                .get_or_init_wanted(|| {
                    Self::load_wanted_pages_module_targets(ctx, current_site_id)
                })
                .await?
            else {
                expanded.push_str(mtch.as_str());
                cursor = mtch.end();
                continue;
            };
            expanded.push_str(
                &compat_html
                    .push_block_html(render_wanted_pages_module_box(targets.as_ref())),
            );
            cursor = mtch.end();
        }

        expanded.push_str(&wikitext[cursor..]);
        Ok(expanded)
    }

    async fn expand_broken_redirects_modules(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        current_site_id: i64,
        viewer_user_id: Option<i64>,
        member_gated_modules_visible: bool,
        compat_html: &mut CompatHtmlFragments,
        pages_cache: &mut LinkModulePagesCache,
    ) -> Result<String> {
        if !BROKEN_REDIRECTS_MODULE_REGEX.is_match(&wikitext) {
            return Ok(wikitext);
        }
        let mut expanded = String::with_capacity(wikitext.len());
        let mut cursor = 0;

        for captures in BROKEN_REDIRECTS_MODULE_REGEX.captures_iter(&wikitext) {
            let mtch = captures.get(0).unwrap();
            expanded.push_str(&wikitext[cursor..mtch.start()]);

            if Self::is_inside_wikidot_literal_region(&wikitext, mtch.start()) {
                expanded.push_str(mtch.as_str());
                cursor = mtch.end();
                continue;
            }
            if !member_gated_modules_visible {
                cursor = mtch.end();
                continue;
            }

            let Some(targets) = pages_cache
                .get_or_init_broken_redirects(|| {
                    Self::load_broken_redirects_module_targets(
                        ctx,
                        current_site_id,
                        viewer_user_id,
                    )
                })
                .await?
            else {
                expanded.push_str(mtch.as_str());
                cursor = mtch.end();
                continue;
            };
            expanded.push_str(
                &compat_html.push_block_html(render_broken_redirects_module_box(
                    targets.as_ref(),
                )),
            );
            cursor = mtch.end();
        }

        expanded.push_str(&wikitext[cursor..]);
        Ok(expanded)
    }

    async fn load_broken_redirects_module_targets(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
        viewer_user_id: Option<i64>,
    ) -> Result<Option<Vec<BrokenRedirectsModuleTarget>>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load BrokenRedirects module rows for site ID {}",
                    current_site_id,
                ),
                ErrorType::Render,
            )
        };
        ctx.note_link_graph_read();
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "SELECT to_page_slug, page_id, page_category_id, slug, title                  FROM (                    SELECT pcm.to_page_slug AS to_page_slug, p.page_id AS page_id,                           p.page_category_id AS page_category_id, p.slug AS slug, pr.title AS title                    FROM page_connection_missing pcm                    JOIN page p ON p.page_id = pcm.from_page_id                    JOIN page_revision pr ON pr.revision_id = p.latest_revision_id                    WHERE pcm.to_site_id = {current_site_id}                      AND pcm.connection_type = 'redirect'                      AND p.site_id = {current_site_id}                      AND p.deleted_at IS NULL                    UNION ALL                    SELECT target_page.slug AS to_page_slug, p.page_id AS page_id,                           p.page_category_id AS page_category_id, p.slug AS slug, pr.title AS title                    FROM page_connection pc                    JOIN page p ON p.page_id = pc.from_page_id                    JOIN page target_page ON target_page.page_id = pc.to_page_id                    JOIN page_revision pr ON pr.revision_id = p.latest_revision_id                    WHERE pc.connection_type = 'redirect'                      AND p.site_id = {current_site_id}                      AND p.deleted_at IS NULL                      AND target_page.site_id = {current_site_id}                      AND target_page.deleted_at IS NOT NULL                  ) redirect_rows                  WHERE NOT EXISTS (                    SELECT 1                    FROM page existing_page                    WHERE existing_page.site_id = {current_site_id}                      AND existing_page.slug = redirect_rows.to_page_slug                      AND existing_page.deleted_at IS NULL                  )                  ORDER BY lower(to_page_slug), to_page_slug, lower(title), slug                  LIMIT {BROKEN_REDIRECTS_MODULE_QUERY_LIMIT}",
            ),
        );

        let rows = WantedPagesModuleSourceRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;
        if broken_redirects_scan_exceeded(rows.len()) {
            return Ok(None);
        }

        let source_rows = rows
            .iter()
            .map(|row| {
                (
                    row.page_id,
                    LinkModulePage {
                        page_id: row.page_id,
                        page_category_id: row.page_category_id,
                        slug: row.slug.clone(),
                        title: row.title.clone(),
                    },
                )
            })
            .collect::<BTreeMap<_, _>>()
            .into_values()
            .collect();
        let viewable_sources = filter_viewable_link_module_pages(
            ctx,
            viewer_user_id,
            current_site_id,
            source_rows,
        )
        .await
        .or_raise(make_error)?;
        let viewable_source_ids = viewable_sources
            .into_iter()
            .map(|row| row.page_id)
            .collect::<HashSet<_>>();

        let mut target_category_permissions = HashMap::new();
        let mut grouped: BTreeMap<String, BTreeMap<i64, LinkModulePage>> =
            BTreeMap::new();
        for row in rows {
            if !viewable_source_ids.contains(&row.page_id)
                || !broken_redirect_target_viewable(
                    ctx,
                    viewer_user_id,
                    current_site_id,
                    &row.to_page_slug,
                    &mut target_category_permissions,
                )
                .await
                .or_raise(make_error)?
            {
                continue;
            }
            grouped.entry(row.to_page_slug).or_default().insert(
                row.page_id,
                LinkModulePage {
                    page_id: row.page_id,
                    page_category_id: row.page_category_id,
                    slug: row.slug,
                    title: row.title,
                },
            );
        }

        let mut targets = grouped
            .into_iter()
            .map(|(slug, sources)| {
                let mut sources = sources.into_values().collect::<Vec<_>>();
                sources.sort_by(compare_link_module_pages_by_title);
                BrokenRedirectsModuleTarget { slug, sources }
            })
            .collect::<Vec<_>>();
        targets.sort_by(|left, right| compare_case_folded(&left.slug, &right.slug));
        Ok(Some(targets))
    }

    async fn load_orphaned_pages_module_pages(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
    ) -> Result<Vec<LinkModulePage>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load OrphanedPages module rows for site ID {}",
                    current_site_id,
                ),
                ErrorType::Render,
            )
        };
        ctx.note_link_graph_read();
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            orphaned_pages_module_sql(current_site_id),
        );

        let rows = LinkModulePage::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;
        filter_viewable_link_module_pages(ctx, None, current_site_id, rows)
            .await
            .or_raise(make_error)
    }

    async fn load_wanted_pages_module_targets(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
    ) -> Result<Option<Vec<WantedPagesModuleTarget>>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load WantedPages module rows for site ID {}",
                    current_site_id,
                ),
                ErrorType::Render,
            )
        };
        ctx.note_link_graph_read();
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "SELECT pcm.to_page_slug, p.page_id, p.page_category_id, p.slug, pr.title \
                 FROM page_connection_missing pcm \
                 JOIN page p ON p.page_id = pcm.from_page_id \
                 JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
                 WHERE pcm.to_site_id = {current_site_id} \
                   AND pcm.connection_type = 'link' \
                   AND p.site_id = {current_site_id} \
                   AND p.deleted_at IS NULL \
                   AND NOT EXISTS ( \
                     SELECT 1 \
                     FROM page existing_page \
                     WHERE existing_page.site_id = pcm.to_site_id \
                       AND existing_page.slug = pcm.to_page_slug \
                       AND existing_page.deleted_at IS NULL \
                   ) \
                 ORDER BY lower(pcm.to_page_slug), pcm.to_page_slug, lower(pr.title), p.slug \
                 LIMIT {WANTED_PAGES_MODULE_QUERY_LIMIT}",
            ),
        );

        let rows = WantedPagesModuleSourceRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;
        if wanted_pages_scan_exceeded(rows.len()) {
            return Ok(None);
        }

        let mut permission_cache = HashMap::new();
        let mut grouped: BTreeMap<String, Vec<LinkModulePage>> = BTreeMap::new();
        for row in rows {
            let anonymously_viewable = match permission_cache.get(&row.page_id) {
                Some(viewable) => *viewable,
                None => {
                    // The reserved `_admin` page is gated on Site/Edit,
                    // not on the page view grant its category carries.
                    let viewable =
                        if PermissionService::slug_targets_reserved_admin_page(&row.slug)
                        {
                            PermissionService::check_user_can_access_admin(
                                ctx,
                                None,
                                current_site_id,
                            )
                            .await
                            .or_raise(make_error)?
                        } else {
                            PermissionService::check_user_can(
                                ctx,
                                &CheckPermissionContext {
                                    user_id: None,
                                    site_id: current_site_id,
                                    page_reference: Some(Reference::Id(row.page_id)),
                                },
                                Permission {
                                    resource_type: Resource::Page,
                                    resource_category: Some(Reference::Id(
                                        row.page_category_id,
                                    )),
                                    action: Action::View,
                                },
                            )
                            .await
                            .or_raise(make_error)?
                        };
                    permission_cache.insert(row.page_id, viewable);
                    viewable
                }
            };

            if anonymously_viewable {
                grouped
                    .entry(row.to_page_slug)
                    .or_default()
                    .push(LinkModulePage {
                        page_id: row.page_id,
                        page_category_id: row.page_category_id,
                        slug: row.slug,
                        title: row.title,
                    });
            }
        }

        let mut targets = grouped
            .into_iter()
            .map(|(slug, mut sources)| {
                sources.sort_by(compare_link_module_pages_by_title);
                WantedPagesModuleTarget { slug, sources }
            })
            .collect::<Vec<_>>();
        targets.sort_by(|left, right| compare_case_folded(&left.slug, &right.slug));
        Ok(Some(targets))
    }
}

fn compare_link_module_pages_by_title(
    left: &LinkModulePage,
    right: &LinkModulePage,
) -> Ordering {
    compare_case_folded(&left.title, &right.title)
        .then_with(|| left.slug.cmp(&right.slug))
}

fn compare_case_folded(left: &str, right: &str) -> Ordering {
    left.to_ascii_lowercase()
        .cmp(&right.to_ascii_lowercase())
        .then_with(|| left.cmp(right))
}

#[cfg(test)]
mod tests {
    use super::{
        BROKEN_REDIRECTS_MODULE_REGEX, BrokenRedirectsModuleTarget, LinkModulePage,
        LinkModulePagesCache, MAX_BROKEN_REDIRECTS_MODULE_SOURCE_ROWS,
        MAX_WANTED_PAGES_MODULE_SOURCE_ROWS, ORPHANED_PAGES_MODULE_REGEX,
        WANTED_PAGES_MODULE_REGEX, WantedPagesModuleTarget,
        broken_redirects_scan_exceeded, orphaned_pages_module_sql,
        push_wanted_pages_pager, render_broken_redirects_module_box,
        render_orphaned_pages_module_box, render_wanted_pages_module_box,
        wanted_pages_scan_exceeded,
    };

    #[test]
    fn orphaned_pages_box_matches_live_wikidot_rows() {
        let html = render_orphaned_pages_module_box(&[LinkModulePage {
            page_id: 1,
            page_category_id: 1,
            slug: "example-page".to_owned(),
            title: "Example Page".to_owned(),
        }]);

        assert_eq!(
            html,
            concat!(
                "\n<h1>List of orphaned pages</h1>\n\n",
                "\t\t\t<a href=\"/example-page\">Example Page</a> ",
                "<span style=\"color: #999\">(example-page)</span>\n",
                "\t\t<br/>\n\t\n",
            ),
        );
    }

    #[test]
    fn wanted_pages_box_matches_live_wikidot_table() {
        let html = render_wanted_pages_module_box(&[WantedPagesModuleTarget {
            slug: "missing-page".to_owned(),
            sources: vec![LinkModulePage {
                page_id: 1,
                page_category_id: 1,
                slug: "source-page".to_owned(),
                title: "Source Page".to_owned(),
            }],
        }]);

        assert!(html.contains(r#"<div class="wanted-pages-module">"#));
        assert!(html.contains(r#"<table class="form grid" style="margin: 1em auto;">"#));
        assert!(html.contains("Linked from"));
        assert!(html.contains(r#"<a href="/source-page">Source Page</a><br/>"#));
        assert!(
            html.contains(r#"<a href="/missing-page" class="newpage">missing-page</a>"#)
        );
        assert!(!html.contains(r#"<div class="pager">"#));
    }

    #[test]
    fn broken_redirects_module_recognition_requires_the_exact_name() {
        for source in [
            "[[module BrokenRedirects]]",
            "[[module brokenredirects]]",
            "[[module BrokenRedirects unexpected=\"yes\"]]",
        ] {
            assert!(BROKEN_REDIRECTS_MODULE_REGEX.is_match(source), "{source}",);
        }

        for source in [
            "[[module BrokenRedirectsTrash]]",
            "[[module BrokenRedirects/extra]]",
            "[[module BrokenRedirects!]]",
            "[[moduleBrokenRedirects]]",
            "[[module BrokenRedirects\n]]",
        ] {
            assert!(!BROKEN_REDIRECTS_MODULE_REGEX.is_match(source), "{source}",);
        }
    }

    #[test]
    fn link_listing_modules_require_line_start_exact_name_and_line_end() {
        let regexes = [
            &ORPHANED_PAGES_MODULE_REGEX,
            &WANTED_PAGES_MODULE_REGEX,
            &BROKEN_REDIRECTS_MODULE_REGEX,
        ];
        let names = ["OrphanedPages", "WantedPages", "BrokenRedirects"];
        for (regex, name) in regexes.iter().zip(names) {
            for valid in [
                format!("[[module {name}]]"),
                format!("[[module {name} arg=\"x\"]]\nnext"),
                format!("before\n[[module {name}]]  \nnext"),
                format!("[[module {name}]]\r\nnext"),
            ] {
                assert!(regex.is_match(&valid), "{valid}");
            }
            for invalid in [
                format!("See [[module {name}]] here."),
                format!(" [[module {name}]]"),
                format!("[[module {name}]] trailing"),
                format!("[[module {name}Foo]]"),
                format!("[[module{name}]]"),
            ] {
                assert!(!regex.is_match(&invalid), "{invalid}");
            }
        }
    }

    #[test]
    fn broken_redirects_box_escapes_sources_and_targets() {
        let html = render_broken_redirects_module_box(&[BrokenRedirectsModuleTarget {
            slug: "missing-<page>".to_owned(),
            sources: vec![LinkModulePage {
                page_id: 1,
                page_category_id: 1,
                slug: "source-<page>".to_owned(),
                title: "Source <Page>".to_owned(),
            }],
        }]);

        assert!(html.contains(r#"<div class="broken-redirects-module">"#));
        assert!(html.contains("List of broken redirects"));
        assert!(html.contains("Redirected from"));
        assert!(html.contains("Broken destination"));
        assert!(
            html.contains(
                r#"<a href="/source-&lt;page&gt;">Source &lt;Page&gt;</a><br/>"#
            )
        );
        assert!(
            html.contains(
                r#"<a href="/missing-&lt;page&gt;" class="newpage">missing-&lt;page&gt;</a>"#
            ),
            "{html}",
        );
    }

    #[test]
    fn broken_redirects_keep_the_source_bound() {
        assert!(!broken_redirects_scan_exceeded(
            MAX_BROKEN_REDIRECTS_MODULE_SOURCE_ROWS
        ));
        assert!(broken_redirects_scan_exceeded(
            MAX_BROKEN_REDIRECTS_MODULE_SOURCE_ROWS + 1
        ));
    }

    #[tokio::test]
    async fn repeated_link_modules_reuse_the_same_render_results() {
        let mut cache = LinkModulePagesCache::default();

        let first = cache
            .get_or_init_orphaned(|| async { Ok(Vec::new()) })
            .await
            .expect("the first orphaned-pages load should succeed");
        let second = cache
            .get_or_init_orphaned(|| async {
                panic!("a cached orphaned-pages result must not query again")
            })
            .await
            .expect("the cached orphaned-pages load should succeed");

        assert!(first.is_empty());
        assert!(second.is_empty());
    }

    #[test]
    fn wanted_pages_pager_matches_the_live_windowed_pager() {
        let mut pager = String::new();
        push_wanted_pages_pager(&mut pager, 55, "            ");

        assert_eq!(
            pager,
            concat!(
                "            ",
                r#"<div class="pager"><span class="pager-no">page 1 of 55</span>"#,
                r#"<span class="current">1</span>"#,
                r#"<span class="target"><a href="javascript:;" onclick="WIKIDOT.modules.WantedPagesModule.updateList(2, this)">2</a></span>"#,
                r#"<span class="target"><a href="javascript:;" onclick="WIKIDOT.modules.WantedPagesModule.updateList(3, this)">3</a></span>"#,
                r#"<span class="dots">...</span>"#,
                r#"<span class="target"><a href="javascript:;" onclick="WIKIDOT.modules.WantedPagesModule.updateList(54, this)">54</a></span>"#,
                r#"<span class="target"><a href="javascript:;" onclick="WIKIDOT.modules.WantedPagesModule.updateList(55, this)">55</a></span>"#,
                r#"<span class="target"><a href="javascript:;" onclick="WIKIDOT.modules.WantedPagesModule.updateList(2, this)">next &raquo;</a></span>"#,
                "</div>\n    \n\n",
            ),
        );
        assert!(!pager.contains("updateList(4, this)"), "{pager}");
        assert!(!pager.contains("updateList(53, this)"), "{pager}");
    }

    #[test]
    fn wanted_pages_pager_keeps_a_short_pager_unwindowed() {
        let mut pager = String::new();
        push_wanted_pages_pager(&mut pager, 3, "");

        for page in 2..=3 {
            assert!(
                pager.contains(&format!(
                    "WantedPagesModule.updateList({page}, this)\">{page}</a>"
                )),
                "{pager}",
            );
        }
        assert!(!pager.contains("dots"), "{pager}");
    }

    #[test]
    fn orphaned_pages_module_loads_every_row_like_live() {
        let sql = orphaned_pages_module_sql(6000006);
        assert!(
            !sql.to_ascii_uppercase().contains("LIMIT"),
            "live renders every orphaned page, so the scan has no row cap: {sql}",
        );

        let pages = (0..3_180)
            .map(|index| LinkModulePage {
                page_id: index,
                page_category_id: 1,
                slug: format!("orphan-{index}"),
                title: format!("Orphan {index}"),
            })
            .collect::<Vec<_>>();
        let html = render_orphaned_pages_module_box(&pages);
        assert_eq!(html.matches(r#"<span style="color: #999">"#).count(), 3_180);
        assert!(html.contains(r#"<a href="/orphan-3179">"#));
    }

    #[test]
    fn link_modules_keep_the_wanted_pages_source_bound() {
        assert!(!wanted_pages_scan_exceeded(
            MAX_WANTED_PAGES_MODULE_SOURCE_ROWS
        ));
        assert!(wanted_pages_scan_exceeded(
            MAX_WANTED_PAGES_MODULE_SOURCE_ROWS + 1
        ));
    }
}
