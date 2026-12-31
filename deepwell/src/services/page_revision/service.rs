/*
 * services/page_revision/service.rs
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

use super::render_ahead::RenderRevision;
use super::structs::{
    CountPageRevisions, CreateFirstPageRevision, CreateFirstPageRevisionOutput,
    CreatePageRevision, CreatePageRevisionBody, CreatePageRevisionOutput,
    CreateResurrectionPageRevision, CreateTombstonePageRevision, FirstRevisionFollowups,
    GetPageRevision, GetPageRevisionBlame, GetPageRevisionDiff, GetPageRevisionRange,
    PageRevisionBlameLine, PageRevisionBlameOutput, PageRevisionCoordinate,
    PageRevisionDiffLine, PageRevisionDiffLineKind, PageRevisionDiffOutput, RerenderType,
    UpdatePageRevision,
};
use super::tasks::PageRevisionTasks;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::{
    self, Entity as PageRevision, Model as PageRevisionModel,
};
use crate::models::text::{self, Entity as Text};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::data_form::{
    parse_observed_wikidot_data_form_values, parse_wikidot_data_form_definition,
};
use crate::services::page_query::parse_static_wikidot_data_form_values;
use crate::services::render::render_dependency::wikitext_needs_latest_revision_for_render;
use crate::services::render::title_block::{apply_title_block_html, extract_title_block};
use crate::services::render::transaction::{
    apply_render_lock_timeout, classify_render_lock_error,
};
use crate::services::render::{
    CorpusRenderScope, CorpusRenderStage, CorpusRenderTrace, RenderPageOutput, StageGuard,
};
use crate::services::render::{
    extract_metadata_override_modules, extract_preview_module_metadata,
};
use crate::services::score::ScoreValue;
use crate::services::settings::NavigationPageWikitext;
use crate::services::view::redirect::{
    wikidot_redirect_connection_page_ref, wikidot_redirect_module_allowed,
};
use crate::services::{
    BlueprintPageService, LinkService, OutdateService, ParentService, RenderService,
    ScoreService, SettingsService, SiteService, TextService,
};
use crate::types::{
    FetchDirection, PageId, PageRevisionChange, PageRevisionType, RerenderDepth,
};
use crate::types::{Maybe, Reference};
use crate::utils::{ConvertToI32, now};
use crate::utils::{locale_for_ftml, split_category, split_category_name, trim_default};
use ftml::data::{PageInfo, PageRef};
use ftml::layout::Layout;
use ftml::parsing::{ParseError, ParseErrorKind};
use ftml::settings::{WikitextMode, WikitextSettings};
use pastey::paste;
use ref_map::OptionRefMap;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, IntoActiveModel, JoinType,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, RelationTrait, Set,
};
use sea_query::{Alias, Expr, Order, Query, SimpleExpr};
use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroI32;
use std::sync::{Arc, LazyLock};

const MAX_REVISION_DIFF_LINES: usize = 20_000;
const MAX_REVISION_DIFF_CELLS: usize = 4_000_000;
const MAX_REVISION_DIFF_COMPARISON_BYTES: usize = 64 * 1024 * 1024;
const MAX_BLAME_REVISIONS: usize = 500;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum RerenderIncludeCeiling {
    Public,

    Corpus,

    CorpusForImportedRevision,
}

static ALL_CHANGES: LazyLock<Vec<String>> = LazyLock::new(|| {
    vec![
        str!("wikitext"),
        str!("title"),
        str!("alt_title"),
        str!("slug"),
        str!("tags"),
    ]
});

/// Refuses a save whose wikitext carries FTML's `InvalidLatex`
/// diagnostic. Live Wikidot rejects such saves outright (`savePage`
/// `not_ok`; the reference throws "Invalid LaTeX expression(s) found.")
/// when a math block body contains an `include{` or `input{` command, so
/// no saved page with that source exists there. The check runs on the
/// submitted source before rendering, mirroring the live save path;
/// preview and rerender paths do not call this and keep the literal
/// fallback rendering.
///
/// FTML's parser reads only the tags of the page information, for
/// `[[iftags]]`, so the fields this check cannot fill are left empty.
fn reject_invalid_latex_source(
    wikitext: &str,
    slug: &str,
    title: &str,
    tags: &[String],
    layout: Layout,
) -> Result<()> {
    if !layout.legacy() {
        return Ok(());
    }
    let lower = wikitext.to_ascii_lowercase();
    if !lower.contains("[[math")
        || !(lower.contains("include") || lower.contains("input"))
    {
        return Ok(());
    }
    let mut preprocessed = wikitext.to_owned();
    ftml::preprocess_for_layout(&mut preprocessed, layout);
    let tokenization = ftml::tokenize(&preprocessed);
    let (category_slug, page_slug) = split_category(slug);
    let page_info = PageInfo {
        page: cow!(page_slug),
        category: cow_opt!(category_slug),
        site: cow!(""),
        title: cow!(title),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: tags.iter().map(|tag| cow!(tag)).collect(),
        language: cow!(""),
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, layout);
    let (_, errors) = ftml::parse_owned(tokenization, &page_info, &settings).into();
    if errors
        .iter()
        .any(|error| error.kind() == ParseErrorKind::InvalidLatex)
    {
        return Err(Error::new(
            "Invalid LaTeX expression(s) found.",
            ErrorType::PageRevision,
        )
        .into());
    }
    Ok(())
}

macro_rules! conditional_future {
    ($conditional:expr, $future:expr $(,)?) => {
        async move { if $conditional { $future.await } else { Ok(()) } }
    };
}

fn is_recently_updated(
    update_offset: Option<time::Duration>,
    updated_at: Option<time::OffsetDateTime>,
    current: time::OffsetDateTime,
) -> bool {
    match (update_offset, updated_at) {
        (None, _) => true,
        (_, None) => false,
        (Some(duration), Some(updated_at)) => current < updated_at + duration,
    }
}

#[derive(Debug)]
pub struct PageRevisionService;

#[derive(Debug)]
pub(super) struct RenderFreshnessGuard {
    revision_id: i64,
}

#[derive(Debug)]
pub(super) struct FreshRenderOutput {
    output: RenderPageOutput,
    freshness: RenderFreshnessGuard,
}

impl FreshRenderOutput {
    pub(super) fn checked_revision_id(&self) -> i64 {
        self.freshness.revision_id
    }

    pub(super) fn into_output(self) -> RenderPageOutput {
        self.output
    }
}

#[derive(Debug, Default)]
pub struct ParsedPageRevisionHiddenFields {
    pub wikitext: bool,
    pub compiled: bool,
    pub comments: bool,
    pub title: bool,
    pub alt_title: bool,
    pub secondary_title: bool,
    pub slug: bool,
    pub tags: bool,
}

#[derive(Debug, Copy, Clone)]
enum PageRevisionHiddenField {
    Wikitext,
    Compiled,
    Comments,
    Title,
    AltTitle,
    SecondaryTitle,
    Slug,
    Tags,
}

impl PageRevisionHiddenField {
    fn parse(field: &str) -> Result<Self> {
        match field {
            "wikitext" => Ok(Self::Wikitext),
            "compiled" => Ok(Self::Compiled),
            "comments" => Ok(Self::Comments),
            "title" => Ok(Self::Title),
            "alt_title" => Ok(Self::AltTitle),
            "secondary_title" => Ok(Self::SecondaryTitle),
            "slug" => Ok(Self::Slug),
            "tags" => Ok(Self::Tags),
            _ => Err(Error::new(
                format!("unknown hidden page revision field: {field}"),
                ErrorType::PageRevision,
            )
            .into()),
        }
    }
}

#[derive(Debug)]
pub(crate) struct PersistedPageRevision {
    pub(crate) output: CreatePageRevisionOutput,
    followups: PageRevisionFollowups,
}

#[derive(Debug)]
pub(crate) struct PersistedResurrectionPageRevision {
    pub(crate) output: CreatePageRevisionOutput,
    rerender_after_latest_revision: bool,
}

#[derive(Debug)]
struct PageRevisionFollowups {
    revision_type: PageRevisionType,
    old_slug: Option<String>,
    slug: String,
    tasks: PageRevisionTasks,
}

#[derive(Debug)]
struct PageRevisionDraft {
    wikitext: String,
    wikitext_hash: Vec<u8>,
    compiled_body_html_hash: Vec<u8>,
    compiled_body_styles_hash: Option<Vec<u8>>,
    compiled_top_bar_html_hash: Option<Vec<u8>>,
    compiled_side_bar_html_hash: Option<Vec<u8>>,
    compiled_at: time::OffsetDateTime,
    compiled_generator: String,
    preview: Option<String>,
    override_title: Option<String>,
    override_description: Option<String>,
    override_header_main: Option<String>,
    override_header_sub: Option<String>,
    override_noindex: bool,
    override_primary_image: Option<String>,
    hidden: Vec<String>,
    title: String,
    alt_title: Option<String>,
    secondary_title: Option<String>,
    slug: String,
    tags: Vec<String>,
    old_slug: Option<String>,
    changes: Vec<PageRevisionChange>,
    parser_errors: Option<Vec<ParseError>>,
}

impl PageRevisionDraft {
    async fn derive(
        ctx: &ServiceContext<'_>,
        previous: PageRevisionModel,
        CreatePageRevisionBody {
            wikitext,
            title: new_title,
            alt_title: new_alt_title,
            secondary_title: new_secondary_title,
            slug: new_slug,
            tags: new_tags,
            parent_changed,
        }: CreatePageRevisionBody,
    ) -> Result<Self> {
        let PageRevisionModel {
            mut wikitext_hash,
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            compiled_at,
            compiled_generator,
            preview,
            override_title,
            override_description,
            override_header_main,
            override_header_sub,
            override_noindex,
            override_primary_image,
            hidden,
            mut title,
            mut alt_title,
            mut secondary_title,
            mut slug,
            mut tags,
            ..
        } = previous;
        let mut old_slug = None;
        let mut changes = Vec::new();

        if parent_changed {
            changes.push(PageRevisionChange::Parent);
        }

        if let Maybe::Set(value) = new_title
            && title != value
        {
            changes.push(PageRevisionChange::Title);
            title = value;
        }
        if let Maybe::Set(value) = new_alt_title
            && alt_title != value
        {
            changes.push(PageRevisionChange::AltTitle);
            alt_title = value;
        }
        if let Maybe::Set(value) = new_secondary_title
            && secondary_title != value
        {
            changes.push(PageRevisionChange::SecondaryTitle);
            secondary_title = value;
        }
        if let Maybe::Set(value) = new_slug
            && slug != value
        {
            changes.push(PageRevisionChange::Slug);
            old_slug = Some(slug);
            slug = value;
        }
        if let Maybe::Set(value) = new_tags {
            let value = normalize_wikidot_tags(value);
            if tags != value {
                changes.push(PageRevisionChange::Tags);
                tags = value;
            }
        }

        let wikitext = match wikitext {
            Maybe::Set(value) => {
                let new_hash = TextService::create(ctx, value.clone()).await?;
                if wikitext_hash != new_hash {
                    changes.push(PageRevisionChange::Wikitext);
                    replace_hash(&mut wikitext_hash, &new_hash);
                }
                value
            }
            Maybe::Unset => TextService::get(ctx, &wikitext_hash).await?,
        };

        Ok(Self {
            wikitext,
            wikitext_hash,
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            compiled_at,
            compiled_generator,
            preview,
            override_title,
            override_description,
            override_header_main,
            override_header_sub,
            override_noindex,
            override_primary_image,
            hidden,
            title,
            alt_title,
            secondary_title,
            slug,
            tags,
            old_slug,
            changes,
            parser_errors: None,
        })
    }

    async fn render(
        &mut self,
        ctx: &ServiceContext<'_>,
        id: PageId,
        layout: Layout,
        score: ScoreValue,
        user_id: i64,
    ) -> Result<()> {
        if self.changes.contains(&PageRevisionChange::Wikitext) {
            reject_invalid_latex_source(
                &self.wikitext,
                &self.slug,
                &self.title,
                &self.tags,
                layout,
            )?;
        }
        let output = PageRevisionService::render_and_update_links(
            ctx,
            id,
            std::mem::take(&mut self.wikitext),
            RenderPageInfo {
                layout,
                slug: &self.slug,
                title: &self.title,
                alt_title: self.alt_title.as_deref(),
                score,
                tags: &self.tags,
                revision_author: Some(user_id),
                new_revision: true,
            },
            false,
            true,
            None,
        )
        .await?;

        self.parser_errors = Some(output.errors);
        replace_hash(
            &mut self.compiled_body_html_hash,
            &output.compiled_body_html_hash,
        );
        replace_hash_opt(
            &mut self.compiled_body_styles_hash,
            Some(output.compiled_body_styles_hash),
        );
        replace_hash_opt(
            &mut self.compiled_top_bar_html_hash,
            output.compiled_top_bar_html_hash,
        );
        replace_hash_opt(
            &mut self.compiled_side_bar_html_hash,
            output.compiled_side_bar_html_hash,
        );
        self.compiled_generator = output.compiled_generator;
        self.compiled_at = output.compiled_at;
        self.preview = output.preview;
        self.override_title = output.override_title;
        self.override_description = output.override_description;
        self.override_header_main = output.override_header_main;
        self.override_header_sub = output.override_header_sub;
        self.override_noindex = output.override_noindex;
        self.override_primary_image = output.override_primary_image;
        Ok(())
    }

    fn into_active_model(
        self,
        id: PageId,
        user_id: i64,
        comments: String,
        revision_type: PageRevisionType,
        revision_number: i32,
    ) -> page_revision::ActiveModel {
        page_revision::ActiveModel {
            revision_type: Set(revision_type),
            revision_number: Set(revision_number),
            page_id: Set(id.page_id),
            site_id: Set(id.site_id),
            user_id: Set(user_id),
            changes: Set(self
                .changes
                .into_iter()
                .map(|change| change.database_value().to_owned())
                .collect()),
            wikitext_hash: Set(self.wikitext_hash),
            compiled_body_html_hash: Set(self.compiled_body_html_hash),
            compiled_body_styles_hash: Set(self.compiled_body_styles_hash),
            compiled_top_bar_html_hash: Set(self.compiled_top_bar_html_hash),
            compiled_side_bar_html_hash: Set(self.compiled_side_bar_html_hash),
            compiled_at: Set(self.compiled_at),
            compiled_generator: Set(self.compiled_generator),
            preview: Set(self.preview),
            override_title: Set(self.override_title),
            override_description: Set(self.override_description),
            override_header_main: Set(self.override_header_main),
            override_header_sub: Set(self.override_header_sub),
            override_noindex: Set(self.override_noindex),
            override_primary_image: Set(self.override_primary_image),
            comments: Set(comments),
            hidden: Set(self.hidden),
            title: Set(self.title),
            alt_title: Set(self.alt_title),
            secondary_title: Set(self.secondary_title),
            slug: Set(self.slug),
            tags: Set(self.tags),
            ..Default::default()
        }
    }
}

/// Live Wikidot stores every tag lower-cased: an authored tag `dh2mtagA`
/// renders as `dh2mtaga` in ListPages body fields (display-hunt W2-M4).
/// Tags are stored as postgres text arrays, and Wikidot tag comparison is
/// plain ASCII lower-casing, so only ASCII case is folded here.
fn normalize_wikidot_tags(tags: Vec<String>) -> Vec<String> {
    tags.into_iter()
        .map(|tag| tag.to_ascii_lowercase())
        .collect()
}

fn first_revision_followups(
    slug: String,
    wikitext: &str,
    template_wikitext: Option<&str>,
    top_bar_page_wikitext: Option<&str>,
    side_bar_page_wikitext: Option<&str>,
) -> FirstRevisionFollowups {
    FirstRevisionFollowups {
        slug,
        rerender_after_latest_revision: wikitext_needs_latest_revision_for_render(
            wikitext,
        ) || template_wikitext
            .is_some_and(wikitext_needs_latest_revision_for_render)
            || top_bar_page_wikitext
                .is_some_and(wikitext_needs_latest_revision_for_render)
            || side_bar_page_wikitext
                .is_some_and(wikitext_needs_latest_revision_for_render),
    }
}

async fn apply_revision_outdating(
    ctx: &ServiceContext<'_>,
    id: PageId,
    PageRevisionFollowups {
        revision_type,
        old_slug,
        slug,
        tasks,
    }: PageRevisionFollowups,
    depth: RerenderDepth,
) -> Result<()> {
    if let Some(old_slug) = old_slug.as_deref() {
        OutdateService::process_page_move(
            ctx, id.site_id, id.page_id, old_slug, &slug, depth,
        )
        .await?;
        assert_eq!(
            revision_type,
            PageRevisionType::Move,
            "Page slug is changing but revision type is not move",
        );
        return Ok(());
    }

    let (category_slug, page_slug) = split_category_name(&slug);
    try_join!(
        conditional_future!(
            tasks.rerender_incoming_links,
            OutdateService::outdate_incoming_links(ctx, id.page_id, depth),
        ),
        conditional_future!(
            tasks.rerender_outgoing_includes,
            OutdateService::outdate_outgoing_includes(ctx, id.page_id, depth),
        ),
        conditional_future!(
            tasks.rerender_templates,
            OutdateService::outdate_templates(
                ctx,
                id.site_id,
                category_slug,
                page_slug,
                depth,
            ),
        ),
    )?;
    assert!(
        matches!(
            revision_type,
            PageRevisionType::Regular
                | PageRevisionType::Rollback
                | PageRevisionType::Undo,
        ),
        "Revision type is not standard for non-moves",
    );
    Ok(())
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PageRevisionMetadataEdit {
    hidden: bool,
    comments: Option<String>,
}

impl PageRevisionMetadataEdit {
    fn is_empty(&self) -> bool {
        !self.hidden && self.comments.is_none()
    }
}

fn plan_page_revision_metadata_edit(
    current_hidden: &[String],
    hidden: &[String],
    current_comments: &str,
    comments: Option<String>,
) -> PageRevisionMetadataEdit {
    PageRevisionMetadataEdit {
        hidden: current_hidden != hidden,
        comments: comments.filter(|comments| comments != current_comments),
    }
}

impl PageRevisionService {
    pub fn parse_hidden_fields(
        hidden: &[String],
    ) -> Result<ParsedPageRevisionHiddenFields> {
        let mut parsed = ParsedPageRevisionHiddenFields::default();

        for field in hidden {
            match PageRevisionHiddenField::parse(field)? {
                PageRevisionHiddenField::Wikitext => parsed.wikitext = true,
                PageRevisionHiddenField::Compiled => parsed.compiled = true,
                PageRevisionHiddenField::Comments => parsed.comments = true,
                PageRevisionHiddenField::Title => parsed.title = true,
                PageRevisionHiddenField::AltTitle => parsed.alt_title = true,
                PageRevisionHiddenField::SecondaryTitle => parsed.secondary_title = true,
                PageRevisionHiddenField::Slug => parsed.slug = true,
                PageRevisionHiddenField::Tags => parsed.tags = true,
            }
        }

        Ok(parsed)
    }

    pub(crate) async fn create(
        ctx: &ServiceContext<'_>,
        id: PageId,
        CreatePageRevision {
            user_id,
            comments,
            revision_type,
            body,
        }: CreatePageRevision,
        previous: PageRevisionModel,
    ) -> Result<Option<PersistedPageRevision>> {
        let PageId {
            site_id,
            category_id,
            page_id,
        } = id;

        let txn = ctx.transaction();
        let revision_number = next_revision_number(&previous, site_id, page_id);

        let make_error = || {
            Error::new(
                format!(
                    "failed to create new page revision on page ID {} in category ID {} on site ID {} by user ID {}",
                    page_id, category_id, site_id, user_id,
                ),
                ErrorType::PageRevision,
            )
        };

        debug_assert!(
            matches!(
                revision_type,
                PageRevisionType::Regular
                    | PageRevisionType::Move
                    | PageRevisionType::Rollback
                    | PageRevisionType::Undo,
            ),
            "Invalid revision type for standard revision creation",
        );

        let previous_tags = previous.tags.clone();
        let mut draft = PageRevisionDraft::derive(ctx, previous, body)
            .await
            .or_raise(make_error)?;

        if draft.changes.is_empty() {
            debug!("No changes in edit, only rerendering the page");
            ctx.defer_public_content_cache_invalidate_site(site_id)
                .or_raise(make_error)?;
            Self::rerender(ctx, id, RerenderDepth::default(), RerenderType::Full)
                .await
                .or_raise(make_error)?;

            return Ok(None);
        }

        if draft.changes.contains(&PageRevisionChange::Tags) {
            let (category_slug, _) = split_category(&draft.slug);
            crate::services::TagService::enforce_page_tags(
                ctx,
                site_id,
                category_slug,
                &previous_tags,
                &draft.tags,
                Some(user_id),
            )
            .await?;
        }

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let (score_result, layout_result) = join!(
            ScoreService::score(ctx, page_id),
            SettingsService::get_layout(ctx, site_id, Some(page_id)),
        );
        let (score, layout) = raise_multiple!(score_result, layout_result; make_error);

        let mut tasks = PageRevisionTasks::determine(&draft.changes);
        let previous_override_title = draft.override_title.clone();
        let previous_override_description = draft.override_description.clone();

        if tasks.render_and_update_links {
            draft.render(ctx, id, layout, score, user_id).await?;
        }
        if draft.override_title != previous_override_title
            || draft.override_description != previous_override_description
        {
            tasks.rerender_incoming_links = true;
        }

        let followups = PageRevisionFollowups {
            revision_type,
            old_slug: draft.old_slug.clone(),
            slug: draft.slug.clone(),
            tasks,
        };

        let parser_errors = draft.parser_errors.take();
        let model = draft.into_active_model(
            id,
            user_id,
            comments,
            revision_type,
            revision_number,
        );

        let PageRevisionModel { revision_id, .. } =
            model.insert(txn).await.or_raise(make_error)?;

        Ok(Some(PersistedPageRevision {
            output: CreatePageRevisionOutput {
                revision_id,
                revision_number,
                parser_errors,
                lock_recreated: false,
                content_flags: Vec::new(),
                lint_diagnostics: Vec::new(),
            },
            followups,
        }))
    }

    pub(crate) async fn apply_followups(
        ctx: &ServiceContext<'_>,
        id: PageId,
        revision: PersistedPageRevision,
    ) -> Result<CreatePageRevisionOutput> {
        apply_revision_outdating(ctx, id, revision.followups, RerenderDepth::default())
            .await?;
        Ok(revision.output)
    }

    pub(crate) async fn apply_followups_for_import(
        ctx: &ServiceContext<'_>,
        id: PageId,
        revision: PersistedPageRevision,
    ) -> Result<CreatePageRevisionOutput> {
        apply_revision_outdating(
            ctx,
            id,
            revision.followups,
            RerenderDepth::default().plus_one(),
        )
        .await?;
        Ok(revision.output)
    }

    pub async fn create_first(
        ctx: &ServiceContext<'_>,
        id: PageId,
        CreateFirstPageRevision {
            user_id,
            comments,
            wikitext,
            title,
            alt_title,
            secondary_title,
            tags,
            slug,
            layout,
        }: CreateFirstPageRevision,
    ) -> Result<CreateFirstPageRevisionOutput> {
        let txn = ctx.transaction();
        let PageId {
            site_id,
            category_id,
            page_id,
        } = id;
        let tags = normalize_wikidot_tags(tags);

        let make_error = || {
            Error::new(
                format!(
                    "failed to create first page revision for page ID {} in category ID {} on site ID {} by user ID {}",
                    page_id, category_id, site_id, user_id,
                ),
                ErrorType::PageRevision,
            )
        };

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let layout = match layout {
            Some(layout) => layout,
            None => SettingsService::get_layout(ctx, site_id, Some(page_id))
                .await
                .or_raise(make_error)?,
        };
        reject_invalid_latex_source(&wikitext, &slug, &title, &tags, layout)?;

        let (category_slug, page_slug) = split_category(&slug);
        crate::services::TagService::enforce_page_tags(
            ctx,
            site_id,
            category_slug,
            &[],
            &tags,
            Some(user_id),
        )
        .await?;
        let template_wikitext = BlueprintPageService::get_page_template(
            ctx,
            site_id,
            category_slug,
            page_slug,
        )
        .await
        .or_raise(make_error)?;
        let NavigationPageWikitext {
            top_bar_page_wikitext,
            side_bar_page_wikitext,
            ..
        } = SettingsService::get_nav_page_wikitext(ctx, site_id, Some(category_id))
            .await
            .or_raise(make_error)?;
        let followups = first_revision_followups(
            slug.clone(),
            &wikitext,
            template_wikitext.as_deref(),
            top_bar_page_wikitext.as_deref(),
            side_bar_page_wikitext.as_deref(),
        );

        let (wikitext_hash_result, score_result) = join!(
            TextService::create(ctx, wikitext.clone()),
            ScoreService::score(ctx, page_id),
        );
        let (wikitext_hash, score) =
            raise_multiple!(wikitext_hash_result, score_result; make_error);

        let render_input = RenderPageInfo {
            layout,
            slug: &slug,
            title: &title,
            alt_title: alt_title.ref_map(|s| s.as_str()),
            score,
            tags: &tags,
            revision_author: Some(user_id),
            new_revision: true,
        };

        let RenderPageOutput {
            html_output: _,
            errors,
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            compiled_at,
            compiled_generator,
            preview,
            override_title,
            override_description,
            override_header_main,
            override_header_sub,
            override_noindex,
            override_primary_image,
        } = Self::render_and_update_links(
            ctx,
            id,
            wikitext,
            render_input,
            false,
            false,
            None,
        )
        .await
        .or_raise(make_error)?;

        let model = page_revision::ActiveModel {
            revision_type: Set(PageRevisionType::Create),
            revision_number: Set(0),
            page_id: Set(page_id),
            site_id: Set(site_id),
            user_id: Set(user_id),
            changes: Set(ALL_CHANGES.clone()),
            wikitext_hash: Set(wikitext_hash.to_vec()),
            compiled_body_html_hash: Set(compiled_body_html_hash.to_vec()),
            compiled_body_styles_hash: Set(Some(compiled_body_styles_hash.to_vec())),
            compiled_top_bar_html_hash: Set(compiled_top_bar_html_hash.map(Vec::from)),
            compiled_side_bar_html_hash: Set(compiled_side_bar_html_hash.map(Vec::from)),
            compiled_at: Set(compiled_at),
            compiled_generator: Set(compiled_generator),
            preview: Set(preview),
            override_title: Set(override_title),
            override_description: Set(override_description),
            override_header_main: Set(override_header_main),
            override_header_sub: Set(override_header_sub),
            override_noindex: Set(override_noindex),
            override_primary_image: Set(override_primary_image),
            comments: Set(comments),
            hidden: Set(vec![]),
            title: Set(title),
            alt_title: Set(alt_title),
            secondary_title: Set(secondary_title),
            slug: Set(slug.clone()),
            tags: Set(tags),
            ..Default::default()
        };

        let PageRevisionModel { revision_id, .. } =
            model.insert(txn).await.or_raise(make_error)?;

        Ok(CreateFirstPageRevisionOutput {
            revision_id,
            parser_errors: errors,
            followups,
        })
    }

    pub(crate) async fn apply_first_followups(
        ctx: &ServiceContext<'_>,
        id: PageId,
        followups: FirstRevisionFollowups,
    ) -> Result<()> {
        Self::apply_first_followups_at_depth(ctx, id, followups, RerenderDepth::default())
            .await
    }

    pub(crate) async fn apply_first_followups_for_import(
        ctx: &ServiceContext<'_>,
        id: PageId,
        followups: FirstRevisionFollowups,
    ) -> Result<()> {
        Self::apply_first_followups_at_depth(
            ctx,
            id,
            followups,
            RerenderDepth::default().plus_one(),
        )
        .await
    }

    async fn apply_first_followups_at_depth(
        ctx: &ServiceContext<'_>,
        id: PageId,
        FirstRevisionFollowups {
            slug,
            rerender_after_latest_revision,
        }: FirstRevisionFollowups,
        depth: RerenderDepth,
    ) -> Result<()> {
        OutdateService::process_page_create(ctx, id.site_id, id.page_id, &slug, depth)
            .await?;

        if rerender_after_latest_revision {
            Self::rerender(ctx, id, depth, RerenderType::Full).await?;
        }
        Ok(())
    }

    pub async fn create_tombstone(
        ctx: &ServiceContext<'_>,
        CreateTombstonePageRevision {
            site_id,
            page_id,
            user_id,
            comments,
        }: CreateTombstonePageRevision,
        previous: PageRevisionModel,
    ) -> Result<CreatePageRevisionOutput> {
        let txn = ctx.transaction();
        let revision_number = next_revision_number(&previous, site_id, page_id);

        let make_error = || {
            Error::new(
                format!(
                    "failed to create tombstone page revision on page ID {} in site ID {} by user ID {}",
                    page_id, site_id, user_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let PageRevisionModel {
            wikitext_hash,
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            compiled_at,
            compiled_generator,
            preview,
            override_title,
            override_description,
            override_header_main,
            override_header_sub,
            override_noindex,
            override_primary_image,
            title,
            alt_title,
            secondary_title,
            slug,
            tags,
            ..
        } = previous;

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        OutdateService::process_page_delete(
            ctx,
            site_id,
            page_id,
            &slug,
            RerenderDepth::default(),
        )
        .await
        .or_raise(make_error)?;

        ParentService::outdate_parents(ctx, page_id)
            .await
            .or_raise(make_error)?;

        let model = page_revision::ActiveModel {
            revision_type: Set(PageRevisionType::Delete),
            revision_number: Set(revision_number),
            page_id: Set(page_id),
            site_id: Set(site_id),
            user_id: Set(user_id),
            changes: Set(vec![]),
            wikitext_hash: Set(wikitext_hash.to_vec()),
            compiled_body_html_hash: Set(compiled_body_html_hash.to_vec()),
            compiled_body_styles_hash: Set(compiled_body_styles_hash),
            compiled_top_bar_html_hash: Set(compiled_top_bar_html_hash),
            compiled_side_bar_html_hash: Set(compiled_side_bar_html_hash),
            compiled_at: Set(compiled_at),
            compiled_generator: Set(compiled_generator),
            preview: Set(preview),
            override_title: Set(override_title),
            override_description: Set(override_description),
            override_header_main: Set(override_header_main),
            override_header_sub: Set(override_header_sub),
            override_noindex: Set(override_noindex),
            override_primary_image: Set(override_primary_image),
            comments: Set(comments),
            hidden: Set(vec![]),
            title: Set(title),
            alt_title: Set(alt_title),
            secondary_title: Set(secondary_title),
            slug: Set(slug),
            tags: Set(tags),
            ..Default::default()
        };

        let PageRevisionModel { revision_id, .. } =
            model.insert(txn).await.or_raise(make_error)?;

        Ok(CreatePageRevisionOutput {
            revision_id,
            revision_number,
            parser_errors: None,
            lock_recreated: false,
            content_flags: Vec::new(),
            lint_diagnostics: Vec::new(),
        })
    }

    pub(crate) async fn create_resurrection(
        ctx: &ServiceContext<'_>,
        CreateResurrectionPageRevision {
            id,
            user_id,
            comments,
            new_slug,
        }: CreateResurrectionPageRevision,
        previous: PageRevisionModel,
    ) -> Result<PersistedResurrectionPageRevision> {
        let txn = ctx.transaction();
        let PageId {
            site_id,
            category_id,
            page_id,
        } = id;

        let revision_number = next_revision_number(&previous, site_id, page_id);

        let make_error = || {
            Error::new(
                format!(
                    "failed to create resurrection page revision on page ID {} in category ID {} on site ID {} by user ID {}",
                    page_id, category_id, site_id, user_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let PageRevisionModel {
            wikitext_hash,
            mut compiled_body_html_hash,
            mut compiled_body_styles_hash,
            mut compiled_top_bar_html_hash,
            mut compiled_side_bar_html_hash,
            hidden,
            title,
            alt_title,
            secondary_title,
            slug: old_slug,
            tags,
            ..
        } = previous;

        let changes = if old_slug == new_slug {
            vec![]
        } else {
            vec![str!("slug")]
        };

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let (score_result, layout_result) = join!(
            ScoreService::score(ctx, page_id),
            SettingsService::get_layout(ctx, site_id, Some(page_id)),
        );
        let (score, layout) = raise_multiple!(score_result, layout_result; make_error);

        let render_input = RenderPageInfo {
            layout,
            slug: &new_slug,
            title: &title,
            alt_title: alt_title.ref_map(|s| s.as_str()),
            score,
            tags: &tags,
            revision_author: Some(user_id),
            new_revision: true,
        };

        let wikitext = TextService::get(ctx, &wikitext_hash)
            .await
            .or_raise(make_error)?;
        let (category_slug, page_slug) = split_category(&new_slug);
        let template_wikitext = BlueprintPageService::get_page_template(
            ctx,
            site_id,
            category_slug,
            page_slug,
        )
        .await
        .or_raise(make_error)?;
        let NavigationPageWikitext {
            top_bar_page_wikitext,
            side_bar_page_wikitext,
            ..
        } = SettingsService::get_nav_page_wikitext(ctx, site_id, Some(category_id))
            .await
            .or_raise(make_error)?;
        let rerender_after_latest_revision = first_revision_followups(
            new_slug.clone(),
            &wikitext,
            template_wikitext.as_deref(),
            top_bar_page_wikitext.as_deref(),
            side_bar_page_wikitext.as_deref(),
        )
        .rerender_after_latest_revision;
        let RenderPageOutput {
            html_output: _,
            errors,
            compiled_body_html_hash: new_body_html_hash,
            compiled_body_styles_hash: new_body_styles_hash,
            compiled_top_bar_html_hash: new_top_bar_html_hash,
            compiled_side_bar_html_hash: new_side_bar_html_hash,
            compiled_at,
            compiled_generator,
            preview,
            override_title,
            override_description,
            override_header_main,
            override_header_sub,
            override_noindex,
            override_primary_image,
        } = Self::render_and_update_links(
            ctx,
            PageId {
                site_id,
                category_id,
                page_id,
            },
            wikitext,
            render_input,
            false,
            false,
            None,
        )
        .await
        .or_raise(make_error)?;

        replace_hash(&mut compiled_body_html_hash, &new_body_html_hash);
        replace_hash_opt(&mut compiled_body_styles_hash, Some(new_body_styles_hash));
        replace_hash_opt(&mut compiled_top_bar_html_hash, new_top_bar_html_hash);
        replace_hash_opt(&mut compiled_side_bar_html_hash, new_side_bar_html_hash);

        OutdateService::process_page_create(
            ctx,
            site_id,
            page_id,
            &new_slug,
            RerenderDepth::default(),
        )
        .await
        .or_raise(make_error)?;

        ParentService::outdate_parents(ctx, page_id)
            .await
            .or_raise(make_error)?;

        let model = page_revision::ActiveModel {
            revision_type: Set(PageRevisionType::Undelete),
            revision_number: Set(revision_number),
            page_id: Set(page_id),
            site_id: Set(site_id),
            user_id: Set(user_id),
            changes: Set(changes),
            wikitext_hash: Set(wikitext_hash),
            compiled_body_html_hash: Set(compiled_body_html_hash.to_vec()),
            compiled_body_styles_hash: Set(compiled_body_styles_hash),
            compiled_top_bar_html_hash: Set(compiled_top_bar_html_hash),
            compiled_side_bar_html_hash: Set(compiled_side_bar_html_hash),
            compiled_at: Set(compiled_at),
            compiled_generator: Set(compiled_generator),
            preview: Set(preview),
            override_title: Set(override_title),
            override_description: Set(override_description),
            override_header_main: Set(override_header_main),
            override_header_sub: Set(override_header_sub),
            override_noindex: Set(override_noindex),
            override_primary_image: Set(override_primary_image),
            comments: Set(comments),
            hidden: Set(hidden),
            title: Set(title),
            alt_title: Set(alt_title),
            secondary_title: Set(secondary_title),
            slug: Set(new_slug),
            tags: Set(tags),
            ..Default::default()
        };

        let PageRevisionModel { revision_id, .. } =
            model.insert(txn).await.or_raise(make_error)?;

        Ok(PersistedResurrectionPageRevision {
            output: CreatePageRevisionOutput {
                revision_id,
                revision_number,
                parser_errors: Some(errors),
                lock_recreated: false,
                content_flags: Vec::new(),
                lint_diagnostics: Vec::new(),
            },
            rerender_after_latest_revision,
        })
    }

    pub(crate) async fn apply_resurrection_followups(
        ctx: &ServiceContext<'_>,
        id: PageId,
        revision: PersistedResurrectionPageRevision,
    ) -> Result<CreatePageRevisionOutput> {
        if revision.rerender_after_latest_revision {
            Self::rerender(ctx, id, RerenderDepth::default(), RerenderType::Full).await?;
        }
        Ok(revision.output)
    }

    async fn render_and_update_links(
        ctx: &ServiceContext<'_>,
        id: PageId,
        wikitext: String,
        RenderPageInfo {
            layout,
            slug,
            title,
            alt_title,
            score,
            tags,
            revision_author,
            new_revision,
        }: RenderPageInfo<'_>,
        allow_corpus_dense_includes: bool,
        use_inflight_self_include: bool,
        trace: Option<&CorpusRenderTrace>,
    ) -> Result<RenderPageOutput> {
        let PageId {
            site_id,
            category_id,
            page_id,
        } = id;

        let make_error = || {
            Error::new(
                format!(
                    "failed to render and update page links for page ID {} in category ID {} on site ID {}",
                    page_id, category_id, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let site = SiteService::get(ctx, Reference::from(site_id))
            .await
            .or_raise(make_error)?;

        let (category_slug, page_slug) = split_category(slug);
        let current_page_data_form_values =
            parse_static_wikidot_data_form_values(&wikitext);
        let redirect_page_ref = if wikidot_redirect_module_allowed(layout) {
            wikidot_redirect_connection_page_ref(&wikitext, slug)
        } else {
            None
        };
        let template = BlueprintPageService::get_page_template(
            ctx,
            site_id,
            category_slug,
            page_slug,
        )
        .await
        .or_raise(make_error)?;
        let pagepath_backlinks = match template.as_deref() {
            Some(template) => parse_wikidot_data_form_definition(template)
                .filter(|definition| definition.supports_observed_create_edit())
                .and_then(|definition| {
                    parse_observed_wikidot_data_form_values(&definition, &wikitext)
                        .map(|values| (definition, values))
                })
                .map(|(definition, values)| {
                    definition
                        .fields
                        .iter()
                        .filter(|field| field.field_type.as_deref() == Some("pagepath"))
                        .filter_map(|field| values.get(&field.name))
                        .filter(|value| !value.is_empty())
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let page_info = PageInfo {
            page: cow!(page_slug),
            category: cow_opt!(category_slug),
            site: cow!(&site.slug),
            title: cow!(title),
            alt_title: cow_opt!(alt_title),
            score,
            tags: tags.iter().map(|s| cow!(s)).collect(),
            language: cow!(locale_for_ftml(&site.locale)),
        };
        let inflight_include_wikitext =
            use_inflight_self_include.then(|| wikitext.clone());
        let wikitext = BlueprintPageService::apply_loaded_page_template(
            ctx,
            site_id,
            page_id,
            &page_info,
            template,
            wikitext,
            revision_author,
            new_revision,
        )
        .await
        .or_raise(make_error)?;
        let preview_extraction = extract_preview_module_metadata(&wikitext);
        let overrides_extraction =
            extract_metadata_override_modules(&preview_extraction.wikitext);
        let title_block_extraction = extract_title_block(&overrides_extraction.wikitext);
        let wikitext = title_block_extraction.wikitext;

        let mut output = if let Some(trace) = trace {
            debug_assert!(allow_corpus_dense_includes);
            RenderService::render_corpus_page_traced(
                ctx, wikitext, &page_info, layout, id, trace,
            )
            .await
        } else if allow_corpus_dense_includes {
            RenderService::render_corpus_page(ctx, wikitext, &page_info, layout, id).await
        } else {
            RenderService::render_page_with_candidate_data_form_values(
                ctx,
                wikitext,
                &page_info,
                layout,
                id,
                current_page_data_form_values,
                inflight_include_wikitext,
            )
            .await
        }
        .or_raise(make_error)?;

        output.preview = preview_extraction.preview;
        output.override_title = overrides_extraction.override_title;
        output.override_description = overrides_extraction.override_description;
        output.override_header_main = overrides_extraction.override_header_main;
        output.override_header_sub = overrides_extraction.override_header_sub;
        output.override_noindex = overrides_extraction.override_noindex;
        output.override_primary_image = overrides_extraction.override_primary_image;

        if title_block_extraction.spec.is_some() {
            let body = apply_title_block_html(
                std::mem::take(&mut output.html_output.body),
                title,
                title_block_extraction.spec.as_ref(),
            );
            output.compiled_body_html_hash = TextService::create(ctx, body.clone())
                .await
                .or_raise(make_error)?;
            output.html_output.body = body;
        }

        output
            .html_output
            .backlinks
            .internal_links
            .extend(pagepath_backlinks.into_iter().map(PageRef::page_only));

        let mut site_domains = crate::services::DomainService::list_custom(ctx, site_id)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|domain| domain.domain)
            .collect::<Vec<_>>();
        if let Some(preferred) = site.preferred_domain.as_deref() {
            site_domains.push(preferred.to_owned());
        }
        crate::services::link::promote_same_site_backlinks(
            &mut output.html_output.backlinks,
            &site.slug,
            &site_domains,
            &output.html_output.body,
        );

        {
            let _stage = StageGuard::new(
                trace.map(|trace| (trace, CorpusRenderScope::Rerender)),
                CorpusRenderStage::LinkUpdate,
            );
            LinkService::update(
                ctx,
                site_id,
                page_id,
                &output.html_output.backlinks,
                redirect_page_ref,
            )
            .await
            .or_raise(make_error)?;
            LinkService::update_missing_files(
                ctx,
                site_id,
                page_id,
                &site.slug,
                &output.html_output.body,
            )
            .await
            .or_raise(make_error)?;
            LinkService::update_forum_thread_backlinks(
                ctx,
                site_id,
                page_id,
                &output.html_output.body,
                &output.html_output.backlinks,
            )
            .await
            .or_raise(make_error)?;
        }

        {
            let _stage = StageGuard::new(
                trace.map(|trace| (trace, CorpusRenderScope::Rerender)),
                CorpusRenderStage::CompiledText,
            );
            TextService::flush_deferred(ctx)
                .await
                .or_raise(make_error)?;
        }

        Ok(output)
    }

    pub async fn rerender(
        ctx: &ServiceContext<'_>,
        id: PageId,
        depth: RerenderDepth,
        rerender_type: RerenderType,
    ) -> Result<()> {
        Self::rerender_inner(
            ctx,
            id,
            depth,
            rerender_type,
            true,
            RerenderIncludeCeiling::Public,
            None,
        )
        .await
        .map_err(classify_render_lock_error)
    }

    pub(crate) async fn refresh_local_mirror_artifact(
        ctx: &ServiceContext<'_>,
        id: PageId,
    ) -> Result<()> {
        Self::rerender_inner(
            ctx,
            id,
            RerenderDepth::default(),
            RerenderType::Full,
            false,
            RerenderIncludeCeiling::Public,
            None,
        )
        .await
        .map_err(classify_render_lock_error)
    }

    pub(crate) async fn rerender_dependent_for_corpus_finalizer(
        ctx: &ServiceContext<'_>,
        id: PageId,
        depth: RerenderDepth,
        rerender_type: RerenderType,
    ) -> Result<()> {
        Self::rerender_inner(
            ctx,
            id,
            depth,
            rerender_type,
            true,
            RerenderIncludeCeiling::CorpusForImportedRevision,
            None,
        )
        .await
        .map_err(classify_render_lock_error)
    }

    pub(crate) async fn rerender_for_corpus_finalizer_traced(
        ctx: &ServiceContext<'_>,
        id: PageId,
        depth: RerenderDepth,
        rerender_type: RerenderType,
        outdate_dependents: bool,
        trace: &CorpusRenderTrace,
    ) -> Result<()> {
        Self::rerender_inner(
            ctx,
            id,
            depth,
            rerender_type,
            outdate_dependents,
            RerenderIncludeCeiling::Corpus,
            Some(trace),
        )
        .await
        .map_err(classify_render_lock_error)
    }

    async fn check_render_freshness(
        ctx: &ServiceContext<'_>,
        id: PageId,
        revision: &RenderRevision,
    ) -> Result<RenderFreshnessGuard> {
        #[derive(sea_orm::FromQueryResult)]
        struct LatestRevision {
            revision_id: i64,
        }

        let latest = PageRevision::find()
            .select_only()
            .column(page_revision::Column::RevisionId)
            .filter(page_revision::Column::SiteId.eq(id.site_id))
            .filter(page_revision::Column::PageId.eq(id.page_id))
            .order_by_desc(page_revision::Column::RevisionNumber)
            .into_model::<LatestRevision>()
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(format!("failed to get latest revision of page ID {} on site ID {}", id.page_id, id.site_id), ErrorType::PageRevision)
            })?
            .ok_or_else(|| {
                Error::new(format!("failed to get latest revision of page ID {} on site ID {}, page does not exist",id.page_id,id.site_id), ErrorType::PageRevisionNotFound)
            })?;
        if latest.revision_id != revision.revision_id {
            bail!(Error::new(
                format!(
                    "revision {} of page ID {} was superseded by revision {} during render; discarding the stale render",
                    revision.revision_id, id.page_id, latest.revision_id,
                ),
                ErrorType::PageRevision,
            ));
        }

        Ok(RenderFreshnessGuard {
            revision_id: revision.revision_id,
        })
    }

    pub(super) async fn render_revision(
        ctx: &ServiceContext<'_>,
        id: PageId,
        revision: &RenderRevision,
        allow_corpus_dense_includes: bool,
        trace: Option<&CorpusRenderTrace>,
    ) -> Result<FreshRenderOutput> {
        let PageId {
            site_id, page_id, ..
        } = id;

        if ctx.render_ahead_cache().is_none() {
            apply_render_lock_timeout(
                ctx.transaction(),
                ctx.config().render_lock_timeout,
            )
            .await?;
        }

        let (wikitext, score, layout) = {
            let _stage = StageGuard::new(
                trace.map(|trace| (trace, CorpusRenderScope::Rerender)),
                CorpusRenderStage::RenderInputs,
            );
            let inputs = ctx.render_ahead_cache().and_then(|batch| batch.inputs());
            try_join!(
                async {
                    match inputs
                        .and_then(|batch| batch.sources.get(&revision.wikitext_hash))
                    {
                        Some(text) => Ok(text.clone()),
                        None => TextService::get(ctx, &revision.wikitext_hash).await,
                    }
                },
                async {
                    match inputs.and_then(|batch| batch.scores.get(&page_id)) {
                        Some(score) => Ok(*score),
                        None => ScoreService::score(ctx, page_id).await,
                    }
                },
                SettingsService::get_layout(ctx, site_id, Some(page_id)),
            )?
        };

        let render_input = RenderPageInfo {
            layout,
            slug: &revision.slug,
            title: &revision.title,
            alt_title: revision.alt_title.ref_map(|s| s.as_str()),
            score,
            tags: &revision.tags,
            revision_author: None,
            new_revision: false,
        };

        let output = match Self::render_and_update_links(
            ctx,
            id,
            wikitext,
            render_input,
            allow_corpus_dense_includes,
            false,
            trace,
        )
        .await
        {
            Ok(output) => output,
            Err(error) => {
                ctx.discard_uncommitted_text_blocks().await;
                return Err(error);
            }
        };

        let freshness = match Self::check_render_freshness(ctx, id, revision).await {
            Ok(freshness) => freshness,
            Err(error) => {
                ctx.discard_uncommitted_text_blocks().await;
                return Err(error);
            }
        };

        Ok(FreshRenderOutput { output, freshness })
    }

    async fn rerender_inner(
        ctx: &ServiceContext<'_>,
        id: PageId,
        depth: RerenderDepth,
        rerender_type: RerenderType,
        outdate_dependents: bool,
        include_ceiling: RerenderIncludeCeiling,
        trace: Option<&CorpusRenderTrace>,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let PageId {
            site_id,
            category_id,
            page_id,
        } = id;

        let make_error = || {
            Error::new(
                format!(
                    "failed to rerender ({:?}) page ID {} in category ID {} on site ID {}",
                    rerender_type, page_id, category_id, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let revision: RenderRevision = {
            let _stage = StageGuard::new(
                trace.map(|trace| (trace, CorpusRenderScope::Rerender)),
                CorpusRenderStage::RevisionLoad,
            );
            Self::get_latest(ctx, site_id, page_id)
                .await
                .or_raise(make_error)?
                .into()
        };

        info!(
            "Re-rendering revision: site ID {} page ID {} revision ID {} (depth {})",
            site_id, page_id, revision.revision_id, depth,
        );
        let allow_corpus_dense_includes = match include_ceiling {
            RerenderIncludeCeiling::Public => false,
            RerenderIncludeCeiling::Corpus => true,
            RerenderIncludeCeiling::CorpusForImportedRevision => revision.from_wikidot,
        };

        macro_rules! updated_recently {
            ($offset:expr) => {
                is_recently_updated($offset, revision.updated_at, now())
            };
        }

        for &(check_depth, update_offset) in &ctx.config().rerender_skip {
            debug!(
                "Checking rerender-skip rule: depth {check_depth}, updated offset {update_offset:?}"
            );
            if depth.0 >= check_depth && updated_recently!(update_offset) {
                warn!("Skipping rerender job, too deep and updated too recently");
                return Ok(());
            }
        }

        ctx.defer_public_content_cache_invalidate_site(site_id)
            .or_raise(make_error)?;

        let RenderPageOutput {
            html_output: _,
            errors: _,
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            compiled_at,
            compiled_generator,
            preview,
            override_title,
            override_description,
            override_header_main,
            override_header_sub,
            override_noindex,
            override_primary_image,
        } = Self::render_revision(ctx, id, &revision, allow_corpus_dense_includes, trace)
            .await
            .or_raise(make_error)?
            .into_output();

        let model = match rerender_type {
            RerenderType::Full => {
                if outdate_dependents {
                    let _stage = StageGuard::new(
                        trace.map(|trace| (trace, CorpusRenderScope::Rerender)),
                        CorpusRenderStage::Outdate,
                    );
                    OutdateService::process_page_edit(
                        ctx,
                        site_id,
                        page_id,
                        &revision.slug,
                        depth,
                    )
                    .await
                    .or_raise(make_error)?;
                }

                page_revision::ActiveModel {
                    revision_id: Set(revision.revision_id),
                    updated_at: Set(Some(now())),
                    compiled_body_html_hash: Set(compiled_body_html_hash.to_vec()),
                    compiled_body_styles_hash: Set(Some(
                        compiled_body_styles_hash.to_vec(),
                    )),
                    compiled_top_bar_html_hash: Set(
                        compiled_top_bar_html_hash.map(Vec::from)
                    ),
                    compiled_side_bar_html_hash: Set(
                        compiled_side_bar_html_hash.map(Vec::from)
                    ),
                    compiled_at: Set(compiled_at),
                    compiled_generator: Set(compiled_generator),
                    preview: Set(preview),
                    override_title: Set(override_title),
                    override_description: Set(override_description),
                    override_header_main: Set(override_header_main),
                    override_header_sub: Set(override_header_sub),
                    override_noindex: Set(override_noindex),
                    override_primary_image: Set(override_primary_image),
                    ..Default::default()
                }
            }
            RerenderType::NavigationOnly => page_revision::ActiveModel {
                revision_id: Set(revision.revision_id),
                updated_at: Set(Some(now())),
                compiled_body_styles_hash: Set(Some(compiled_body_styles_hash.to_vec())),
                compiled_top_bar_html_hash: Set(compiled_top_bar_html_hash.map(Vec::from)),
                compiled_side_bar_html_hash: Set(
                    compiled_side_bar_html_hash.map(Vec::from)
                ),
                compiled_at: Set(compiled_at),
                compiled_generator: Set(compiled_generator),
                preview: Set(preview),
                override_title: Set(override_title),
                override_description: Set(override_description),
                override_header_main: Set(override_header_main),
                override_header_sub: Set(override_header_sub),
                override_noindex: Set(override_noindex),
                override_primary_image: Set(override_primary_image),
                ..Default::default()
            },
        };

        {
            let _stage = StageGuard::new(
                trace.map(|trace| (trace, CorpusRenderScope::Rerender)),
                CorpusRenderStage::RevisionUpdate,
            );
            model.update(txn).await.or_raise(make_error)?;
        }
        Ok(())
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        UpdatePageRevision {
            site_id,
            page_id,
            revision_id,
            user_id,
            ip_address,
            hidden,
            comments,
        }: UpdatePageRevision,
    ) -> Result<()> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to update page revision ID {} on page ID {} on site ID {} by user ID {}",
                    revision_id, page_id, site_id, user_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let latest = Self::get_latest(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;

        let revision = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::RevisionId.eq(revision_id))
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::PageId.eq(page_id)),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;
        let Some(revision) = revision else {
            bail!(make_error());
        };

        let parsed_hidden = Self::parse_hidden_fields(&hidden)?;

        if revision_id == latest.revision_id && parsed_hidden.wikitext {
            bail!(Error::new(
                "cannot hide latest page revision",
                ErrorType::CannotHideLatestRevision
            ));
        }

        let edit = plan_page_revision_metadata_edit(
            &revision.hidden,
            &hidden,
            &revision.comments,
            comments,
        );

        if edit.is_empty() {
            return Ok(());
        }

        let previously_hidden = Self::parse_hidden_fields(&revision.hidden)?;
        let hidden_changed = edit.hidden;
        let comments_changed = edit.comments.is_some();

        let mut model = revision.into_active_model();
        model.updated_at = Set(Some(now()));
        if hidden_changed {
            model.hidden = Set(hidden);
        }
        if let Some(comments) = edit.comments {
            model.comments = Set(comments);
        }

        model.update(txn).await.or_raise(make_error)?;

        if previously_hidden.wikitext != parsed_hidden.wikitext
            || previously_hidden.compiled != parsed_hidden.compiled
        {
            ctx.defer_public_content_cache_invalidate_site(site_id)?;
            OutdateService::outdate_include_visibility(ctx, site_id, Some(page_id))
                .await?;
        }

        if hidden_changed {
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::PageRevisionVisibilityUpdate {
                    user_id,
                    site_id,
                    page_id,
                    revision_id,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        if comments_changed {
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::PageRevisionCommentUpdate {
                    user_id,
                    site_id,
                    page_id,
                    revision_id,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        Ok(())
    }

    pub async fn get_latest(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<PageRevisionModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get latest revision of page ID {} on site ID {}",
                    page_id, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let txn = ctx.transaction();
        let revision_opt = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::PageId.eq(page_id)),
            )
            .order_by_desc(page_revision::Column::RevisionNumber)
            .one(txn)
            .await
            .or_raise(make_error)?;

        match revision_opt {
            Some(revision) => Ok(revision),
            None => bail!(Error::new(
                format!(
                    "failed to get latest revision of page ID {} on site ID {}, page does not exist",
                    page_id, site_id,
                ),
                ErrorType::PageRevisionNotFound,
            )),
        }
    }

    /// [`Self::get_latest`] for many pages with one query, by site and page ID.
    /// A page without a revision has no entry.
    pub async fn get_latest_batch(
        ctx: &ServiceContext<'_>,
        page_ids: impl IntoIterator<Item = i64>,
    ) -> Result<HashMap<(i64, i64), PageRevisionModel>> {
        let page_ids = page_ids.into_iter().collect::<Vec<_>>();
        if page_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let revisions = PageRevision::find()
            .distinct_on([page_revision::Column::SiteId, page_revision::Column::PageId])
            .filter(page_revision::Column::PageId.eq_any(page_ids))
            .order_by_asc(page_revision::Column::SiteId)
            .order_by_asc(page_revision::Column::PageId)
            .order_by_desc(page_revision::Column::RevisionNumber)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to get latest revisions", ErrorType::PageRevision)
            })?;
        Ok(revisions
            .into_iter()
            .map(|revision| ((revision.site_id, revision.page_id), revision))
            .collect())
    }

    pub async fn get_earliest_optional(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<Option<PageRevisionModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get earliest revision of page ID {} on site ID {}",
                    page_id, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::PageId.eq(page_id)),
            )
            .order_by_asc(page_revision::Column::RevisionNumber)
            .order_by_asc(page_revision::Column::RevisionId)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)
    }

    async fn get_latest_text_optional(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
        text_column: page_revision::Column,
    ) -> Result<Option<String>> {
        let page_condition = match reference {
            Reference::Id(page_id) => page_revision::Column::PageId.eq(page_id),
            Reference::Slug(page_slug) => {
                page_revision::Column::Slug.eq(trim_default(page_slug.as_ref()))
            }
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to get latest '{:?}' text data for revision in site ID {}",
                    text_column, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let txn = ctx.transaction();
        let text = Text::find()
            .select_only()
            .column(text::Column::Contents)
            .filter(
                text::Column::Hash.in_subquery(
                    Query::select()
                        .column(text_column)
                        .from(page_revision::Entity)
                        .and_where(page_revision::Column::SiteId.eq(site_id))
                        .and_where(page_condition)
                        .order_by(page_revision::Column::RevisionNumber, Order::Desc)
                        .limit(1)
                        .to_owned(),
                ),
            )
            .into_tuple()
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(text)
    }

    pub async fn get_wikitext_optional(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<Option<String>> {
        Self::get_latest_text_optional(
            ctx,
            site_id,
            reference,
            page_revision::Column::WikitextHash,
        )
        .await
    }

    pub(crate) async fn load_ahead_include_source(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        batch: &crate::services::context::RenderAheadCache,
    ) -> Result<Option<Arc<str>>> {
        let row = PageRevision::find()
            .select_only()
            .column(page_revision::Column::RevisionId)
            .column(text::Column::Contents)
            .join(JoinType::LeftJoin, page_revision::Relation::Text1.def())
            .filter(page_revision::Column::SiteId.eq(site_id))
            .filter(page_revision::Column::PageId.eq(page_id))
            .order_by_desc(page_revision::Column::RevisionNumber)
            .into_tuple::<(i64, Option<String>)>()
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load include source", ErrorType::PageRevision)
            })?;
        Ok(row.and_then(|(revision, contents)| {
            let source = Arc::<str>::from(contents?);
            batch.remember_include_source(site_id, page_id, revision, &source);
            Some(source)
        }))
    }

    pub async fn get_wikitext_optional_batch(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ids: &[i64],
    ) -> Result<BTreeMap<i64, Option<Arc<str>>>> {
        let mut wikitext = page_ids
            .iter()
            .copied()
            .map(|page_id| (page_id, None))
            .collect::<BTreeMap<_, _>>();
        if page_ids.is_empty() {
            return Ok(wikitext);
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to get latest wikitext for {} pages in site ID {}",
                    page_ids.len(),
                    site_id,
                ),
                ErrorType::PageRevision,
            )
        };
        let rows = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .column(page::Column::LatestRevisionId)
            .column(text::Column::Contents)
            .join(JoinType::LeftJoin, page::Relation::PageRevision.def())
            .join(JoinType::LeftJoin, page_revision::Relation::Text1.def())
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::PageId.is_in(page_ids.iter().copied()))
            .into_tuple::<(i64, Option<i64>, Option<String>)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        for (page_id, revision, contents) in rows {
            let contents = contents.map(Arc::<str>::from);
            if let (Some(batch), Some(revision), Some(source)) =
                (ctx.render_ahead_cache(), revision, &contents)
            {
                batch.remember_include_source(site_id, page_id, revision, source);
            }
            wikitext.insert(page_id, contents);
        }
        Ok(wikitext)
    }

    pub async fn get_latest_title_and_wikitext_batch(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ids: &[i64],
    ) -> Result<BTreeMap<i64, Option<(String, String)>>> {
        if page_ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to get latest revision summaries for {} pages in site ID {}",
                    page_ids.len(),
                    site_id,
                ),
                ErrorType::PageRevision,
            )
        };
        let rows = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .column(page_revision::Column::Title)
            .column(text::Column::Contents)
            .join(JoinType::LeftJoin, page::Relation::PageRevision.def())
            .join(JoinType::LeftJoin, page_revision::Relation::Text1.def())
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::PageId.is_in(page_ids.iter().copied()))
            .into_tuple::<(i64, Option<String>, Option<String>)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut summaries = page_ids
            .iter()
            .copied()
            .map(|page_id| (page_id, None))
            .collect::<BTreeMap<_, _>>();
        for (page_id, title, contents) in rows {
            if let (Some(title), Some(contents)) = (title, contents) {
                summaries.insert(page_id, Some((title, contents)));
            }
        }
        Ok(summaries)
    }

    pub async fn get_compiled_body_html_optional_batch(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ids: &[i64],
    ) -> Result<BTreeMap<i64, Option<String>>> {
        let mut compiled_html = page_ids
            .iter()
            .copied()
            .map(|page_id| (page_id, None))
            .collect::<BTreeMap<_, _>>();
        if page_ids.is_empty() {
            return Ok(compiled_html);
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to get latest compiled body HTML for {} pages in site ID {}",
                    page_ids.len(),
                    site_id,
                ),
                ErrorType::PageRevision,
            )
        };
        let rows = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .column(text::Column::Contents)
            .join(JoinType::LeftJoin, page::Relation::PageRevision.def())
            .join(JoinType::LeftJoin, page_revision::Relation::Text4.def())
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::PageId.is_in(page_ids.iter().copied()))
            .into_tuple::<(i64, Option<String>)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        compiled_html.extend(rows);
        Ok(compiled_html)
    }

    /// Batch-loads the latest compiled body HTML and wikitext for `page_ids` in `site_id`
    /// in a single grouped query, so callers can detect visibility-sensitive pages without
    /// per-row queries or re-renders.
    pub async fn get_compiled_body_html_with_wikitext_optional_batch(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ids: &[i64],
    ) -> Result<BTreeMap<i64, (Option<String>, Option<String>)>> {
        let mut results = page_ids
            .iter()
            .copied()
            .map(|page_id| (page_id, (None, None)))
            .collect::<BTreeMap<_, _>>();
        if page_ids.is_empty() {
            return Ok(results);
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to get latest compiled body HTML and wikitext for {} pages in site ID {}",
                    page_ids.len(),
                    site_id,
                ),
                ErrorType::PageRevision,
            )
        };
        let compiled_alias = Alias::new("compiled_body_text");
        let wikitext_alias = Alias::new("wikitext_text");
        let rows = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .expr_as(
                Expr::col((compiled_alias.clone(), text::Column::Contents)),
                "compiled_body_html",
            )
            .expr_as(
                Expr::col((wikitext_alias.clone(), text::Column::Contents)),
                "wikitext",
            )
            .join(JoinType::LeftJoin, page::Relation::PageRevision.def())
            .join_as(
                JoinType::LeftJoin,
                page_revision::Relation::Text4.def(),
                compiled_alias,
            )
            .join_as(
                JoinType::LeftJoin,
                page_revision::Relation::Text1.def(),
                wikitext_alias,
            )
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::PageId.is_in(page_ids.iter().copied()))
            .into_tuple::<(i64, Option<String>, Option<String>)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        for (page_id, compiled_html, wikitext) in rows {
            results.insert(page_id, (compiled_html, wikitext));
        }
        Ok(results)
    }

    pub async fn get_wikitext_scalar_count_optional_batch(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ids: &[i64],
    ) -> Result<BTreeMap<i64, Option<usize>>> {
        let mut page_sizes = page_ids
            .iter()
            .copied()
            .map(|page_id| (page_id, None))
            .collect::<BTreeMap<_, _>>();
        if page_ids.is_empty() {
            return Ok(page_sizes);
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to get latest wikitext scalar counts for {} pages in site ID {}",
                    page_ids.len(),
                    site_id,
                ),
                ErrorType::PageRevision,
            )
        };
        let rows = Page::find()
            .select_only()
            .column(page::Column::PageId)
            .expr_as(
                SimpleExpr::Custom(
                    "COALESCE((
                        SELECT snapshot.wikidot_size
                        FROM wikidot_page_snapshot snapshot
                        WHERE snapshot.page_id = page.page_id
                    ), text.character_count)"
                        .into(),
                ),
                "wikidot_page_size",
            )
            .join(JoinType::LeftJoin, page::Relation::PageRevision.def())
            .join(JoinType::LeftJoin, page_revision::Relation::Text1.def())
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::PageId.is_in(page_ids.iter().copied()))
            .into_tuple::<(i64, Option<i64>)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        for (page_id, page_size) in rows {
            let page_size = page_size
                .map(usize::try_from)
                .transpose()
                .map_err(|_| make_error())?;
            page_sizes.insert(page_id, page_size);
        }
        Ok(page_sizes)
    }

    pub async fn get_revision_count_batch(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ids: &[i64],
    ) -> Result<BTreeMap<i64, u64>> {
        if page_ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to count revisions for {} pages in site ID {}",
                    page_ids.len(),
                    site_id,
                ),
                ErrorType::PageRevision,
            )
        };
        let rows = PageRevision::find()
            .select_only()
            .column(page_revision::Column::PageId)
            .column_as(page_revision::Column::RevisionId.count(), "revision_count")
            .join(JoinType::InnerJoin, page_revision::Relation::Page.def())
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page_revision::Column::PageId.is_in(page_ids.iter().copied()))
            .group_by(page_revision::Column::PageId)
            .into_tuple::<(i64, i64)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        rows.into_iter()
            .map(|(page_id, revision_count)| {
                let revision_count =
                    u64::try_from(revision_count).map_err(|_| make_error())?;
                Ok((page_id, revision_count))
            })
            .collect()
    }

    pub async fn get_wikitext(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<String> {
        find_or_error!(
            Self::get_wikitext_optional(ctx, site_id, reference),
            "page revision",
            PageRevision,
        )
    }

    pub async fn get_compiled_html_optional(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        reference: Reference<'_>,
    ) -> Result<Option<String>> {
        Self::get_latest_text_optional(
            ctx,
            site_id,
            reference,
            page_revision::Column::CompiledBodyHtmlHash,
        )
        .await
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        GetPageRevision {
            site_id,
            page_id,
            revision_number,
        }: GetPageRevision,
    ) -> Result<Option<PageRevisionModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get page revision from page ID {} on site ID {}",
                    page_id, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let txn = ctx.transaction();
        let revision = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::PageId.eq(page_id))
                    .add(page_revision::Column::RevisionNumber.eq(revision_number)),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(revision)
    }

    pub async fn get_coordinate_by_id(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        revision_id: i64,
    ) -> Result<Option<PageRevisionCoordinate>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to resolve page revision ID {} on site ID {}",
                    revision_id, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let coordinate = PageRevision::find()
            .select_only()
            .column(page_revision::Column::PageId)
            .column(page_revision::Column::RevisionNumber)
            .filter(
                Condition::all()
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::RevisionId.eq(revision_id)),
            )
            .into_tuple::<(i64, i32)>()
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(
            coordinate.map(|(page_id, revision_number)| PageRevisionCoordinate {
                page_id,
                revision_number,
            }),
        )
    }

    pub async fn get_diff(
        ctx: &ServiceContext<'_>,
        GetPageRevisionDiff {
            site_id,
            page_id,
            from_revision_number,
            to_revision_number,
        }: GetPageRevisionDiff,
    ) -> Result<Option<PageRevisionDiffOutput>> {
        let (from_revision, to_revision) = try_join!(
            Self::get_optional(
                ctx,
                GetPageRevision {
                    site_id,
                    page_id,
                    revision_number: from_revision_number,
                },
            ),
            Self::get_optional(
                ctx,
                GetPageRevision {
                    site_id,
                    page_id,
                    revision_number: to_revision_number,
                },
            ),
        )?;
        let (Some(from_revision), Some(to_revision)) = (from_revision, to_revision)
        else {
            return Ok(None);
        };
        if [
            from_revision.hidden.as_slice(),
            to_revision.hidden.as_slice(),
        ]
        .into_iter()
        .flatten()
        .any(|field| field == "wikitext")
        {
            return Ok(None);
        }

        let (from_wikitext, to_wikitext) = try_join!(
            TextService::get(ctx, &from_revision.wikitext_hash),
            TextService::get(ctx, &to_revision.wikitext_hash),
        )?;
        let lines = tokio::time::timeout(
            ctx.config().render_timeout,
            tokio::task::spawn_blocking(move || {
                build_revision_diff(&from_wikitext, &to_wikitext)
            }),
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to build revision diff due to timeout",
                ErrorType::RenderTimeout,
            )
        })?
        .or_raise(|| {
            Error::new("failed to join revision diff task", ErrorType::Render)
        })??;

        Ok(Some(PageRevisionDiffOutput {
            site_id,
            page_id,
            from_revision_number,
            to_revision_number,
            lines,
        }))
    }

    pub async fn get_blame(
        ctx: &ServiceContext<'_>,
        GetPageRevisionBlame {
            site_id,
            page_id,
            revision_number,
        }: GetPageRevisionBlame,
    ) -> Result<Option<PageRevisionBlameOutput>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to compute revision blame for page ID {page_id} in site ID {site_id}"
                ),
                ErrorType::PageRevision,
            )
        };

        let mut query = PageRevision::find()
            .filter(page_revision::Column::SiteId.eq(site_id))
            .filter(page_revision::Column::PageId.eq(page_id))
            .order_by_asc(page_revision::Column::RevisionNumber);
        if let Some(max_rev) = revision_number {
            query = query.filter(page_revision::Column::RevisionNumber.lte(max_rev));
        }
        let mut revisions = query.all(ctx.transaction()).await.or_raise(make_error)?;
        if revisions.is_empty() {
            return Ok(None);
        }
        if let Some(requested_rev) = revision_number
            && revisions
                .last()
                .is_none_or(|rev| rev.revision_number != requested_rev)
        {
            return Ok(None);
        }
        let target = revisions.last().cloned().expect("revisions non-empty");
        if target.hidden.iter().any(|field| field == "wikitext") {
            return Ok(None);
        }
        if revisions.len() > MAX_BLAME_REVISIONS {
            let drop_count = revisions.len() - MAX_BLAME_REVISIONS;
            revisions.drain(0..drop_count);
        }

        revisions.retain(|rev| !rev.hidden.iter().any(|field| field == "wikitext"));
        let sources = TextService::get_all(
            ctx,
            revisions.iter().map(|rev| rev.wikitext_hash.as_slice()),
        )
        .await
        .or_raise(make_error)?;
        let inputs = revisions
            .into_iter()
            .zip(sources)
            .map(|(rev, wikitext)| BlameRevisionInput {
                revision_id: rev.revision_id,
                revision_number: rev.revision_number,
                user_id: rev.user_id,
                created_at: rev.created_at,
                comments: if rev.hidden.iter().any(|field| field == "comments") {
                    String::new()
                } else {
                    rev.comments
                },
                wikitext,
            })
            .collect::<Vec<_>>();

        let lines = tokio::time::timeout(
            ctx.config().render_timeout,
            tokio::task::spawn_blocking(move || compute_revision_blame(&inputs)),
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to compute revision blame due to timeout",
                ErrorType::RenderTimeout,
            )
        })?
        .or_raise(|| {
            Error::new("failed to join revision blame task", ErrorType::Render)
        })??;

        Ok(Some(PageRevisionBlameOutput {
            site_id,
            page_id,
            revision_id: target.revision_id,
            revision_number: target.revision_number,
            lines,
        }))
    }

    #[inline]
    pub async fn get(
        ctx: &ServiceContext<'_>,
        input: GetPageRevision,
    ) -> Result<PageRevisionModel> {
        find_or_error!(
            Self::get_optional(ctx, input),
            "page revision",
            PageRevision,
        )
    }

    pub async fn get_direct(
        ctx: &ServiceContext<'_>,
        revision_id: i64,
    ) -> Result<PageRevisionModel> {
        find_or_error!(
            Self::get_direct_optional(ctx, revision_id),
            "page revision",
            PageRevision
        )
    }

    pub async fn get_direct_optional(
        ctx: &ServiceContext<'_>,
        revision_id: i64,
    ) -> Result<Option<PageRevisionModel>> {
        let txn = ctx.transaction();
        let revision = PageRevision::find_by_id(revision_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get page revision ID {} directly", revision_id),
                    ErrorType::PageRevision,
                )
            })?;

        Ok(revision)
    }

    pub async fn get_revisions(
        ctx: &ServiceContext<'_>,
        revision_ids: Vec<i64>,
    ) -> Result<Vec<PageRevisionModel>> {
        let txn = ctx.transaction();
        let revisions = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::RevisionId.is_in(revision_ids.clone())),
            )
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to get page revisions ID {:?} directly",
                        revision_ids
                    ),
                    ErrorType::PageRevision,
                )
            })?;
        Ok(revisions)
    }

    pub async fn count(
        ctx: &ServiceContext<'_>,
        CountPageRevisions { site_id, page_id }: CountPageRevisions,
    ) -> Result<NonZeroI32> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get page revision count for page ID {} on site ID {}",
                    page_id, site_id,
                ),
                ErrorType::PageRevision,
            )
        };

        let txn = ctx.transaction();
        let row_count = PageRevision::find()
            .filter(
                Condition::all()
                    .add(page_revision::Column::SiteId.eq(site_id))
                    .add(page_revision::Column::PageId.eq(page_id)),
            )
            .count(txn)
            .await
            .or_raise(make_error)?
            .try_into_i32()
            .or_raise(make_error)?;

        match NonZeroI32::new(row_count) {
            Some(count) => Ok(count),
            None => bail!(Error::new(
                format!(
                    "cannot count page revisions, page ID {} does not exist on site ID {}",
                    page_id, site_id,
                ),
                ErrorType::PageRevision
            )),
        }
    }

    pub async fn get_range(
        ctx: &ServiceContext<'_>,
        GetPageRevisionRange {
            site_id,
            page_id,
            revision_number,
            revision_direction,
            limit,
        }: GetPageRevisionRange,
    ) -> Result<Vec<PageRevisionModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get {} page revisions from number {} on page ID {} in site ID {} (max {})",
                    revision_direction.name(),
                    revision_number,
                    page_id,
                    site_id,
                    limit,
                ),
                ErrorType::PageRevision,
            )
        };

        let revision_condition = {
            use page_revision::Column::RevisionNumber;

            let revision_number = if revision_number >= 0 {
                revision_number
            } else {
                i32::MAX
            };

            match revision_direction {
                FetchDirection::Before => RevisionNumber.lte(revision_number),
                FetchDirection::After => RevisionNumber.gte(revision_number),
            }
        };

        let txn = ctx.transaction();
        let mut query = PageRevision::find().filter(
            Condition::all()
                .add(page_revision::Column::SiteId.eq(site_id))
                .add(page_revision::Column::PageId.eq(page_id))
                .add(revision_condition),
        );

        query = match revision_direction {
            FetchDirection::Before => {
                query.order_by_desc(page_revision::Column::RevisionNumber)
            }
            FetchDirection::After => {
                query.order_by_asc(page_revision::Column::RevisionNumber)
            }
        };

        let revisions = query.limit(limit).all(txn).await.or_raise(make_error)?;

        Ok(revisions)
    }
}

pub(crate) fn build_revision_diff(
    from: &str,
    to: &str,
) -> Result<Vec<PageRevisionDiffLine>> {
    let from_lines = from.lines().count() + usize::from(from.ends_with('\n'));
    let to_lines = to.lines().count() + usize::from(to.ends_with('\n'));
    let cells = from_lines.checked_mul(to_lines);
    let max_line_bytes = from
        .lines()
        .chain(to.lines())
        .map(str::len)
        .max()
        .unwrap_or_default();
    let comparison_bytes = cells.and_then(|cells| cells.checked_mul(max_line_bytes));
    if from_lines > MAX_REVISION_DIFF_LINES
        || to_lines > MAX_REVISION_DIFF_LINES
        || cells.is_none_or(|cells| cells > MAX_REVISION_DIFF_CELLS)
        || comparison_bytes.is_none_or(|bytes| bytes > MAX_REVISION_DIFF_COMPARISON_BYTES)
    {
        bail!(Error::new(
            "revision diff exceeds the bounded line budget",
            ErrorType::BadRequest,
        ));
    }

    Ok(diff::lines(from, to)
        .into_iter()
        .map(|line| match line {
            diff::Result::Left(text) => PageRevisionDiffLine {
                kind: PageRevisionDiffLineKind::Removed,
                text: text.to_owned(),
            },
            diff::Result::Right(text) => PageRevisionDiffLine {
                kind: PageRevisionDiffLineKind::Added,
                text: text.to_owned(),
            },
            diff::Result::Both(text, _) => PageRevisionDiffLine {
                kind: PageRevisionDiffLineKind::Unchanged,
                text: text.to_owned(),
            },
        })
        .collect())
}

#[derive(Debug, Clone)]
pub(crate) struct BlameRevisionInput {
    pub revision_id: i64,
    pub revision_number: i32,
    pub user_id: i64,
    pub created_at: time::OffsetDateTime,
    pub comments: String,
    pub wikitext: String,
}

pub(crate) fn compute_revision_blame(
    revisions: &[BlameRevisionInput],
) -> Result<Vec<PageRevisionBlameLine>> {
    let Some((first, rest)) = revisions.split_first() else {
        return Ok(Vec::new());
    };

    let split_lines = |src: &str| -> Vec<String> {
        if src.is_empty() {
            return Vec::new();
        }
        src.lines().map(ToOwned::to_owned).collect()
    };

    let mut current: Vec<PageRevisionBlameLine> = split_lines(&first.wikitext)
        .into_iter()
        .enumerate()
        .map(|(idx, text)| PageRevisionBlameLine {
            line_number: idx + 1,
            text,
            revision_id: first.revision_id,
            revision_number: first.revision_number,
            user_id: first.user_id,
            created_at: first.created_at,
            comments: first.comments.clone(),
        })
        .collect();

    for rev in rest {
        let prev_lines: Vec<&str> =
            current.iter().map(|line| line.text.as_str()).collect();
        let next_lines_owned = split_lines(&rev.wikitext);
        let next_lines: Vec<&str> = next_lines_owned.iter().map(String::as_str).collect();

        let cells = prev_lines.len().checked_mul(next_lines.len());
        if prev_lines.len() > MAX_REVISION_DIFF_LINES
            || next_lines.len() > MAX_REVISION_DIFF_LINES
            || cells.is_none_or(|c| c > MAX_REVISION_DIFF_CELLS)
        {
            bail!(Error::new(
                "revision blame exceeds the bounded line budget",
                ErrorType::BadRequest,
            ));
        }

        let mut next_blame = Vec::with_capacity(next_lines.len());
        let mut prev_idx = 0usize;
        for step in diff::slice(&prev_lines, &next_lines) {
            match step {
                diff::Result::Left(_) => {
                    prev_idx += 1;
                }
                diff::Result::Both(_, _) => {
                    let mut existing = current[prev_idx].clone();
                    prev_idx += 1;
                    existing.line_number = next_blame.len() + 1;
                    next_blame.push(existing);
                }
                diff::Result::Right(text) => {
                    next_blame.push(PageRevisionBlameLine {
                        line_number: next_blame.len() + 1,
                        text: (*text).to_owned(),
                        revision_id: rev.revision_id,
                        revision_number: rev.revision_number,
                        user_id: rev.user_id,
                        created_at: rev.created_at,
                        comments: rev.comments.clone(),
                    });
                }
            }
        }
        current = next_blame;
    }

    Ok(current)
}

#[cfg(test)]
mod create_tests;
#[cfg(test)]
mod rerender_tests;
#[cfg(test)]
mod revision_diff_tests {
    use super::PageRevisionDiffLineKind;
    use super::build_revision_diff;

    fn kinds(
        lines: &[super::PageRevisionDiffLine],
    ) -> Vec<(PageRevisionDiffLineKind, &str)> {
        lines
            .iter()
            .map(|line| (line.kind, line.text.as_str()))
            .collect()
    }

    #[test]
    fn empty_sources_produce_exact_typed_empty_edges() {
        use PageRevisionDiffLineKind::{Added, Removed, Unchanged};

        let both_empty_diff =
            build_revision_diff("", "").expect("empty diff should build");
        assert!(
            both_empty_diff.iter().all(|line| line.kind == Unchanged),
            "empty/empty must not fabricate changes: {:?}",
            kinds(&both_empty_diff),
        );

        assert_eq!(
            kinds(
                &build_revision_diff("", "alpha").expect("one-sided diff should build")
            ),
            [(Added, "alpha")],
        );
        assert_eq!(
            kinds(
                &build_revision_diff("alpha", "").expect("one-sided diff should build")
            ),
            [(Removed, "alpha")],
        );
    }

    #[test]
    fn rejects_expensive_long_line_comparisons_before_diff() {
        let from = (0..2_000)
            .map(|index| format!("{index:04}{}", "a".repeat(1_020)))
            .collect::<Vec<_>>()
            .join("\n");
        let to = from.replace('a', "b");

        let error =
            build_revision_diff(&from, &to).expect_err("comparison budget must reject");
        assert!(error.to_string().contains("bounded line budget"));
    }
}

#[derive(Debug, Copy, Clone)]
struct RenderPageInfo<'a> {
    layout: Layout,
    slug: &'a str,
    title: &'a str,
    alt_title: Option<&'a str>,
    score: ScoreValue,
    tags: &'a [String],
    revision_author: Option<i64>,
    new_revision: bool,
}

#[inline]
fn replace_hash(dest: &mut [u8], src: &[u8]) {
    debug_assert_eq!(
        dest.len(),
        src.len(),
        "Lengths of hash buffers are not equal",
    );

    dest.copy_from_slice(src);
}

fn replace_hash_opt<B: AsRef<[u8]>>(dest: &mut Option<Vec<u8>>, src: Option<B>) {
    let src = match src {
        None => {
            *dest = None;
            return;
        }

        Some(ref bytes) => bytes.as_ref(),
    };

    if let Some(dest) = dest {
        replace_hash(dest, src);
        return;
    }

    debug_assert!(dest.is_none(), "Destination not None after check");
    *dest = Some(src.to_vec());
}

fn next_revision_number(previous: &PageRevisionModel, site_id: i64, page_id: i64) -> i32 {
    assert_eq!(
        previous.site_id, site_id,
        "Previous revision has an inconsistent site ID",
    );
    assert_eq!(
        previous.page_id, page_id,
        "Previous revision has an inconsistent page ID",
    );

    previous.revision_number + 1
}

#[test]
fn test_replace_hash_opt() {
    macro_rules! test {
        ($dest:expr, $src:expr => $expected:expr $(,)?) => {{
            let dest_raw: Option<&[u8]> = $dest;
            let mut dest = dest_raw.map(Vec::from);

            let expected_raw: Option<&[u8]> = $expected;
            let expected = expected_raw.map(Vec::from);

            let src: Option<&[u8]> = $src;

            replace_hash_opt(&mut dest, src);

            assert_eq!(
                dest, expected,
                "Actual optional buffer doesn't match expected",
            );
        }};
    }

    test!(None, None => None);
    test!(None, Some(b"bar") => Some(b"bar"));
    test!(Some(b"foo"), None => None);
    test!(Some(b"foo"), Some(b"bar") => Some(b"bar"));
}

#[test]
fn first_revision_followups_keep_static_pages_single_pass() {
    let followups =
        first_revision_followups(str!("guide"), "ordinary page text", None, None, None);

    assert_eq!(followups.slug, "guide");
    assert!(!followups.rerender_after_latest_revision);
}

#[test]
fn first_revision_followups_detect_runtime_content_in_page_or_template() {
    let page_followups = first_revision_followups(
        str!("guide"),
        "[[module\tListPages \t tags=\"+fresh\"]]",
        None,
        None,
        None,
    );
    let template_followups = first_revision_followups(
        str!("guide"),
        "ordinary page text",
        Some("[[ \t include component:license]]"),
        None,
        None,
    );
    let pages_followups =
        first_revision_followups(str!("guide"), "[[module Pages]]", None, None, None);

    assert!(page_followups.rerender_after_latest_revision);
    assert!(template_followups.rerender_after_latest_revision);
    assert!(pages_followups.rerender_after_latest_revision);
}

#[test]
fn first_revision_followups_ignore_literal_and_invalid_runtime_markers() {
    for source in [
        "[[code]]\n[[module ListPages tags=\"+fresh\"]]%%fullname%%[[/module]]\n[[/code]]",
        "@@[[module ListPages tags=\"+fresh\"]]%%fullname%%[[/module]]@@",
        "[[module ListPagesExtra tags=\"+fresh\"]]%%fullname%%[[/module]]",
        "[[code]]\n[[module CountPages tags=\"+fresh\"]]%%total%%[[/module]]\n[[/code]]",
        "[[code]]\n[[module Pages]]\n[[/code]]",
        "[[module TagCloud mode=\"2d\" mode=\"3d\"]]",
        "[[code]]\n[[include component:license]]\n[[/code]]",
        "[[include]]",
        "[[include component:license",
        ">[[include component:license]]",
        "[[\rinclude component:license]]",
        "[[[!-- parser-space --]include component:license]]",
    ] {
        let followups = first_revision_followups(str!("guide"), source, None, None, None);
        assert!(
            !followups.rerender_after_latest_revision,
            "inert source must not schedule a second first-revision render: {source}",
        );
    }
}

#[test]
fn wikidot_tags_are_stored_lower_cased() {
    assert_eq!(
        normalize_wikidot_tags(vec![
            "DH2MtagA".to_owned(),
            "already-lower".to_owned(),
            "_Hidden".to_owned(),
        ]),
        ["dh2mtaga", "already-lower", "_hidden"],
    );
    assert_eq!(normalize_wikidot_tags(Vec::new()), Vec::<String>::new());
}

#[cfg(test)]
mod revision_metadata_edit_tests {
    use super::plan_page_revision_metadata_edit;

    fn hidden(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn unchanged_metadata_is_a_no_op() {
        let current = hidden(&["comments"]);

        let edit = plan_page_revision_metadata_edit(&current, &current, "note", None);
        assert!(edit.is_empty());

        let edit = plan_page_revision_metadata_edit(
            &current,
            &current,
            "note",
            Some("note".to_owned()),
        );
        assert!(edit.is_empty());
    }

    #[test]
    fn comment_replacement_is_planned_independently_of_hidden() {
        let current = hidden(&["comments"]);

        let edit = plan_page_revision_metadata_edit(
            &current,
            &current,
            "old comment",
            Some("new comment".to_owned()),
        );
        assert!(!edit.hidden);
        assert_eq!(edit.comments.as_deref(), Some("new comment"));

        let edit = plan_page_revision_metadata_edit(
            &current,
            &hidden(&[]),
            "old comment",
            Some("new comment".to_owned()),
        );
        assert!(edit.hidden);
        assert_eq!(edit.comments.as_deref(), Some("new comment"));
    }

    #[test]
    fn omitted_comment_keeps_the_stored_comment() {
        let edit = plan_page_revision_metadata_edit(
            &hidden(&[]),
            &hidden(&["wikitext"]),
            "stored comment",
            None,
        );
        assert!(edit.hidden);
        assert!(edit.comments.is_none());
    }
}

#[cfg(test)]
mod revision_blame_tests {
    use super::{BlameRevisionInput, compute_revision_blame};
    use time::OffsetDateTime;

    fn make_rev(
        revision_id: i64,
        revision_number: i32,
        user_id: i64,
        comments: &str,
        wikitext: &str,
    ) -> BlameRevisionInput {
        BlameRevisionInput {
            revision_id,
            revision_number,
            user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            comments: comments.to_owned(),
            wikitext: wikitext.to_owned(),
        }
    }

    #[test]
    fn blame_tracks_line_origins_across_edits_insertions_and_deletions() {
        let revs = vec![
            make_rev(10, 0, 100, "initial", "alpha\nbeta\ngamma"),
            make_rev(11, 1, 200, "edit beta", "alpha\nbeta-v2\ngamma\ndelta"),
            make_rev(12, 2, 300, "drop alpha", "beta-v2\ngamma\ndelta"),
        ];
        let blame = compute_revision_blame(&revs).expect("blame should succeed");
        assert_eq!(blame.len(), 3);

        assert_eq!(blame[0].line_number, 1);
        assert_eq!(blame[0].text, "beta-v2");
        assert_eq!(blame[0].revision_id, 11);
        assert_eq!(blame[0].user_id, 200);

        assert_eq!(blame[1].line_number, 2);
        assert_eq!(blame[1].text, "gamma");
        assert_eq!(blame[1].revision_id, 10);
        assert_eq!(blame[1].user_id, 100);

        assert_eq!(blame[2].line_number, 3);
        assert_eq!(blame[2].text, "delta");
        assert_eq!(blame[2].revision_id, 11);
        assert_eq!(blame[2].user_id, 200);
    }

    #[test]
    fn blame_handles_empty_history_and_empty_wikitext() {
        assert!(
            compute_revision_blame(&[])
                .expect("empty history")
                .is_empty()
        );
        let revs = vec![make_rev(1, 0, 10, "blank", "")];
        assert!(
            compute_revision_blame(&revs)
                .expect("empty source")
                .is_empty()
        );
    }

    #[tokio::test]
    async fn blame_loads_every_visible_source_with_one_query() {
        use super::{GetPageRevisionBlame, PageRevisionModel, PageRevisionService};
        use crate::hash::k12_hash;
        use crate::models::text;
        use crate::services::ServiceContext;
        use crate::services::context::test_state::state_with_database;
        use crate::types::PageRevisionType;
        use sea_orm::{DbBackend, MockDatabase, TransactionTrait};

        let revision = |number: i32, source: &str, hidden: &[&str]| PageRevisionModel {
            revision_id: 100 + i64::from(number),
            revision_type: PageRevisionType::Regular,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            revision_number: number,
            page_id: 10,
            site_id: 1,
            user_id: 1,
            anonymous_author_ip: None,
            from_wikidot: false,
            changes: Vec::new(),
            wikitext_hash: k12_hash(source.as_bytes()).to_vec(),
            compiled_body_html_hash: Vec::new(),
            compiled_body_styles_hash: None,
            compiled_top_bar_html_hash: None,
            compiled_side_bar_html_hash: None,
            compiled_at: OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            comments: format!("edit {number}"),
            hidden: hidden.iter().map(|field| (*field).to_owned()).collect(),
            title: "Sample".to_owned(),
            alt_title: None,
            secondary_title: None,
            slug: "sample".to_owned(),
            tags: Vec::new(),
            preview: None,
            override_title: None,
            override_description: None,
            override_header_main: None,
            override_header_sub: None,
            override_noindex: false,
            override_primary_image: None,
        };
        let revisions = [
            revision(0, "alpha", &["comments"]),
            revision(1, "secret", &["wikitext"]),
            revision(2, "alpha\nbeta", &[]),
            revision(3, "alpha", &[]),
            revision(4, "alpha\ngamma", &[]),
        ];
        let texts = ["alpha\ngamma", "alpha", "alpha\nbeta"].map(|source| text::Model {
            hash: k12_hash(source.as_bytes()).to_vec(),
            contents: source.to_owned(),
        });
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([revisions])
            .append_query_results([texts])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let blame = PageRevisionService::get_blame(
            &ctx,
            GetPageRevisionBlame {
                site_id: 1,
                page_id: 10,
                revision_number: None,
            },
        )
        .await
        .unwrap()
        .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();

        let lines = blame
            .lines
            .iter()
            .map(|line| (&*line.text, line.revision_number, &*line.comments))
            .collect::<Vec<_>>();
        assert_eq!(lines, [("alpha", 0, ""), ("gamma", 4, "edit 4")]);

        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.contains(r#"FROM "text""#))
            .collect::<Vec<_>>();
        assert_eq!(queries.len(), 1, "{queries:?}");
        let hidden_hash = hex::encode(k12_hash(b"secret")).to_uppercase();
        assert!(!queries[0].to_uppercase().contains(&hidden_hash));
    }
}

#[cfg(test)]
mod invalid_latex_tests {
    use super::{
        CreateFirstPageRevision, PageRevisionDraft, PageRevisionService,
        reject_invalid_latex_source,
    };
    use crate::services::ServiceContext;
    use crate::services::context::test_state::state_with_database;
    use crate::services::score::ScoreValue;
    use crate::types::{PageId, PageRevisionChange};
    use ftml::layout::Layout;
    use sea_orm::{DbBackend, MockDatabase, TransactionTrait};

    fn reject(wikitext: &str, layout: Layout) -> crate::error::prelude::Result<()> {
        reject_invalid_latex_source(wikitext, "sample", "Sample", &[], layout)
    }

    #[test]
    fn reject_invalid_latex_source_refuses_forbidden_math_block_only() {
        // MQ2-0270 exact source: live Wikidot refuses to save it.
        assert!(reject("[[math]]\\input{x}\n[[/math]]", Layout::Wikidot).is_err());
        assert!(reject("[[math]]\n\\include{x}\n[[/math]]", Layout::Wikidot).is_err());
        // Controls: inline math, ordinary math, and the Wikijump layout
        // stay allowed.
        assert!(reject("[[$ \\include{x} $]]", Layout::Wikidot).is_ok());
        assert!(reject("[[math]]\nx^2\n[[/math]]", Layout::Wikidot).is_ok());
        assert!(reject("[[math]]\n\\input{x}\n[[/math]]", Layout::Wikijump).is_ok());
        assert!(reject("plain text", Layout::Wikidot).is_ok());
        // The word alone, without the command brace, parses clean.
        assert!(reject("[[math]]\ninclude x\n[[/math]]", Layout::Wikidot).is_ok());
    }

    #[test]
    fn invalid_latex_check_evaluates_iftags_with_the_page_tags() {
        let source = "[[iftags +gated]]\n[[math]]\n\\input{x}\n[[/math]]\n[[/iftags]]";
        let check = |tags: &[String]| {
            reject_invalid_latex_source(source, "sample", "Sample", tags, Layout::Wikidot)
        };
        assert!(check(&["gated".to_owned()]).is_err());
        assert!(check(&[]).is_ok());
    }

    #[tokio::test]
    async fn draft_render_and_create_first_refuse_forbidden_math_block() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let id = PageId {
            site_id: 1,
            category_id: 1,
            page_id: 1,
        };

        let mut draft = PageRevisionDraft {
            wikitext: "[[math]]\\input{x}\n[[/math]]".to_owned(),
            wikitext_hash: Vec::new(),
            compiled_body_html_hash: Vec::new(),
            compiled_body_styles_hash: None,
            compiled_top_bar_html_hash: None,
            compiled_side_bar_html_hash: None,
            compiled_at: time::OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            preview: None,
            override_title: None,
            override_description: None,
            override_header_main: None,
            override_header_sub: None,
            override_noindex: false,
            override_primary_image: None,
            hidden: Vec::new(),
            title: "Sample".to_owned(),
            alt_title: None,
            secondary_title: None,
            slug: "sample".to_owned(),
            tags: Vec::new(),
            old_slug: None,
            changes: vec![PageRevisionChange::Wikitext],
            parser_errors: None,
        };
        assert!(
            draft
                .render(&ctx, id, Layout::Wikidot, ScoreValue::Integer(0), 1)
                .await
                .is_err()
        );

        // A title-only change skips the source check and proceeds to
        // rendering, which fails here only for lack of mock rows.
        draft.changes = vec![PageRevisionChange::Title];
        assert!(
            draft
                .render(&ctx, id, Layout::Wikidot, ScoreValue::Integer(0), 1)
                .await
                .is_err()
        );

        assert!(
            PageRevisionService::create_first(
                &ctx,
                id,
                CreateFirstPageRevision {
                    user_id: 1,
                    comments: String::new(),
                    wikitext: "[[math]]\n\\include{x}\n[[/math]]".to_owned(),
                    title: "Sample".to_owned(),
                    alt_title: None,
                    secondary_title: None,
                    tags: Vec::new(),
                    slug: "sample".to_owned(),
                    layout: Some(Layout::Wikidot),
                },
            )
            .await
            .is_err()
        );

        // Without an explicit layout, create_first resolves it from the
        // page row first and still refuses the forbidden source.
        let page = deepwell_models::models::page::Model {
            page_id: 1,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            site_id: 1,
            latest_revision_id: None,
            page_category_id: 1,
            slug: "sample".to_owned(),
            discussion_thread_id: None,
            layout: Some("wikidot".to_owned()),
            theme_kind: "default".to_owned(),
            theme_builtin_id: None,
            theme_external_url: None,
            theme_custom_css: None,
            rating_disabled: false,
            source_restricted: false,
            history_restricted: false,
            visibility_policy: deepwell_models::types::PageVisibilityPolicy::default(),
            license: None,
            license_other: None,
            bot_access: None,
            base_theme_page_id: None,
            source_revision_count: None,
            history_import_mode: "none".to_owned(),
            watchers_imported_at: None,
            max_source_length_override: None,
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        assert!(
            PageRevisionService::create_first(
                &ctx,
                id,
                CreateFirstPageRevision {
                    user_id: 1,
                    comments: String::new(),
                    wikitext: "[[math]]\n\\input{x}\n[[/math]]".to_owned(),
                    title: "Sample".to_owned(),
                    alt_title: None,
                    secondary_title: None,
                    tags: Vec::new(),
                    slug: "sample".to_owned(),
                    layout: None,
                },
            )
            .await
            .is_err()
        );
    }
}

#[cfg(test)]
mod render_freshness_tests {
    use super::PageRevisionService;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::{sample_revision, state_with_database};
    use crate::types::PageId;
    use sea_orm::{DbBackend, MockDatabase, TransactionTrait, Value};
    use std::collections::BTreeMap;

    #[tokio::test]
    async fn a_render_is_kept_only_while_its_revision_is_the_latest() {
        let latest = |id: i64| [BTreeMap::from([("revision_id", Value::from(id))])];
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([latest(20)])
            .append_query_results([latest(21)])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let id = PageId {
            site_id: 1,
            category_id: 5,
            page_id: 10,
        };
        let revision = sample_revision().into();
        let current =
            PageRevisionService::check_render_freshness(&ctx, id, &revision).await;
        assert_eq!(current.unwrap().revision_id, 20);
        let superseded =
            PageRevisionService::check_render_freshness(&ctx, id, &revision).await;
        assert!(format!("{:?}", superseded.err()).contains("superseded by revision 21"));
    }
}
