/*
 * services/render/backlinks.rs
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
use super::service::{
    RenderService, escape_list_pages_html_attr, escape_list_pages_html_text,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use ftml::settings::WikitextSettings;
use regex::Regex;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement};
use std::collections::BTreeMap;
use std::sync::LazyLock;

pub(super) const MAX_BACKLINKS_MODULE_ROWS: usize = 500;
const BACKLINKS_MODULE_QUERY_LIMIT: usize = MAX_BACKLINKS_MODULE_ROWS + 1;

pub(super) static BACKLINKS_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+Backlinks(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .unwrap()
});

#[derive(Debug, FromQueryResult)]
pub(in crate::services::render) struct BacklinksModulePage {
    pub(in crate::services::render) page_category_id: i64,
    pub(in crate::services::render) slug: String,
    pub(in crate::services::render) title: String,
    pub(in crate::services::render) hidden: Vec<String>,
}

pub(super) fn render_backlinks_module_box(pages: &[BacklinksModulePage]) -> String {
    if pages.is_empty() {
        return "\n<div class=\"backlinks-module-box\">\n</div>\n".to_owned();
    }

    let mut output = String::from("\n<div class=\"backlinks-module-box\">\n\t\t\t<ul>");

    for page in pages {
        output.push_str("\n\t\t\t\t\t\t\t<li>\n\t\t\t\t\t\t<a href=\"/");
        output.push_str(&escape_list_pages_html_attr(&page.slug));
        output.push_str("\">");
        output.push_str(&escape_list_pages_html_text(&page.title));
        output.push_str("</a>\n\t\t\t\t\t</li>");
    }

    output.push_str("\n\t\t\t\t\t</ul>\n\t</div>\n");
    output
}

fn backlinks_scan_is_incomplete(row_count: usize) -> bool {
    row_count > MAX_BACKLINKS_MODULE_ROWS
}

impl RenderService {
    pub(super) async fn expand_backlinks_modules(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        settings: &WikitextSettings,
        current_site_id: Option<i64>,
        current_page_id: Option<i64>,
        category_view_permissions: &mut BTreeMap<(i64, Option<i64>), bool>,
        compat_html: &mut CompatHtmlFragments,
    ) -> Result<String> {
        if !settings.enable_page_syntax || !BACKLINKS_MODULE_REGEX.is_match(&wikitext) {
            return Ok(wikitext);
        }

        let Some(current_site_id) = current_site_id else {
            return Ok(wikitext);
        };

        let mut expanded = String::with_capacity(wikitext.len());
        let mut cursor = 0;
        let mut cached_pages: Option<Option<Vec<BacklinksModulePage>>> = None;

        for captures in BACKLINKS_MODULE_REGEX.captures_iter(&wikitext) {
            let mtch = captures.get(0).unwrap();
            let module = captures
                .name("module")
                .expect("a Backlinks capture always has a module invocation");
            expanded.push_str(&wikitext[cursor..mtch.start()]);

            if Self::is_inside_wikidot_literal_region(&wikitext, module.start()) {
                expanded.push_str(mtch.as_str());
                cursor = mtch.end();
                continue;
            }

            let pages: &[BacklinksModulePage] = match current_page_id {
                Some(current_page_id) => {
                    if cached_pages.is_none() {
                        cached_pages = Some(
                            Self::load_backlinks_module_pages(
                                ctx,
                                current_site_id,
                                current_page_id,
                                category_view_permissions,
                            )
                            .await?,
                        );
                    }
                    match cached_pages.as_ref().expect("pages were just loaded") {
                        Some(pages) => pages,
                        None => {
                            expanded.push_str(mtch.as_str());
                            cursor = mtch.end();
                            continue;
                        }
                    }
                }
                None => &[],
            };
            expanded.push_str(
                &compat_html.push_block_html(render_backlinks_module_box(pages)),
            );
            cursor = mtch.end();
        }

        expanded.push_str(&wikitext[cursor..]);
        Ok(expanded)
    }

    async fn load_backlinks_module_pages(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
        current_page_id: i64,
        category_view_permissions: &mut BTreeMap<(i64, Option<i64>), bool>,
    ) -> Result<Option<Vec<BacklinksModulePage>>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to load Backlinks module rows for page ID {} in site ID {}",
                    current_page_id, current_site_id,
                ),
                ErrorType::Render,
            )
        };
        ctx.note_link_graph_read();
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "SELECT p.page_category_id, p.slug, pr.title, pr.hidden \
                 FROM ( \
                     SELECT DISTINCT from_page_id \
                     FROM page_connection \
                     WHERE to_page_id = {current_page_id} \
                       AND connection_type IN ('link', 'redirect') \
                 ) pc \
                 JOIN page p ON p.page_id = pc.from_page_id \
                 JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
                 WHERE p.site_id = {current_site_id} \
                   AND p.deleted_at IS NULL \
                 ORDER BY lower(pr.title), p.slug \
                 LIMIT {BACKLINKS_MODULE_QUERY_LIMIT}",
            ),
        );

        let rows = BacklinksModulePage::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;
        if backlinks_scan_is_incomplete(rows.len()) {
            return Ok(None);
        }

        let category_ids = rows
            .iter()
            .map(|row| Some(row.page_category_id))
            .collect::<Vec<_>>();
        let anonymously_viewable =
            PermissionService::batch_check_page_view_without_page_roles(
                ctx,
                None,
                current_site_id,
                &category_ids,
                category_view_permissions,
            )
            .await
            .or_raise(make_error)?;

        let mut viewable = Vec::with_capacity(rows.len());
        for (row, anonymously_viewable) in rows.into_iter().zip(anonymously_viewable) {
            if anonymously_viewable
                && !row
                    .hidden
                    .iter()
                    .any(|field| field == "title" || field == "slug")
            {
                viewable.push(row);
            }
        }

        Ok(Some(viewable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::role_permission;
    use crate::services::render::test_support::MockViewer;
    use crate::types::{Action, Resource};
    use ftml::settings::WikitextMode;
    use sea_orm::sea_query::ArrayType;
    use sea_orm::{DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, Value};

    const MODULE: &str = "[[module Backlinks]]";
    const EMPTY_BOX: &str = "\n<div class=\"backlinks-module-box\">\n</div>\n";

    fn page_settings() -> WikitextSettings {
        WikitextSettings::from_mode(WikitextMode::Page, ftml::layout::Layout::Wikidot)
    }

    fn link_row(category_id: i64, slug: &str, title: &str, hidden: &[&str]) -> MockRow {
        let hidden = hidden.iter().map(|&field| field.into()).collect::<Vec<_>>();
        BTreeMap::from([
            ("page_category_id", category_id.into()),
            ("slug", slug.into()),
            ("title", title.into()),
            (
                "hidden",
                Value::Array(ArrayType::String, Some(Box::new(hidden))),
            ),
        ])
        .into_mock_row()
    }

    struct Expansion {
        output: Result<String>,
        statements: Vec<String>,
        read_link_graph: bool,
    }

    async fn expand(
        wikitext: &str,
        settings: &WikitextSettings,
        site_id: Option<i64>,
        page_id: Option<i64>,
        database: MockDatabase,
    ) -> Expansion {
        let ((output, read_link_graph), statements) = MockViewer::default()
            .run(database, async |ctx| {
                let mut html = CompatHtmlFragments::new(wikitext);
                let output = RenderService::expand_backlinks_modules(
                    ctx,
                    wikitext.to_owned(),
                    settings,
                    site_id,
                    page_id,
                    &mut BTreeMap::new(),
                    &mut html,
                )
                .await
                .map(|output| html.restore(&output));
                (output, ctx.link_graph_was_read())
            })
            .await;
        Expansion {
            output,
            statements,
            read_link_graph,
        }
    }

    fn mock(results: impl IntoIterator<Item = Vec<MockRow>>) -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres).append_query_results(results)
    }

    #[tokio::test]
    async fn modules_list_the_public_pages_that_link_here_from_one_scan() {
        let restricted = role_permission::Model {
            permission_id: 1,
            role_id: 9,
            site_id: 1,
            resource_type: Resource::Page,
            resource_category_id: Some(6),
            action: Action::View,
        };
        let database = mock([
            vec![
                link_row(5, "alpha", "A & B", &["comments"]),
                link_row(6, "staff:plan", "Staff plan", &[]),
                link_row(5, "secret-title", "Secret", &["title"]),
                link_row(5, "secret-slug", "Secret", &["slug"]),
                link_row(5, "news:beta", "Beta", &[]),
            ],
            vec![restricted.into_mock_row()],
        ]);
        let source =
            format!("before\n{MODULE}\nbetween\n[[module backlinks x=\"1\"]] \nafter");
        let expansion =
            expand(&source, &page_settings(), Some(1), Some(10), database).await;

        let list = concat!(
            "\n<div class=\"backlinks-module-box\">\n\t\t\t<ul>",
            "\n\t\t\t\t\t\t\t<li>\n\t\t\t\t\t\t<a href=\"/alpha\">A &amp; B</a>\n\t\t\t\t\t</li>",
            "\n\t\t\t\t\t\t\t<li>\n\t\t\t\t\t\t<a href=\"/news:beta\">Beta</a>\n\t\t\t\t\t</li>",
            "\n\t\t\t\t\t</ul>\n\t</div>\n",
        );
        assert_eq!(
            expansion.output.unwrap(),
            format!("before\n{list}\nbetween\n{list}\nafter"),
        );
        assert!(expansion.read_link_graph);
        assert_eq!(expansion.statements.len(), 2, "both modules share a scan");
        let scan = &expansion.statements[0];
        assert!(scan.contains("to_page_id = 10"), "{scan}");
        assert!(scan.contains("p.site_id = 1"), "{scan}");
        assert!(scan.contains("LIMIT 501"), "{scan}");
    }

    #[tokio::test]
    async fn an_unsaved_page_has_no_backlinks_and_asks_nothing() {
        let expansion = expand(MODULE, &page_settings(), Some(1), None, mock([])).await;
        assert_eq!(expansion.output.unwrap(), EMPTY_BOX);
        assert!(!expansion.read_link_graph);
        assert_eq!(expansion.statements, Vec::<String>::new());
    }

    #[tokio::test]
    async fn text_that_is_no_runnable_module_stays_as_written() {
        let mut inert = page_settings();
        inert.enable_page_syntax = false;
        let active = page_settings();
        let code = format!("[[code]]\n{MODULE}\n[[/code]]");
        for (source, settings, site_id) in [
            (MODULE, &inert, Some(1)),
            ("no module here", &active, Some(1)),
            (MODULE, &active, None),
            (code.as_str(), &active, Some(1)),
        ] {
            let expansion = expand(source, settings, site_id, Some(10), mock([])).await;
            assert_eq!(expansion.output.unwrap(), source);
            assert_eq!(expansion.statements, Vec::<String>::new());
        }
    }

    #[tokio::test]
    async fn a_page_with_more_links_than_the_scan_reads_keeps_the_module_text() {
        let row = || link_row(5, "alpha", "Alpha", &[]);
        let rows = |count| std::iter::repeat_with(row).take(count).collect::<Vec<_>>();
        let source = format!("{MODULE}\n{MODULE}");
        let settings = page_settings();

        let database = mock([rows(MAX_BACKLINKS_MODULE_ROWS + 1)]);
        let expansion = expand(&source, &settings, Some(1), Some(10), database).await;
        assert_eq!(expansion.output.unwrap(), source);
        assert_eq!(expansion.statements.len(), 1);

        let database = mock([rows(MAX_BACKLINKS_MODULE_ROWS), Vec::new()]);
        let expansion = expand(MODULE, &settings, Some(1), Some(10), database).await;
        let listed = expansion.output.unwrap().matches("<li>").count();
        assert_eq!(listed, MAX_BACKLINKS_MODULE_ROWS);
    }

    #[tokio::test]
    async fn database_failures_name_the_page_whose_backlinks_were_wanted() {
        for answered in [vec![], vec![vec![link_row(5, "alpha", "Alpha", &[])]]] {
            let queries = answered.len() + 1;
            let database =
                mock(answered).append_query_errors([DbErr::Custom("offline".to_owned())]);
            let expansion =
                expand(MODULE, &page_settings(), Some(1), Some(10), database).await;
            assert!(expansion.output.unwrap_err().to_string().contains(
                "failed to load Backlinks module rows for page ID 10 in site ID 1"
            ));
            assert_eq!(expansion.statements.len(), queries);
        }
    }

    #[test]
    fn backlinks_name_must_end_before_arguments() {
        assert!(BACKLINKS_MODULE_REGEX.is_match("[[module Backlinks]]"));
        assert!(BACKLINKS_MODULE_REGEX.is_match(r#"[[module backlinks foo="bar"]]"#));
        assert!(!BACKLINKS_MODULE_REGEX.is_match("[[module BacklinksExtra]]"));
        assert!(!BACKLINKS_MODULE_REGEX.is_match("start-[[module Backlinks]]-middle"));
        assert!(!BACKLINKS_MODULE_REGEX.is_match(" [[module Backlinks]]"));
    }

    #[test]
    fn empty_backlinks_box_matches_live_wikidot() {
        assert_eq!(
            render_backlinks_module_box(&[]),
            "\n<div class=\"backlinks-module-box\">\n</div>\n",
        );
    }

    #[test]
    fn backlinks_requires_a_complete_bounded_scan_before_acl_filtering() {
        assert!(!backlinks_scan_is_incomplete(MAX_BACKLINKS_MODULE_ROWS));
        assert!(backlinks_scan_is_incomplete(MAX_BACKLINKS_MODULE_ROWS + 1));
    }
}
