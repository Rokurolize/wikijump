/*
 * services/render/list_pages/rendering/block_render/tests.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::super::super::budget::MAX_LISTPAGES_GENERATED_OUTPUT_BYTES_PER_RENDER;
use super::super::super::substitution::parse_list_pages_arguments_with_url;
use super::super::super::template::ListPagesTemplatePlan;
use super::super::super::{ListPagesListingCache, ListPagesSnapshotDisplay};
use super::*;
use crate::services::ServiceContext;
use crate::services::context::RenderAheadCache;
use crate::services::context::test_database::{
TestDatabase, TestRuntime, row,
};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site,
};
use crate::services::page_query::{
    AuthorSelector, FoundPageRow, PageQueryScoreFilterCache, PageTypeSelector,
};
use crate::services::render::UrlArguments;
use crate::services::render::compat::text_fragments::CompatTextFragments;
use crate::services::render::list_pages::{
    ListPagesAuthorCacheKey, ListPagesContentCache, ListPagesExpansionBudget,
    WikidotUserDisplay,
};
use crate::services::render::render_budget::{RenderCostBudget, SharedRenderCostBudget};
use crate::services::render::runtime::SharedExpandedIncludeCache;
use crate::services::render::service::IncludeExpansionBudget;
use crate::types::{Action, Resource};
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};
use sea_orm::{MockRow, Value};
use std::sync::Arc;
use time::OffsetDateTime;

#[derive(Debug, PartialEq)]
enum Shown {
    /// The module's output with every protected fragment restored and white space collapsed.
    Html(String),
    AsWritten(&'static str),
}

impl Shown {
    fn html(self) -> String {
        match self {
            Shown::Html(html) => html,
            Shown::AsWritten(reason) => format!("as written: {reason}"),
        }
    }
}

struct Listing {
    page_info: PageInfo<'static>,
    page_id: Option<i64>,
    page_preview: bool,
    module_block_position: bool,
    pager_route: ListPagesPagerRoute,
    url_page: Option<u32>,
    pages: Option<Vec<FoundPageRow>>,
    displays: Option<ListPagesBatchDisplays>,
    includes: IncludeExpansionBudget,
    cost: SharedRenderCostBudget,
    content_cache: ListPagesContentCache,
    listing_cache: ListPagesListingCache,
    expansion_budget: ListPagesExpansionBudget,
    permission_cache: BTreeMap<(i64, Option<i64>), bool>,
    score_filter_cache: PageQueryScoreFilterCache,
    author_resolution_cache: BTreeMap<ListPagesAuthorCacheKey, ResolvedListPagesAuthors>,
    styles: Vec<String>,
    included_pages: Vec<String>,
    expanded_include_count: usize,
    pending: bool,
}

impl Listing {
    /// A module on page `docs:host` that queries the database for its rows.
    fn queried() -> Self {
        Listing {
            page_info: PageInfo {
                page: Cow::Borrowed("host"),
                category: Some(Cow::Borrowed("docs")),
                site: Cow::Borrowed("test-site"),
                title: Cow::Borrowed("Host"),
                alt_title: None,
                score: ScoreValue::Integer(3),
                tags: vec![Cow::Borrowed("alpha"), Cow::Borrowed("_hidden")],
                language: Cow::Borrowed("en"),
            },
            page_id: Some(10),
            page_preview: false,
            module_block_position: true,
            pager_route: ListPagesPagerRoute::SavedPage,
            url_page: None,
            pages: None,
            displays: None,
            includes: IncludeExpansionBudget::new(10, false),
            cost: RenderCostBudget::new_default(),
            content_cache: ListPagesContentCache::default(),
            listing_cache: ListPagesListingCache::default(),
            expansion_budget: ListPagesExpansionBudget::new(),
            permission_cache: BTreeMap::new(),
            score_filter_cache: PageQueryScoreFilterCache::default(),
            author_resolution_cache: BTreeMap::new(),
            styles: Vec::new(),
            included_pages: Vec::new(),
            expanded_include_count: 0,
            pending: false,
        }
    }

    /// A module whose rows were already selected by the caller.
    fn of(pages: impl IntoIterator<Item = FoundPageRow>) -> Self {
        Listing {
            pages: Some(pages.into_iter().collect()),
            ..Listing::queried()
        }
    }

    /// Leaves this many bytes of the render's generated-output budget.
    fn with_output_bytes(mut self, bytes: usize) -> Self {
        assert!(self.expansion_budget.try_consume_generated_output_bytes(
            MAX_LISTPAGES_GENERATED_OUTPUT_BYTES_PER_RENDER - bytes
        ));
        self
    }

    async fn try_show(
        &mut self,
        ctx: &ServiceContext<'_>,
        head: &str,
        body: &str,
    ) -> Result<Shown> {
        let url = UrlArguments {
            page: self.url_page,
            ..UrlArguments::default()
        };
        let source = format!("{head}{body}");
        let mut compat_html = CompatHtmlFragments::new(&source);
        let mut compat_text = CompatTextFragments::new(&source);
        let template = ListPagesTemplatePlan::compile(body).unwrap();
        let result = RenderService::render_list_pages_block(ListPagesBlockRenderArgs {
            ctx,
            page_context: ListPagesPageContext {
                site_id: 1,
                page_id: self.page_id,
                viewer_user_id: None,
                url,
            },
            pager_route: self.pager_route,
            module_offset: 0,
            module_block_position: self.module_block_position,
            compat_html: &mut compat_html,
            page_info: &self.page_info,
            page_preview: self.page_preview,
            settings: &WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
            arguments: parse_list_pages_arguments_with_url(head, url).unwrap(),
            template: &template,
            include_budget: &mut self.includes,
            render_cost_budget: &self.cost,
            expanded_include_cache: SharedExpandedIncludeCache::default(),
            prefetched_pages: self.pages.clone().map(|pages| FoundPages { pages }),
            prefetched_displays: self.displays.as_ref(),
            content_cache: &mut self.content_cache,
            listing_cache: &mut self.listing_cache,
            expansion_budget: &mut self.expansion_budget,
            permission_cache: &mut self.permission_cache,
            score_filter_cache: &mut self.score_filter_cache,
            author_resolution_cache: &mut self.author_resolution_cache,
            compat_text: &mut compat_text,
        })
        .await?;
        Ok(match result {
            ListPagesBlockRenderResult::PreserveOriginal(reason) => {
                Shown::AsWritten(reason)
            }
            ListPagesBlockRenderResult::Expanded(block) => {
                self.styles = block
                    .runtime_css_insertions
                    .into_iter()
                    .flat_map(|insertion| insertion.styles)
                    .collect();
                self.included_pages = block
                    .expansion
                    .included_pages
                    .iter()
                    .map(|page| page.page().to_owned())
                    .collect();
                self.expanded_include_count = block.expansion.expanded_include_count;
                self.pending = block.pending_delayed.is_some();
                let html =
                    compat_text.restore(&compat_html.restore(&block.expansion.wikitext));
                Shown::Html(html.split_whitespace().collect::<Vec<_>>().join(" "))
            }
        })
    }

    async fn show(&mut self, runtime: &TestRuntime, head: &str, body: &str) -> Shown {
        self.try_show(&runtime.ctx(), head, body).await.unwrap()
    }
}

fn found(page_id: i64, slug: &str) -> FoundPageRow {
    FoundPageRow {
        page_id,
        site_id: 1,
        title: Some(format!("Title {page_id}")),
        alt_title: None,
        slug: Some(slug.to_owned()),
        page_category_id: Some(5),
        page_revision_id: Some(page_id + 100),
        tags: Some(vec!["alpha".to_owned()]),
        preview: None,
        override_title: None,
        override_description: None,
        created_at: Some(OffsetDateTime::UNIX_EPOCH),
        created_by: Some(1),
        updated_at: Some(OffsetDateTime::UNIX_EPOCH),
        updated_by: Some(1),
        score: Some(4.0),
        revision_count: Some(7),
    }
}

fn first_and_second() -> [FoundPageRow; 2] {
    [found(11, "docs:first"), found(12, "docs:second")]
}

fn page(page_id: i64, slug: &str) -> crate::models::page::Model {
    crate::models::page::Model {
        page_id,
        latest_revision_id: Some(page_id + 100),
        slug: slug.to_owned(),
        ..sample_page()
    }
}

fn revision(page_id: i64) -> crate::models::page_revision::Model {
    crate::models::page_revision::Model {
        revision_id: page_id + 100,
        page_id,
        title: format!("Title {page_id}"),
        tags: vec!["alpha".to_owned()],
        ..sample_revision()
    }
}

/// Two viewable pages, `docs:first` and `docs:second`, on the current site.
fn database() -> TestDatabase {
    site_database()
        .rows(
            "FROM \"page\"",
            [page(11, "docs:first"), page(12, "docs:second")],
        )
        .rows("FROM \"page_revision\"", [revision(11), revision(12)])
}

fn site_database() -> TestDatabase {
    TestDatabase::new()
        .grants([(Resource::Page, Action::View)])
        .rows("FROM \"site\"", [sample_site()])
        .rows("FROM \"page_category\"", [sample_category("docs")])
}

/// Stored sources by page ID, as the batched wikitext query returns them.
fn sources<const N: usize>(sources: [(i64, Option<&str>); N]) -> [MockRow; N] {
    sources.map(|(page_id, source)| {
        row([
            ("0", Value::from(page_id)),
            ("1", Value::from(Some(page_id + 100))),
            ("2", Value::from(source.map(str::to_owned))),
        ])
    })
}

const SOURCE_QUERY: [&str; 2] = ["\"text\".\"contents\" FROM \"page\"", "LEFT JOIN"];

const BOX: &str = "<div class=\"list-pages-box\">";
const ITEM: &str = "<div class=\"list-pages-item\">";

fn boxed(html: &str) -> Shown {
    Shown::Html(format!("{BOX} {html} </div>"))
}

#[tokio::test]
async fn feed_only_modules_show_just_the_feed_link() {
    let runtime = database().start().await;

    let shown = Listing::queried()
        .show(&runtime, r#" rss="News" rssOnly="yes""#, "%%title%%")
        .await;

    assert_eq!(
        shown,
        Shown::Html(
            concat!(
                r#"<div class="feedinfo"><span class="rss-icon">"#,
                r#"<img src="/common--theme/base/images/feed/feed-icon-14x14.png" alt="rss icon"/></span>"#,
                r#"<a href="/feed/pages/category/docs/t/News">RSS feed</a></div>"#,
            )
            .to_owned()
        ),
    );
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn probe_rows() {
    let runtime = site_database()
        .rows(
            SOURCE_QUERY,
            sources([
                (
                    11,
                    Some("First **para**.\n\nSecond para [[include other]]."),
                ),
                (12, None),
            ]),
        )
        .start()
        .await;
    for (head, body) in [
        ("", "%%fullname%%"),
        (r#" wrapper="no""#, "%%fullname%%"),
        (r#" separate="no""#, "%%fullname%%"),
        (
            r#" separate="no" wrapper="no" prependLine="before" appendLine="after""#,
            "%%fullname%%",
        ),
        (
            r#" separate="no" wrapper="no""#,
            "[[head]]\nTop\n[[/head]]\n[[body]]\n%%fullname%%\n[[/body]]\n[[foot]]\nEnd\n[[/foot]]",
        ),
        (
            r#" separate="no" prependLine="||~ Name||""#,
            "||%%fullname%%||",
        ),
        (r#" separate="no""#, "# %%fullname%%"),
        (r#" perPage="1""#, "%%index%%/%%total%%"),
        (r#" perPage="1" wrapper="no""#, "%%index%%/%%total%%"),
        (r#" perPage="00""#, "%%index%%/%%total%%"),
        (r#" reverse="yes""#, "%%fullname%%"),
        (r#" offset="1""#, "%%index%% %%fullname%%"),
        (r#" limit="1""#, "%%index%% %%fullname%%"),
        (r#" offset="2000""#, "%%fullname%%"),
        (r#" offset="5000000000""#, "%%fullname%%"),
        (
            "",
            "%%title%% %%rating%% %%category%% %%revisions%% %%site_title%% %%site_domain%%",
        ),
        ("", "[[[%%fullname%%|%%title%%]]]"),
        ("", "[[[%%nothing%%|x]]] %%fullname%%"),
        ("", "[[include other]] %%fullname%%"),
        ("", "[[image :first]] %%fullname%%"),
        ("", "%%tags_linked%%"),
        (r#" rss="News""#, "%%fullname%%"),
        ("", "%%rating%%"),
        (r#" separate="no""#, "[[# anchor]]%%fullname%%"),
        ("", ""),
        ("", "[[head]][[/head]][[body]][[/body]]"),
        ("", "%%summary%%"),
        ("", "%%first_paragraph%%"),
        ("", "%%content%%"),
        ("", "x %%content%%"),
        ("", "%%content{1}%% %%content{2}%%"),
        ("", "%%preview%%"),
        ("", "%%size%%"),
        ("", "%%form_data{name}%% %%form_label{name}%%"),
        (
            "",
            "%%created_by%% %%created_by_unix%% %%created_at%% %%updated_by%%",
        ),
        ("", "%%created_by%%"),
        (
            "",
            "%%comments%% %%commented_by%% %%commented_at%% %%rating_votes%% %%rating_percent%%",
        ),
        ("", "%%parent_fullname%% %%parent_title%%"),
        ("", "%%children%%"),
        (
            "",
            "[[module CSS]]\n.a { color: red }\n[[/module]]\n%%fullname%%",
        ),
        ("", "[[module ListPages]]\n%%title%%\n[[/module]]"),
        (
            "",
            "[[embed]]<iframe src=\"https://www.youtube.com/embed/abc\"></iframe>[[/embed]] %%fullname%%",
        ),
        ("", "[[html]]<b>%%fullname%%</b>[[/html]]"),
    ] {
        let mut listing = Listing::of(first_and_second());
        let shown = listing.try_show(&runtime.ctx(), head, body).await;
        println!(
            "PROBE {head:?} {body:?}\nPROBE   {shown:?} pending={} inc={:?} styles={:?}",
            listing.pending, listing.included_pages, listing.styles
        );
    }
    for (head, body) in [
        ("", "%%fullname%%"),
        (
            r#" separate="no" prependLine="a" appendLine="b""#,
            "%%fullname%%",
        ),
        (
            r#" separate="no""#,
            "[[head]]\nTop\n[[/head]]\n[[body]]\n%%fullname%%\n[[/body]]\n[[foot]]\nEnd\n[[/foot]]",
        ),
        (r#" wrapper="no""#, "%%fullname%%"),
        (r#" rss="N""#, "%%fullname%%"),
        (
            r#" separate="no" prependLine="[[include x]]""#,
            "%%fullname%%",
        ),
    ] {
        let shown = Listing::of([]).try_show(&runtime.ctx(), head, body).await;
        println!("PROBE EMPTY {head:?} {body:?}\nPROBE   {shown:?}");
    }
    assert_eq!(1, 2);
}

#[tokio::test]
async fn probe_queries() {
    for (head, body) in [
        ("", "%%fullname%% %%title%% %%rating%% %%total%%"),
        (r#" range=".""#, "%%fullname%% %%title%%"),
        (r#" range="." created_by="-=""#, "%%fullname%%"),
        (r#" name="=""#, "%%fullname%% %%total%%"),
        (r#" range="." category="other""#, "%%fullname%%"),
        (r#" range="." _color="red""#, "%%fullname%%"),
        (r#" range="." offset="1""#, "%%fullname%%"),
        (r#" range="before""#, "%%fullname%% %%total%%"),
        (r#" range="others""#, "%%fullname%%"),
        (r#" tags="=""#, "%%fullname%%"),
        (r#" tags="==""#, "%%fullname%%"),
        (r#" created_at="=" updated_at="=""#, "%%fullname%%"),
        (r#" rating="=""#, "%%fullname%%"),
        (r#" votes="=""#, "%%fullname%%"),
        (r#" link_to=".""#, "%%fullname%%"),
        (r#" link_to="target""#, "%%fullname%%"),
        (r#" parent="docs:parent""#, "%%fullname%%"),
        (r#" parent="-=""#, "%%fullname%%"),
        (r#" created_by="-=""#, "%%fullname%%"),
        (r#" created_by="example user""#, "%%fullname%%"),
        (r#" site="other, .""#, "%%fullname%% %%total%%"),
        (r#" site=".""#, "%%fullname%%"),
        (r#" order="random""#, "%%fullname%%"),
        (r#" order="revisions desc""#, "%%fullname%%"),
        (r#" order="rating desc""#, "%%fullname%%"),
        (r#" category="*""#, "%%fullname%%"),
    ] {
        let runtime = database().start().await;
        let shown = Listing::queried()
            .try_show(&runtime.ctx(), head, body)
            .await;
        println!("PROBE {head:?} {body:?}\nPROBE   {shown:?}");
        println!("PROBE NEW PAGE");
        let mut listing = Listing::queried();
        listing.page_id = None;
        let shown = listing.try_show(&runtime.ctx(), head, body).await;
        println!("PROBE NEW {shown:?}");
    }
    assert_eq!(1, 2);
}
