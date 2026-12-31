/*
 * services/render/list_pages/rendering/expansion/tests.rs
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

use super::super::super::{ListPagesExpansionBudget, ListPagesPagerRoute};
use super::*;
use crate::models::{page, page_category, page_revision};
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site,
};
use crate::services::render::compat::text_fragments::CompatTextFragments;
use crate::services::render::render_budget::RenderCostBudget;
use crate::services::render::runtime::IncludeSourceCache;
use crate::services::render::service::IncludeExpansionBudget;
use crate::services::render::url_arguments::UrlArguments;
use crate::types::{Action, Resource};
use ftml::data::{PageInfo, ScoreValue};
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};

const UNSET_PAGE: PageInfo<'static> = PageInfo {
    page: Cow::Borrowed("current"),
    category: None,
    site: Cow::Borrowed("test-site"),
    title: Cow::Borrowed("Current"),
    alt_title: None,
    score: ScoreValue::Integer(0),
    tags: Vec::new(),
    language: Cow::Borrowed("en"),
};

struct Render<'a> {
    page_info: PageInfo<'a>,
    settings: WikitextSettings,
    site_id: Option<i64>,
    page_id: Option<i64>,
    viewer: Option<i64>,
    url: UrlArguments<'a>,
    depth: usize,
    budget: ListPagesExpansionBudget,
}

impl Default for Render<'_> {
    fn default() -> Self {
        Render {
            page_info: UNSET_PAGE,
            settings: WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
            site_id: Some(1),
            page_id: None,
            viewer: None,
            url: UrlArguments::default(),
            depth: 0,
            budget: ListPagesExpansionBudget::new(),
        }
    }
}

impl Render<'_> {
    async fn expansion(
        &mut self,
        ctx: &ServiceContext<'_>,
        source: &str,
    ) -> Result<ListPagesExpansion> {
        let mut html = CompatHtmlFragments::new(source);
        let mut text = CompatTextFragments::new(source);
        let mut expansion =
            RenderService::expand_list_pages_nested(ListPagesNestedExpansionArgs {
                call: ListPagesExpansionArgs {
                    ctx,
                    wikitext: source.to_owned(),
                    page_info: &self.page_info,
                    settings: &self.settings,
                    compat_html: &mut html,
                    include_source_cache: &mut IncludeSourceCache::default(),
                    compat_text: &mut text,
                    options: ListPagesExpansionOptions {
                        current_site_id: self.site_id,
                        current_page_id: self.page_id,
                        current_page_data_form_values: None,
                        page_preview: false,
                        viewer_user_id: self.viewer,
                        include_budget: IncludeExpansionBudget::new(10, false),
                        render_cost_budget: RenderCostBudget::new_default(),
                        url: self.url,
                        pager_route: ListPagesPagerRoute::SavedPage,
                    },
                },
                expansion_budget: &mut self.budget,
                seen: &mut BTreeSet::new(),
                depth: self.depth,
            })
            .await?;
        expansion.wikitext =
            text.restore(&html.restore(&text.restore(&expansion.wikitext)));
        Ok(expansion)
    }

    async fn html(mut self, runtime: &TestRuntime, source: &str) -> String {
        self.expansion(&runtime.ctx(), source)
            .await
            .unwrap()
            .wikitext
    }
}

fn page(page_id: i64, slug: &str) -> page::Model {
    page::Model {
        page_id,
        slug: slug.to_owned(),
        latest_revision_id: Some(page_id + 100),
        ..sample_page()
    }
}

fn revision(page_id: i64, title: &str) -> page_revision::Model {
    page_revision::Model {
        page_id,
        revision_id: page_id + 100,
        title: title.to_owned(),
        ..sample_revision()
    }
}

fn site(pages: impl IntoIterator<Item = page::Model>) -> TestDatabase {
    TestDatabase::new()
        .grants([(Resource::Page, Action::View)])
        .rows("SELECT \"page\".\"page_id\"", pages)
        .rows("FROM \"site\"", [sample_site()])
        .rows("FROM \"page_category\"", [sample_category("_default")])
}

fn two_pages() -> TestDatabase {
    site([page(10, "first"), page(11, "second")]).rows(
        "FROM \"page_revision\"",
        [revision(10, "First"), revision(11, "Second")],
    )
}

async fn probe_one(db: TestDatabase, mut render: Render<'_>, source: &str) {
    let runtime = db.start().await;
    let out = render.expansion(&runtime.ctx(), source).await;
    eprintln!("PROBE {:.250}", source.replace('\n', "~"));
    match out {
        Ok(e) => eprintln!(
            "PROBE   => {:?} inc {} {} url {} css {}",
            e.wikitext.chars().take(900).collect::<String>(),
            e.included_pages.len(),
            e.expanded_include_count,
            e.url_offset_content_bytes,
            e.runtime_css_insertions.len()
        ),
        Err(e) => eprintln!("PROBE   ERR {}", format!("{e:?}").replace('\n', "~")),
    }
    for sql in runtime.statements() {
        let t = sql.replace('\n', " ");
        let from = t.find("FROM ").unwrap_or(0);
        eprintln!(
            "PROBE     sql {:.25} .. {:.260}",
            t,
            &t[from..].chars().take(260).collect::<String>()
        );
    }
}

#[tokio::test]
async fn probe() {
    for source in [
        "[[module ListPages category=\"_default\"]]\n%%name%%\n[[/module]]\nb",
        "[[module ListPages order=\"bogus\"]]\nx\n[[/module]] tail",
        "[[module ListPages tags=\"==x\"]]\nx\n[[/module]] tail",
        "[[module ListPages parent=\"@URL|@URL|x\"]]\nx\n[[/module]] tail",
        "[[module ListPages _a=\"@URL|@URL|x\"]]\nx\n[[/module]] tail",
        "[[module ListPages]]\n  [[module CountPages]]%%total%%[[/module]]\nend\n[[/module]] tail",
        "[[module ListPages]]\n[[module CountPages]]\n%%total%%\n[[/module]]\n[[/module]] tail",
        "[[module ListPages]]\n%%bogus%%\n[[/module]] tail",
        "[[module ListPages wrapper=\"no\"]]\n%%total%%\n[[/module]] tail",
        "[[module ListPages]]\n%%total%%\n[[/module]] tail",
        "[[module ListPages category=\"ghost\" separate=\"no\" prependLine=\"top\"]]\n%%name%%\n[[/module]]\nb",
        "[[module ListPages tags=\"{$x}\" separate=\"no\" prependLine=\"top\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages tags=\"{$x}\" separate=\"no\" prependLine=\"top\"]]\n[[image a.png?%%bogus%%]]\n[[/module]] tail",
        "[[module ListPages range=\".\" separate=\"no\" prependLine=\"top\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages name=\"first\"]]\n%%name%%/%%title%%\n[[/module]] mid [[module ListPages name=\"second\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages name=\"first\"]]\n%%created_by_unix%%\n[[/module]] mid [[module ListPages name=\"second\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages range=\".\" wrapper=\"no\" separate=\"no\"]]@@[[footnote]]x[[/footnote]]\n rest",
        "[[module ListPages]]\n[[code]]\nx\n[[/code]]\n[[/module]] tail",
        "[[module ListPages tags=&quot;a&quot;]]\n</p>x\n[[/module]] tail",
        "[[module ListPages wrapper=\"no\" separate=\"no\"]]\n* %%name%% [[[first]]]\n[[/module]] tail",
        "[[module ListPages wrapper=\"no\" separate=\"no\"]]\n%%name%% [[include box|a=[[[first]]]]] [[[third]]]\n[[/module]] tail",
        "[[module ListPages limit=\"1\" offset=\"@URL|0\"]]\n%%content%%\n[[/module]] tail",
    ] {
        let render = Render {
            url: UrlArguments {
                offset: Some(1),
                ..Default::default()
            },
            ..Default::default()
        };
        probe_one(two_pages(), render, source).await;
    }
    let content = || {
        two_pages().rows(
            "FROM \"text\"",
            [crate::services::context::test_state::sample_text(
                "[[module ListPages limit=\"1\"]]\n%%name%%\n[[/module]] [[[first]]] [[include box]]",
            )],
        )
    };
    for ajax in [false, true] {
        for source in [
            "[[module ListPages limit=\"1\"]]\n%%content%%\n[[/module]] tail",
            "[[module ListPages limit=\"1\"]]\n%%title%% %%content%%\n[[/module]] tail",
            "[[module ListPages limit=\"1\"]]\n[[module ListPages name=\"second\"]]\n%%name%% [[[first]]]\n[[/module]]\n[[/module]] tail",
        ] {
            let mut render = Render::default();
            if ajax {
                render.page_info.page = Cow::Borrowed("_ajax-module-connector");
            }
            probe_one(content(), render, source).await;
        }
    }
    for source in [
        "[[module ListPages rating=\">=5\"]]\n%%name%% %%total%%\n[[/module]]|[[module ListPages rating=\">=1\"]]\n%%name%%\n[[/module]]",
        "[[module ListPages votes=\">=5\"]]\n%%name%% %%total%%\n[[/module]]|[[module ListPages votes=\">=1\"]]\n%%name%%\n[[/module]]",
        "[[module ListPages order=\"rating\" rating=\">=5\"]]\n%%name%% %%total%%\n[[/module]]|[[module ListPages order=\"rating\" rating=\">=1\"]]\n%%name%%\n[[/module]]",
    ] {
        let score = |id: i64, sum: i64| {
            row([
                ("page_id", id.into()),
                ("is_stars", false.into()),
                ("score_sum", sum.into()),
                ("score_count", 1_i64.into()),
            ])
        };
        let votes = |id: i64, n: i64| {
            row([("page_id", id.into()), ("effective_votes", n.into())])
        };
        let db = TestDatabase::new()
            .rows("AS score_sum", [score(10, 7), score(11, 2)])
            .rows("AS effective_votes", [votes(10, 7), votes(11, 2)])
            .grants([(Resource::Page, Action::View)])
            .rows(
                "SELECT \"page\".\"page_id\"",
                [page(10, "first"), page(11, "second")],
            )
            .rows("FROM \"site\"", [sample_site()])
            .rows("FROM \"page_category\"", [sample_category("_default")]);
        probe_one(db, Render::default(), source).await;
    }
    panic!("probe");
}
