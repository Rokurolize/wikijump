/*
 * services/forum_post/compat_query.rs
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

use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::{
    forum_post, forum_post::Entity as ForumPost, forum_post::Model as ForumPostModel,
    forum_post_revision, forum_post_revision::Entity as ForumPostRevision,
    forum_post_revision::Model as ForumPostRevisionModel, forum_thread,
    forum_thread::Entity as ForumThread, forum_thread::Model as ForumThreadModel, page,
    page::Model as PageModel,
};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use crate::services::{
    ForumAccessService, PageService, RelationService, TextService, UserService,
};
use crate::types::{PageVisibilityPolicy, Reference};
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
};
use sea_query::Expr;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const ATTRIBUTION_CHUNK: usize = 10_000;

#[derive(Deserialize, Debug)]
pub struct ForumPostSelectInput {
    site_id: i64,
    page: Option<String>,
    reply_to: Option<String>,
    created_by: Option<String>,
}

#[derive(Deserialize, Debug)]
pub struct ForumPostGetInput {
    site_id: i64,
    posts: Vec<ForumPostIdInput>,
}

#[derive(Deserialize, Debug)]
#[serde(untagged)]
pub enum ForumPostIdInput {
    Number(i64),
    String(String),
}

#[derive(Deserialize, Debug)]
pub struct ForumPostPageSummaryInput {
    site_id: i64,
    page: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct WikidotForumPost {
    id: i64,
    fullname: String,
    reply_to: Option<i64>,
    title: String,
    content: String,
    html: String,
    created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    created_at: TimeDateTimeWithTimeZone,
    is_pinned_author_post: bool,
}

#[derive(Serialize, Debug, Clone)]
pub struct ForumPostPageSummary {
    comments: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    commented_at: Option<TimeDateTimeWithTimeZone>,
    commented_by: Option<String>,
}

enum ParentPostFilter {
    All,
    TopLevel,
    Direct(i64),
}

pub async fn forum_post_select(
    ctx: &ServiceContext<'_>,
    ForumPostSelectInput {
        site_id,
        page,
        reply_to,
        created_by,
    }: ForumPostSelectInput,
) -> Result<Vec<i64>> {
    ForumAccessService::require_enabled(ctx, site_id).await?;
    let thread = if let Some(page) = page.as_deref() {
        let Some((page, thread)) = find_page_thread(ctx, site_id, page).await? else {
            return Ok(Vec::new());
        };
        if !can_view_page(ctx, &page).await? {
            return Ok(Vec::new());
        }
        Some(thread)
    } else {
        None
    };

    let Some(created_by_user_id) =
        resolve_optional_user_filter(ctx, created_by.as_deref()).await?
    else {
        return Ok(Vec::new());
    };

    let parent_filter = parse_parent_post_filter(reply_to.as_deref())?;
    let mut condition = Condition::all()
        .add(forum_post::Column::SiteId.eq(site_id))
        .add(forum_post::Column::DeletedAt.is_null());

    if let Some(thread) = thread {
        condition =
            condition.add(forum_post::Column::ForumThreadId.eq(thread.forum_thread_id));
    }
    if let Some(user_id) = created_by_user_id {
        condition = condition.add(forum_post::Column::UserId.eq(user_id));
    }

    match parent_filter {
        ParentPostFilter::All => {}
        ParentPostFilter::TopLevel => {
            condition = condition.add(forum_post::Column::ParentPostId.is_null());
        }
        ParentPostFilter::Direct(parent_post_id) => {
            condition =
                condition.add(forum_post::Column::ParentPostId.eq(parent_post_id));
        }
    }

    let posts = ForumPost::find()
        .filter(condition)
        .order_by_asc(forum_post::Column::CreatedAt)
        .order_by_asc(forum_post::Column::ForumPostId)
        .all(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to select forum posts", ErrorType::ForumPost))?;

    let threads = viewable_page_threads(ctx, site_id, &posts).await?;
    Ok(posts
        .into_iter()
        .filter(|post| threads.contains_key(&post.forum_thread_id))
        .map(|post| post.forum_post_id)
        .collect())
}

pub async fn forum_post_get(
    ctx: &ServiceContext<'_>,
    ForumPostGetInput { site_id, posts }: ForumPostGetInput,
) -> Result<Vec<WikidotForumPost>> {
    ForumAccessService::require_enabled(ctx, site_id).await?;
    if posts.len() > 10 {
        return Err(Error::new(
            "forum_post_get posts is limited to 10 entries",
            ErrorType::BadRequest,
        )
        .into());
    }

    let post_ids = parse_post_ids(&posts)?;
    if post_ids.is_empty() {
        return Ok(Vec::new());
    }

    let models = ForumPost::find()
        .filter(
            Condition::all()
                .add(forum_post::Column::SiteId.eq(site_id))
                .add(forum_post::Column::ForumPostId.is_in(post_ids.clone()))
                .add(forum_post::Column::DeletedAt.is_null()),
        )
        .all(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to get forum posts", ErrorType::ForumPost))?;

    let threads = viewable_page_threads(ctx, site_id, &models).await?;
    let models_by_id: HashMap<i64, ForumPostModel> = models
        .into_iter()
        .map(|post| (post.forum_post_id, post))
        .collect();
    let viewable = post_ids
        .iter()
        .filter_map(|post_id| models_by_id.get(post_id))
        .filter_map(|post| Some((post, threads.get(&post.forum_thread_id)?)))
        .collect::<Vec<_>>();
    if viewable.is_empty() {
        return Ok(Vec::new());
    }

    let make_error =
        || Error::new("failed to build forum post output", ErrorType::ForumPost);
    let revisions = ForumPostRevision::find()
        .filter(
            forum_post_revision::Column::ForumPostRevisionId.is_in(
                viewable
                    .iter()
                    .filter_map(|(post, _)| post.latest_revision_id),
            ),
        )
        .all(ctx.transaction())
        .await
        .or_raise(make_error)?
        .into_iter()
        .map(|revision| (revision.forum_post_revision_id, revision))
        .collect::<HashMap<_, _>>();
    let texts = TextService::get_stored(
        ctx,
        revisions.values().flat_map(|revision| {
            [
                revision.wikitext_hash.as_slice(),
                revision.compiled_html_hash.as_slice(),
            ]
        }),
    )
    .await
    .or_raise(make_error)?;

    let mut user_slugs = HashMap::new();
    let mut output = Vec::with_capacity(viewable.len());
    for (post, thread) in viewable {
        let (title, content, html) = post_content(post, &revisions, &texts)?;
        let created_by = match user_slugs.get(&post.user_id) {
            Some(slug) => String::clone(slug),
            None => {
                let slug = user_slug(ctx, post.user_id).await?;
                user_slugs.insert(post.user_id, slug.clone());
                slug
            }
        };
        output.push(WikidotForumPost {
            id: post.forum_post_id,
            fullname: thread.page_slug.clone(),
            reply_to: post.parent_post_id,
            title,
            content,
            html,
            created_by,
            created_at: post.created_at,
            is_pinned_author_post: thread.pinned_author_post_id
                == Some(post.forum_post_id),
        });
    }

    Ok(output)
}

pub async fn forum_post_page_summary(
    ctx: &ServiceContext<'_>,
    ForumPostPageSummaryInput { site_id, page }: ForumPostPageSummaryInput,
) -> Result<ForumPostPageSummary> {
    ForumAccessService::require_enabled(ctx, site_id).await?;
    let Some((page_model, thread)) = find_page_thread(ctx, site_id, &page).await? else {
        return Ok(empty_page_summary());
    };
    if !can_view_page(ctx, &page_model).await? {
        return Ok(empty_page_summary());
    }

    let condition = Condition::all()
        .add(forum_post::Column::SiteId.eq(site_id))
        .add(forum_post::Column::ForumThreadId.eq(thread.forum_thread_id))
        .add(forum_post::Column::DeletedAt.is_null());

    let comments = ForumPost::find()
        .filter(condition.clone())
        .count(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to count forum posts", ErrorType::ForumPost))?;

    if comments == 0 {
        return Ok(empty_page_summary());
    }

    let latest = ForumPost::find()
        .filter(condition)
        .order_by_desc(forum_post::Column::CreatedAt)
        .order_by_desc(forum_post::Column::ForumPostId)
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to get latest forum post", ErrorType::ForumPost)
        })?;

    let Some(latest) = latest else {
        return Ok(empty_page_summary());
    };
    let commented_by = user_slug(ctx, latest.user_id).await?;

    Ok(ForumPostPageSummary {
        comments: i64::try_from(comments).unwrap_or(i64::MAX),
        commented_at: Some(latest.created_at),
        commented_by: Some(commented_by),
    })
}

/// The title, wikitext and compiled HTML of the post's latest revision.
fn post_content(
    post: &ForumPostModel,
    revisions: &HashMap<i64, ForumPostRevisionModel>,
    texts: &HashMap<Vec<u8>, String>,
) -> Result<(String, String, String)> {
    let Some(revision_id) = post.latest_revision_id else {
        bail!(Error::new(
            format!(
                "forum post {} is missing its latest revision",
                post.forum_post_id
            ),
            ErrorType::ForumPost,
        ));
    };
    let Some(revision) = revisions.get(&revision_id) else {
        bail!(Error::new(
            format!("forum post revision {revision_id} does not exist"),
            ErrorType::ForumPostRevisionNotFound,
        ));
    };
    let text = |hash: &[u8]| {
        texts
            .get(hash)
            .cloned()
            .ok_or_raise(|| {
                Error::new("text entry does not exist", ErrorType::TextNotFound)
            })
            .or_raise(|| {
                Error::new("failed to build forum post output", ErrorType::ForumPost)
            })
    };
    Ok((
        revision.title.clone(),
        text(&revision.wikitext_hash)?,
        text(&revision.compiled_html_hash)?,
    ))
}

async fn find_page_thread(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_reference: &str,
) -> Result<Option<(PageModel, ForumThreadModel)>> {
    let make_error = || {
        Error::new(
            format!("failed to find forum thread for page '{page_reference}'"),
            ErrorType::ForumPost,
        )
    };

    let Some(page) =
        PageService::get_optional(ctx, site_id, Reference::from(page_reference))
            .await
            .or_raise(make_error)?
    else {
        return Ok(None);
    };

    if let Some(thread_id) = page.discussion_thread_id {
        let thread = ForumThread::find_by_id(thread_id)
            .filter(
                Condition::all()
                    .add(forum_thread::Column::SiteId.eq(site_id))
                    .add(forum_thread::Column::PageId.eq(page.page_id))
                    .add(forum_thread::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        if let Some(thread) = thread {
            return Ok(Some((page, thread)));
        }
    }

    let thread = ForumThread::find()
        .filter(
            Condition::all()
                .add(forum_thread::Column::SiteId.eq(site_id))
                .add(forum_thread::Column::PageId.eq(page.page_id))
                .add(forum_thread::Column::DeletedAt.is_null()),
        )
        .one(ctx.transaction())
        .await
        .or_raise(make_error)?;

    Ok(thread.map(|thread| (page, thread)))
}

struct ViewableThread {
    page_slug: String,
    pinned_author_post_id: Option<i64>,
}

/// The threads of `posts` whose page the viewer may see, by thread ID.
async fn viewable_page_threads(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    posts: &[ForumPostModel],
) -> Result<HashMap<i64, ViewableThread>> {
    let make_error =
        || Error::new("failed to check forum post page", ErrorType::ForumPost);
    if posts.is_empty() {
        return Ok(HashMap::new());
    }

    let thread_ids = posts
        .iter()
        .map(|post| post.forum_thread_id)
        .collect::<BTreeSet<_>>();
    // DIVERGENCE (forum post #3869): compat hides posts whose thread has no page,
    // while the render path's ForumPageVisibility::page_is_viewable returns true
    // for page_id = None. Pin only: any behavior change waits on live Wikidot evidence.
    let threads = ForumThread::find()
        .filter(
            Condition::all()
                .add(any_of(r#""forum_thread"."forum_thread_id""#, thread_ids))
                .add(forum_thread::Column::SiteId.eq(site_id))
                .add(forum_thread::Column::PageId.is_not_null())
                .add(forum_thread::Column::DeletedAt.is_null()),
        )
        .all(ctx.transaction())
        .await
        .or_raise(make_error)?;
    let page_ids = threads
        .iter()
        .filter_map(|thread| thread.page_id)
        .collect::<BTreeSet<_>>();
    if page_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let pages = page::Entity::find()
        .filter(
            Condition::all()
                .add(any_of(r#""page"."page_id""#, page_ids))
                .add(page::Column::SiteId.eq(site_id))
                .add(page::Column::DeletedAt.is_null()),
        )
        .all(ctx.transaction())
        .await
        .or_raise(make_error)?;
    let slugs = retain_viewable_pages(ctx, site_id, pages)
        .await?
        .into_iter()
        .map(|page| (page.page_id, page.slug))
        .collect::<HashMap<_, _>>();

    Ok(threads
        .into_iter()
        .filter_map(|thread| {
            let viewable = ViewableThread {
                page_slug: slugs.get(&thread.page_id?)?.clone(),
                pinned_author_post_id: thread.pinned_author_post_id,
            };
            Some((thread.forum_thread_id, viewable))
        })
        .collect())
}

fn any_of(column: &str, ids: BTreeSet<i64>) -> Expr {
    Expr::cust_with_values(
        format!("{column} = ANY($1)"),
        [ids.into_iter().collect::<Vec<_>>()],
    )
}

/// Drops the pages the viewer may not see.
///
/// A page is checked alone when its answer can depend on more than its category:
/// the reserved `_admin` page, a restricted visibility policy, or a page the viewer
/// is attributed to, which may add the `PageAuthor` role.
async fn retain_viewable_pages(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    pages: Vec<PageModel>,
) -> Result<Vec<PageModel>> {
    let make_error = || {
        Error::new(
            "failed to check forum post page permissions",
            ErrorType::Permission,
        )
    };
    let viewer_user_id = ctx.request().user_id;
    let check_alone = pages.len() == 1;

    let mut attributed = BTreeSet::new();
    if let Some(user_id) = viewer_user_id
        && !check_alone
    {
        let page_ids = pages.iter().map(|page| page.page_id).collect::<Vec<_>>();
        for chunk in page_ids.chunks(ATTRIBUTION_CHUNK) {
            attributed.extend(
                RelationService::filter_attributed_page_ids(ctx, user_id, chunk)
                    .await
                    .or_raise(make_error)?,
            );
        }
    }

    let (alone, shared): (Vec<_>, Vec<_>) = pages.into_iter().partition(|page| {
        check_alone
            || attributed.contains(&page.page_id)
            || page.slug.eq_ignore_ascii_case("_admin")
            || !matches!(
                page.visibility_policy,
                PageVisibilityPolicy::Default | PageVisibilityPolicy::Unlisted
            )
    });

    let category_ids = shared
        .iter()
        .map(|page| Some(page.page_category_id))
        .collect::<Vec<_>>();
    let decisions = PermissionService::batch_check_page_view_without_page_roles(
        ctx,
        viewer_user_id,
        site_id,
        &category_ids,
        &mut BTreeMap::new(),
    )
    .await
    .or_raise(make_error)?;
    let mut viewable = shared
        .into_iter()
        .zip(decisions)
        .filter_map(|(page, can_view)| can_view.then_some(page))
        .collect::<Vec<_>>();
    for page in alone {
        if can_view_page(ctx, &page).await? {
            viewable.push(page);
        }
    }
    Ok(viewable)
}

async fn can_view_page(ctx: &ServiceContext<'_>, page: &PageModel) -> Result<bool> {
    PermissionService::check_user_can_view_page(ctx, ctx.request().user_id, page)
        .await
        .or_raise(|| {
            Error::new(
                "failed to check forum post page permissions",
                ErrorType::Permission,
            )
        })
}

async fn resolve_optional_user_filter(
    ctx: &ServiceContext<'_>,
    created_by: Option<&str>,
) -> Result<Option<Option<i64>>> {
    let Some(created_by) = created_by else {
        return Ok(Some(None));
    };

    if let Ok(user_id) = created_by.parse::<i64>() {
        return Ok(Some(Some(user_id)));
    }

    let user = UserService::get_optional(ctx, Reference::from(created_by))
        .await
        .or_raise(|| Error::new("failed to resolve forum post user", ErrorType::User))?;

    Ok(user.map(|user| Some(user.user_id())))
}

fn parse_parent_post_filter(reply_to: Option<&str>) -> Result<ParentPostFilter> {
    match reply_to {
        None => Ok(ParentPostFilter::All),
        Some("-") => Ok(ParentPostFilter::TopLevel),
        Some(reply_to) => reply_to
            .parse::<i64>()
            .map(ParentPostFilter::Direct)
            .map_err(|_| {
                Error::new(
                    format!("invalid forum post reply_to value '{reply_to}'"),
                    ErrorType::BadRequest,
                )
                .into()
            }),
    }
}

fn parse_post_ids(posts: &[ForumPostIdInput]) -> Result<Vec<i64>> {
    posts
        .iter()
        .map(|post| match post {
            ForumPostIdInput::Number(post_id) => Ok(*post_id),
            ForumPostIdInput::String(post) => post.parse::<i64>().map_err(|_| {
                Error::new(
                    format!("invalid forum post ID '{post}'"),
                    ErrorType::BadRequest,
                )
                .into()
            }),
        })
        .collect()
}

async fn user_slug(ctx: &ServiceContext<'_>, user_id: i64) -> Result<String> {
    let user = UserService::get_optional(ctx, Reference::Id(user_id))
        .await
        .or_raise(|| Error::new("failed to resolve forum post user", ErrorType::User))?;

    Ok(user
        .and_then(|user| user.slug().map(str::to_owned))
        .unwrap_or_else(|| user_id.to_string()))
}

fn empty_page_summary() -> ForumPostPageSummary {
    ForumPostPageSummary {
        comments: 0,
        commented_at: None,
        commented_by: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::k12_hash;
    use crate::models::{relation, role, role_permission, site, text};
    use crate::services::RequestContext;
    use crate::services::context::test_state::{
        sample_page, sample_user, state_with_database,
    };
    use crate::services::render::wikidot_site;
    use crate::types::{Action, RelationObjectType, RelationType, Resource};
    use sea_orm::{
        DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, TransactionTrait,
    };
    use time::OffsetDateTime;

    const VIEWER: i64 = 42;

    fn post(forum_post_id: i64, forum_thread_id: i64) -> ForumPostModel {
        ForumPostModel {
            forum_post_id,
            parent_post_id: None,
            forum_thread_id,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: 1,
            user_id: 7,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            from_wikidot: false,
            latest_revision_id: Some(1_000 + forum_post_id),
            guest_name: None,
            guest_email_md5: None,
            is_staff_post: false,
            staff_reply_status: "open".to_owned(),
        }
    }

    fn thread(forum_thread_id: i64, page_id: Option<i64>) -> ForumThreadModel {
        ForumThreadModel {
            forum_thread_id,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: 1,
            page_id,
            created_by: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            title: "Thread".to_owned(),
            description: String::new(),
            from_wikidot: false,
            sticky: false,
            pinned_author_post_id: Some(1),
        }
    }

    fn page(page_id: i64, page_category_id: i64, slug: &str) -> PageModel {
        PageModel {
            page_id,
            page_category_id,
            slug: slug.to_owned(),
            ..sample_page()
        }
    }

    fn revision(post: &ForumPostModel) -> ForumPostRevisionModel {
        let body = |kind: &str| {
            k12_hash(format!("{kind} {}", post.forum_post_id).as_bytes()).to_vec()
        };
        ForumPostRevisionModel {
            forum_post_revision_id: 1_000 + post.forum_post_id,
            forum_post_id: post.forum_post_id,
            forum_thread_id: post.forum_thread_id,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: 1,
            user_id: post.user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            revision_number: 0,
            from_wikidot: false,
            title: format!("Post {}", post.forum_post_id),
            wikitext_hash: body("wikitext"),
            compiled_html_hash: body("html"),
            compiled_at: OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            comments: String::new(),
        }
    }

    fn text_rows(post: &ForumPostModel) -> [text::Model; 2] {
        ["wikitext", "html"].map(|kind| {
            let contents = format!("{kind} {}", post.forum_post_id);
            text::Model {
                hash: k12_hash(contents.as_bytes()).to_vec(),
                contents,
            }
        })
    }

    fn rows<M: IntoMockRow>(models: impl IntoIterator<Item = M>) -> Vec<MockRow> {
        models.into_iter().map(IntoMockRow::into_mock_row).collect()
    }

    fn no_relations() -> Vec<MockRow> {
        rows(Vec::<relation::Model>::new())
    }

    fn attribution(page_id: i64) -> relation::Model {
        relation::Model {
            relation_id: 1,
            relation_type: RelationType::PageAttribution,
            dest_type: RelationObjectType::Page,
            dest_id: page_id,
            from_type: RelationObjectType::User,
            from_id: VIEWER,
            metadata: serde_json::json!({}),
            created_by: VIEWER,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    /// The five answers that give `VIEWER` one role holding `grants`.
    fn role_with(
        grants: impl IntoIterator<Item = (Resource, Action, Option<i64>)>,
    ) -> [Vec<MockRow>; 5] {
        let role = role::Model {
            role_id: 7,
            site_id: 1,
            name: "Reader".to_owned(),
            description: String::new(),
            from_wikidot: false,
            is_virtual: false,
            require_mfa: false,
            parent_role_id: None,
            revision: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        };
        [
            no_relations(),
            rows([role]),
            rows(Vec::<role::Model>::new()),
            no_relations(),
            rows(grants.into_iter().map(|(resource_type, action, category)| {
                role_permission::Model {
                    permission_id: 1,
                    role_id: 7,
                    site_id: 1,
                    resource_type,
                    resource_category_id: category,
                    action,
                }
            })),
        ]
    }

    fn view_everything() -> [Vec<MockRow>; 5] {
        role_with([(Resource::Page, Action::View, None)])
    }

    fn no_grants() -> Vec<MockRow> {
        rows(Vec::<role_permission::Model>::new())
    }

    fn site_row() -> Vec<MockRow> {
        rows::<site::Model>([wikidot_site("sample-site", None)])
    }

    async fn run<T>(
        db: MockDatabase,
        call: impl AsyncFnOnce(&ServiceContext<'_>) -> Result<T>,
    ) -> (Result<T>, usize) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(RequestContext {
                user_id: Some(VIEWER),
                ..RequestContext::default()
            });
        ctx.cache_site_by_id(1, &wikidot_site("sample-site", None));
        let result = call(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.sql.starts_with("SELECT"))
            .count();
        (result, queries)
    }

    fn answers(results: impl IntoIterator<Item = Vec<MockRow>>) -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres).append_query_results(results)
    }

    async fn select_all(db: MockDatabase) -> (Result<Vec<i64>>, usize) {
        run(db, async |ctx| {
            let input = ForumPostSelectInput {
                site_id: 1,
                page: None,
                reply_to: None,
                created_by: None,
            };
            forum_post_select(ctx, input).await
        })
        .await
    }

    async fn get(
        db: MockDatabase,
        posts: &[i64],
    ) -> (Result<Vec<WikidotForumPost>>, usize) {
        run(db, async |ctx| {
            let input = ForumPostGetInput {
                site_id: 1,
                posts: posts
                    .iter()
                    .copied()
                    .map(ForumPostIdInput::Number)
                    .collect(),
            };
            forum_post_get(ctx, input).await
        })
        .await
    }

    #[tokio::test]
    async fn selecting_many_posts_checks_their_pages_together() {
        let posts = (1..=120).map(|id| post(id, id % 40)).collect::<Vec<_>>();
        let threads = (0..39).map(|id| thread(id, Some(100 + id)));
        let pages = (0..38).map(|id| page(100 + id, id % 3, &format!("page-{id}")));
        let results = [rows(posts), rows(threads), rows(pages), no_relations()]
            .into_iter()
            .chain(view_everything())
            .chain([rows([role_permission::Model {
                permission_id: 2,
                role_id: 8,
                site_id: 1,
                resource_type: Resource::Page,
                resource_category_id: Some(2),
                action: Action::View,
            }])]);
        let (selected, queries) = select_all(answers(results)).await;

        let expected = (1..=120)
            .filter(|id| id % 40 < 38 && (id % 40) % 3 != 2)
            .collect::<Vec<i64>>();
        assert_eq!(selected.unwrap(), expected);
        assert_eq!(queries, 10);
    }

    #[tokio::test]
    async fn pages_whose_answer_is_their_own_are_checked_alone() {
        let mut staff_only = page(103, 1, "staff");
        staff_only.visibility_policy = PageVisibilityPolicy::StaffOnly;
        let results = [
            rows((1..=4).map(|id| post(id, id))),
            rows((1..=4).map(|id| thread(id, Some(100 + id)))),
            rows([
                page(101, 1, "plain"),
                page(102, 1, "_admin"),
                staff_only,
                page(104, 1, "mine"),
            ]),
            rows([attribution(104)]),
        ]
        .into_iter()
        .chain(view_everything())
        .chain([no_grants(), site_row()])
        .chain(view_everything())
        .chain([site_row()])
        .chain(view_everything())
        .chain([site_row(), no_grants(), no_relations()])
        .chain(role_with([]));
        let (selected, queries) = select_all(answers(results)).await;
        assert_eq!(selected.unwrap(), [1]);
        assert_eq!(queries, 30);
    }

    #[tokio::test]
    async fn posts_without_a_viewable_page_are_left_out() {
        let (none, queries) =
            select_all(answers([rows(Vec::<ForumPostModel>::new())])).await;
        assert!(none.unwrap().is_empty());
        assert_eq!(queries, 1);

        let no_threads =
            answers([rows([post(1, 1)]), rows(Vec::<ForumThreadModel>::new())]);
        let (none, queries) = get(no_threads, &[1]).await;
        assert!(none.unwrap().is_empty());
        assert_eq!(queries, 2);
    }

    #[tokio::test]
    async fn getting_posts_loads_revisions_and_texts_together() {
        let posts = (1..=10)
            .map(|id| ForumPostModel {
                user_id: 7 + id % 2,
                ..post(id, id)
            })
            .collect::<Vec<_>>();
        let results = [
            rows(posts.clone()),
            rows((1..=10).map(|id| thread(id, Some(100 + id)))),
            rows((1..=10).map(|id| page(100 + id, 1, &format!("page-{id}")))),
            no_relations(),
        ]
        .into_iter()
        .chain(view_everything())
        .chain([
            no_grants(),
            rows(posts.iter().map(revision)),
            rows(posts.iter().flat_map(text_rows)),
            rows([sample_user(7)]),
            rows([sample_user(8)]),
        ]);
        let requested = [10, 1, 2, 3, 4, 5, 6, 7, 8, 1];
        let (output, queries) = get(answers(results), &requested).await;

        let output = output.unwrap();
        assert_eq!(
            output.iter().map(|post| post.id).collect::<Vec<_>>(),
            requested
        );
        assert_eq!(output[1].fullname, "page-1");
        assert_eq!(output[1].title, "Post 1");
        assert_eq!(output[1].content, "wikitext 1");
        assert_eq!(output[1].html, "html 1");
        assert_eq!(output[1].created_by, "example-user");
        assert!(output[1].is_pinned_author_post);
        assert!(!output[0].is_pinned_author_post);
        assert_eq!(queries, 14);
    }

    fn one_viewable(post: &ForumPostModel) -> Vec<Vec<MockRow>> {
        [
            rows([post.clone()]),
            rows([thread(1, Some(101))]),
            rows([page(101, 1, "page-1")]),
        ]
        .into_iter()
        .chain(view_everything())
        .chain([site_row(), no_grants()])
        .collect()
    }

    #[tokio::test]
    async fn missing_revisions_and_texts_are_errors() {
        let complete = post(1, 1);
        let unrevised = ForumPostModel {
            latest_revision_id: None,
            ..complete.clone()
        };
        let no_revisions = || rows(Vec::<ForumPostRevisionModel>::new());
        let no_texts = || rows(Vec::<text::Model>::new());
        for (post, revisions, error_type) in [
            (&unrevised, no_revisions(), ErrorType::ForumPost),
            (
                &complete,
                no_revisions(),
                ErrorType::ForumPostRevisionNotFound,
            ),
            (&complete, rows([revision(&complete)]), ErrorType::ForumPost),
        ] {
            let results = one_viewable(post)
                .into_iter()
                .chain([revisions, no_texts()]);
            let (failed, _) = get(answers(results), &[1]).await;
            assert_eq!(failed.unwrap_err().error_type, error_type);
        }
    }

    #[tokio::test]
    async fn query_failures_keep_their_error_types() {
        let offline = || [DbErr::Custom("offline".to_owned())];
        let two_pages = || {
            vec![
                rows([post(1, 1), post(2, 2)]),
                rows([thread(1, Some(101)), thread(2, Some(102))]),
                rows([page(101, 1, "one"), page(102, 1, "two")]),
                no_relations(),
            ]
        };
        for (answered, error_type) in [
            (1, ErrorType::ForumPost),
            (2, ErrorType::ForumPost),
            (3, ErrorType::Permission),
            (4, ErrorType::Permission),
        ] {
            let results = two_pages().into_iter().take(answered);
            let db = answers(results).append_query_errors(offline());
            let (failed, _) = get(db, &[1, 2]).await;
            assert_eq!(failed.unwrap_err().error_type, error_type, "{answered}");
        }

        let post = post(1, 1);
        for loaded in [vec![], vec![rows([revision(&post)])]] {
            let results = one_viewable(&post).into_iter().chain(loaded);
            let db = answers(results).append_query_errors(offline());
            let (failed, _) = get(db, &[1]).await;
            assert_eq!(failed.unwrap_err().error_type, ErrorType::ForumPost);
        }
    }
}
