/*
 * services/import/forum.rs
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

use super::ImportService;
use super::discussion_structs::{
    ActorProfileGap, DiscussionActor, DiscussionCreator, DiscussionPostEdit,
};
use crate::constants::SYSTEM_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{
    forum_category, forum_group, forum_post, forum_post_revision, forum_thread, page,
    user, wikidot_user,
};
use crate::services::ServiceContext;
use crate::services::TextService;
use crate::services::forum_post_revision::ForumPostRevisionService;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait,
    IntoActiveModel, QueryFilter, Set, Statement, Value,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportForumGroup {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    pub sort_index: i32,
    #[serde(default)]
    pub deleted: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportForumCategory {
    pub id: i64,
    pub group_name: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub sort_index: i32,
    #[serde(default)]
    pub per_page_discussion: Option<bool>,
    #[serde(default)]
    pub max_nest_level: Option<i16>,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportForumThread {
    pub id: i64,
    pub category_id: i64,
    #[serde(default)]
    pub page_id: Option<i64>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub creator: DiscussionCreator,
    #[serde(default)]
    pub sticky: bool,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportForumPost {
    pub id: i64,
    pub thread_id: i64,
    #[serde(default)]
    pub parent_id: Option<i64>,
    pub user_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default)]
    pub edit: Option<DiscussionPostEdit>,
    #[serde(default)]
    pub title: String,
    pub wikitext: String,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportForumGraph {
    pub site_id: i64,
    pub source_site: String,
    pub reference: String,
    #[serde(with = "time::serde::rfc3339")]
    pub observed_at: OffsetDateTime,
    pub groups: Vec<ImportForumGroup>,
    pub categories: Vec<ImportForumCategory>,
    pub threads: Vec<ImportForumThread>,
    pub posts: Vec<ImportForumPost>,
    pub actors: Vec<DiscussionActor>,
    #[serde(default)]
    pub reconcile_deletions: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ImportForumGraphOutput {
    pub site_id: i64,
    pub groups_created: usize,
    pub groups_updated: usize,
    pub categories_created: usize,
    pub categories_updated: usize,
    pub threads_created: usize,
    pub threads_updated: usize,
    pub threads_deleted: usize,
    pub posts_created: usize,
    pub post_revisions_created: usize,
    pub posts_deleted: usize,
    pub page_links_updated: usize,
    pub actors_missing_profiles: Vec<ActorProfileGap>,
}

fn invalid(message: impl Into<String>) -> crate::error::ExnError {
    Error::new(message, ErrorType::DatabaseImport).into()
}

fn valid_source_id(id: i64) -> bool {
    (1..=i64::from(i32::MAX)).contains(&id)
}

pub fn validate_forum_graph(graph: &ImportForumGraph) -> Result<()> {
    if graph.source_site.trim().is_empty() || graph.reference.trim().is_empty() {
        return Err(invalid(
            "forum graph import requires a non-empty source_site and reference",
        ));
    }

    let mut group_names = BTreeSet::new();
    for group in &graph.groups {
        if group.name.trim().is_empty() || group.sort_index < 0 {
            return Err(invalid("invalid forum group name or sort index"));
        }
        if !group_names.insert(group.name.as_str()) {
            return Err(invalid(format!(
                "duplicate forum group name '{}'",
                group.name
            )));
        }
    }

    let mut category_ids = BTreeSet::new();
    for category in &graph.categories {
        if !valid_source_id(category.id)
            || category.name.trim().is_empty()
            || category.sort_index < 0
        {
            return Err(invalid("invalid forum category identity or sort index"));
        }
        if !group_names.contains(category.group_name.as_str()) {
            return Err(invalid(format!(
                "forum category {} references unknown group '{}'",
                category.id, category.group_name
            )));
        }
        if !category_ids.insert(category.id) {
            return Err(invalid(format!(
                "duplicate forum category ID {}",
                category.id
            )));
        }
    }

    let mut actor_ids = BTreeSet::new();
    for actor in &graph.actors {
        if !valid_source_id(actor.id)
            || !actor_ids.insert(actor.id)
            || actor.name.is_empty()
            || actor.slug.is_empty()
            || !actor
                .slug
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Err(invalid("invalid or duplicate source actor identity"));
        }
    }

    let mut thread_ids = BTreeSet::new();
    let mut claimed_pages = BTreeSet::new();
    for thread in &graph.threads {
        if !valid_source_id(thread.id) || thread.title.trim().is_empty() {
            return Err(invalid("invalid forum thread identity or title"));
        }
        if !category_ids.contains(&thread.category_id) {
            return Err(invalid(format!(
                "forum thread {} references unknown category {}",
                thread.id, thread.category_id
            )));
        }
        if !thread_ids.insert(thread.id) {
            return Err(invalid(format!("duplicate forum thread ID {}", thread.id)));
        }
        if let Some(page_id) = thread.page_id
            && !claimed_pages.insert(page_id)
        {
            return Err(invalid(format!(
                "multiple forum threads claim page ID {page_id}"
            )));
        }
        if let DiscussionCreator::User { user_id } = thread.creator
            && !actor_ids.contains(&user_id)
        {
            return Err(invalid(format!(
                "forum thread {} creator {} is missing from actors list",
                thread.id, user_id
            )));
        }
    }

    let mut post_map: BTreeMap<i64, &ImportForumPost> = BTreeMap::new();
    for post in &graph.posts {
        if !valid_source_id(post.id) {
            return Err(invalid("invalid forum post identity"));
        }
        if !thread_ids.contains(&post.thread_id) {
            return Err(invalid(format!(
                "forum post {} references unknown thread {}",
                post.id, post.thread_id
            )));
        }
        if !actor_ids.contains(&post.user_id) {
            return Err(invalid(format!(
                "forum post {} author {} is missing from actors list",
                post.id, post.user_id
            )));
        }
        if let Some(edit) = &post.edit {
            if edit.created_at < post.created_at {
                return Err(invalid(format!(
                    "forum post {} edit predates post creation",
                    post.id
                )));
            }
            if !actor_ids.contains(&edit.user_id) {
                return Err(invalid(format!(
                    "forum post {} editor {} is missing from actors list",
                    post.id, edit.user_id
                )));
            }
        }
        if post_map.insert(post.id, post).is_some() {
            return Err(invalid(format!("duplicate forum post ID {}", post.id)));
        }
    }

    for post in &graph.posts {
        let mut seen = BTreeSet::from([post.id]);
        let mut parent = post.parent_id;
        while let Some(parent_id) = parent {
            if !seen.insert(parent_id) {
                return Err(invalid(format!(
                    "forum post {} reply graph contains a cycle",
                    post.id
                )));
            }
            let Some(parent_post) = post_map.get(&parent_id) else {
                return Err(invalid(format!(
                    "forum post {} parent {} is missing from graph",
                    post.id, parent_id
                )));
            };
            if parent_post.thread_id != post.thread_id {
                return Err(invalid(format!(
                    "forum post {} parent {} belongs to a different thread",
                    post.id, parent_id
                )));
            }
            parent = parent_post.parent_id;
        }
    }

    Ok(())
}

async fn execute_sql(
    ctx: &ServiceContext<'_>,
    sql: &str,
    values: Vec<Value>,
) -> Result<()> {
    ctx.transaction()
        .execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            sql,
            values,
        ))
        .await
        .or_raise(|| {
            Error::new(
                "failed to execute forum graph import statement",
                ErrorType::DatabaseImport,
            )
        })?;
    Ok(())
}

impl ImportService {
    pub async fn import_forum_graph(
        ctx: &ServiceContext<'_>,
        mut graph: ImportForumGraph,
        importing_user_id: i64,
    ) -> Result<ImportForumGraphOutput> {
        validate_forum_graph(&graph)?;
        graph.actors.sort_by_key(|a| a.id);
        graph.posts.sort_by_key(|p| p.id);

        let manifest_bytes = serde_json::to_vec(&graph)
            .map_err(|_| invalid("cannot hash forum graph provenance"))?;
        let manifest_hash = Sha256::digest(&manifest_bytes).to_vec();

        execute_sql(
            ctx,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikidot-forum-graph-import:' || $1::TEXT, 0))",
            vec![graph.site_id.into()],
        )
        .await?;

        let txn = ctx.transaction();
        let mut output = ImportForumGraphOutput {
            site_id: graph.site_id,
            ..Default::default()
        };

        for actor in &graph.actors {
            let profile = wikidot_user::Entity::find_by_id(actor.id as i32)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot inspect source actor", ErrorType::DatabaseImport)
                })?;
            let local =
                user::Entity::find_by_id(actor.id)
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "cannot inspect actor ID collision",
                            ErrorType::DatabaseImport,
                        )
                    })?;
            if local.is_some() && profile.is_none() {
                return Err(invalid(format!(
                    "source actor ID {} collides with a local account",
                    actor.id
                )));
            }

            execute_sql(
                ctx,
                "INSERT INTO known_user(user_id) VALUES($1) ON CONFLICT DO NOTHING",
                vec![actor.id.into()],
            )
            .await?;
            execute_sql(
                ctx,
                "INSERT INTO wikidot_identity_observation(user_id,source_sha256,observed_at,name,slug,source_reference) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING",
                vec![
                    actor.id.into(),
                    manifest_hash.clone().into(),
                    graph.observed_at.into(),
                    actor.name.clone().into(),
                    actor.slug.clone().into(),
                    graph.reference.clone().into(),
                ],
            )
            .await?;

            if profile.as_ref().is_none_or(|p| p.is_deleted) {
                output.actors_missing_profiles.push(ActorProfileGap {
                    user_id: actor.id,
                    name: actor.name.clone(),
                    slug: actor.slug.clone(),
                });
            }
        }

        let mut group_ids_by_name: BTreeMap<String, i64> = BTreeMap::new();
        for group in &graph.groups {
            let existing = forum_group::Entity::find()
                .filter(forum_group::Column::SiteId.eq(graph.site_id))
                .filter(forum_group::Column::Name.eq(group.name.clone()))
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot load forum group", ErrorType::DatabaseImport)
                })?;

            let deleted_at = group.deleted.then_some(graph.observed_at);
            let deleted_by = group.deleted.then_some(importing_user_id);

            let group_id = if let Some(existing) = existing {
                if !existing.from_wikidot {
                    return Err(invalid(format!(
                        "forum group '{}' collides with a local forum group",
                        group.name
                    )));
                }
                let changed = existing.description != group.description
                    || existing.visible != group.visible
                    || existing.sort_index != group.sort_index
                    || existing.deleted_at.is_some() != group.deleted;
                let id = existing.forum_group_id;
                if changed {
                    let mut active = existing.into_active_model();
                    active.description = Set(group.description.clone());
                    active.visible = Set(group.visible);
                    active.sort_index = Set(group.sort_index);
                    active.deleted_at = Set(deleted_at);
                    active.deleted_by = Set(deleted_by);
                    active.updated_at = Set(Some(graph.observed_at));
                    active.updated_by = Set(Some(importing_user_id));
                    active.update(txn).await.or_raise(|| {
                        Error::new("cannot update forum group", ErrorType::DatabaseImport)
                    })?;
                    output.groups_updated += 1;
                }
                id
            } else {
                let inserted = forum_group::ActiveModel {
                    site_id: Set(graph.site_id),
                    created_by: Set(importing_user_id),
                    created_at: Set(graph.observed_at),
                    deleted_at: Set(deleted_at),
                    deleted_by: Set(deleted_by),
                    name: Set(group.name.clone()),
                    description: Set(group.description.clone()),
                    visible: Set(group.visible),
                    sort_index: Set(group.sort_index),
                    from_wikidot: Set(true),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot insert forum group", ErrorType::DatabaseImport)
                })?;
                output.groups_created += 1;
                inserted.forum_group_id
            };
            group_ids_by_name.insert(group.name.clone(), group_id);
        }

        let mut category_group_ids: BTreeMap<i64, i64> = BTreeMap::new();
        for category in &graph.categories {
            let group_id = *group_ids_by_name
                .get(&category.group_name)
                .ok_or_else(|| invalid("missing resolved forum group"))?;
            let existing = forum_category::Entity::find_by_id(category.id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot inspect forum category", ErrorType::DatabaseImport)
                })?;
            let deleted_at = category.deleted.then_some(graph.observed_at);
            let deleted_by = category.deleted.then_some(importing_user_id);

            if let Some(existing) = existing {
                if !existing.from_wikidot || existing.site_id != graph.site_id {
                    return Err(invalid(format!(
                        "forum category {} collides with another site or local category",
                        category.id
                    )));
                }
                let changed = existing.forum_group_id != group_id
                    || existing.name != category.name
                    || existing.description != category.description
                    || existing.sort_index != category.sort_index
                    || existing.per_page_discussion != category.per_page_discussion
                    || existing.max_nest_level != category.max_nest_level
                    || existing.deleted_at.is_some() != category.deleted;
                if changed {
                    let mut active = existing.into_active_model();
                    active.forum_group_id = Set(group_id);
                    active.name = Set(category.name.clone());
                    active.description = Set(category.description.clone());
                    active.sort_index = Set(category.sort_index);
                    active.per_page_discussion = Set(category.per_page_discussion);
                    active.max_nest_level = Set(category.max_nest_level);
                    active.deleted_at = Set(deleted_at);
                    active.deleted_by = Set(deleted_by);
                    active.updated_at = Set(Some(graph.observed_at));
                    active.updated_by = Set(Some(importing_user_id));
                    active.update(txn).await.or_raise(|| {
                        Error::new(
                            "cannot update forum category",
                            ErrorType::DatabaseImport,
                        )
                    })?;
                    output.categories_updated += 1;
                }
            } else {
                forum_category::ActiveModel {
                    forum_category_id: Set(category.id),
                    forum_group_id: Set(group_id),
                    site_id: Set(graph.site_id),
                    created_by: Set(importing_user_id),
                    created_at: Set(graph.observed_at),
                    deleted_at: Set(deleted_at),
                    deleted_by: Set(deleted_by),
                    name: Set(category.name.clone()),
                    description: Set(category.description.clone()),
                    sort_index: Set(category.sort_index),
                    from_wikidot: Set(true),
                    max_nest_level: Set(category.max_nest_level),
                    per_page_discussion: Set(category.per_page_discussion),
                    layout: Set(None),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot insert forum category", ErrorType::DatabaseImport)
                })?;
                output.categories_created += 1;
            }
            category_group_ids.insert(category.id, group_id);
        }

        let mut thread_coords: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
        let imported_thread_ids: BTreeSet<i64> =
            graph.threads.iter().map(|t| t.id).collect();

        for thread in &graph.threads {
            let group_id = *category_group_ids
                .get(&thread.category_id)
                .ok_or_else(|| invalid("missing resolved forum category"))?;
            let creator_id = match thread.creator {
                DiscussionCreator::System => SYSTEM_USER_ID,
                DiscussionCreator::User { user_id } => user_id,
            };
            let existing = forum_thread::Entity::find_by_id(thread.id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot inspect forum thread", ErrorType::DatabaseImport)
                })?;
            let deleted_at = thread.deleted.then_some(graph.observed_at);
            let deleted_by = thread.deleted.then_some(importing_user_id);

            if let Some(existing) = existing {
                if !existing.from_wikidot || existing.site_id != graph.site_id {
                    return Err(invalid(format!(
                        "forum thread {} collides with another site or local thread",
                        thread.id
                    )));
                }
                let changed = existing.forum_category_id != thread.category_id
                    || existing.forum_group_id != group_id
                    || existing.page_id != thread.page_id
                    || existing.title != thread.title
                    || existing.description != thread.description
                    || existing.sticky != thread.sticky
                    || existing.deleted_at.is_some() != thread.deleted;
                if changed {
                    let was_deleted = existing.deleted_at.is_some();
                    let mut active = existing.into_active_model();
                    active.forum_category_id = Set(thread.category_id);
                    active.forum_group_id = Set(group_id);
                    active.page_id = Set(thread.page_id);
                    active.title = Set(thread.title.clone());
                    active.description = Set(thread.description.clone());
                    active.sticky = Set(thread.sticky);
                    active.deleted_at = Set(deleted_at);
                    active.deleted_by = Set(deleted_by);
                    active.updated_at = Set(Some(graph.observed_at));
                    active.updated_by = Set(Some(importing_user_id));
                    active.update(txn).await.or_raise(|| {
                        Error::new(
                            "cannot update forum thread",
                            ErrorType::DatabaseImport,
                        )
                    })?;
                    if !was_deleted && thread.deleted {
                        output.threads_deleted += 1;
                    } else {
                        output.threads_updated += 1;
                    }
                }
            } else {
                forum_thread::ActiveModel {
                    forum_thread_id: Set(thread.id),
                    forum_category_id: Set(thread.category_id),
                    forum_group_id: Set(group_id),
                    site_id: Set(graph.site_id),
                    page_id: Set(thread.page_id),
                    created_by: Set(creator_id),
                    created_at: Set(thread.created_at),
                    deleted_at: Set(deleted_at),
                    deleted_by: Set(deleted_by),
                    title: Set(thread.title.clone()),
                    description: Set(thread.description.clone()),
                    from_wikidot: Set(true),
                    sticky: Set(thread.sticky),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot insert forum thread", ErrorType::DatabaseImport)
                })?;
                output.threads_created += 1;
            }

            if let Some(page_id) = thread.page_id
                && !thread.deleted
                && let Some(page_model) = page::Entity::find_by_id(page_id)
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "cannot inspect linked page for forum thread",
                            ErrorType::DatabaseImport,
                        )
                    })?
                && page_model.site_id == graph.site_id
                && page_model.from_wikidot
                && page_model.discussion_thread_id != Some(thread.id)
            {
                let mut active = page_model.into_active_model();
                active.discussion_thread_id = Set(Some(thread.id));
                active.update(txn).await.or_raise(|| {
                    Error::new(
                        "cannot link page discussion thread",
                        ErrorType::DatabaseImport,
                    )
                })?;
                output.page_links_updated += 1;
            }

            thread_coords.insert(thread.id, (thread.category_id, group_id));
        }

        if graph.reconcile_deletions {
            for category_id in category_group_ids.keys().copied() {
                let existing_threads = forum_thread::Entity::find()
                    .filter(forum_thread::Column::SiteId.eq(graph.site_id))
                    .filter(forum_thread::Column::ForumCategoryId.eq(category_id))
                    .filter(forum_thread::Column::FromWikidot.eq(true))
                    .filter(forum_thread::Column::DeletedAt.is_null())
                    .all(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "cannot inspect threads for deletion reconciliation",
                            ErrorType::DatabaseImport,
                        )
                    })?;
                for existing in existing_threads {
                    if !imported_thread_ids.contains(&existing.forum_thread_id) {
                        let mut active = existing.into_active_model();
                        active.deleted_at = Set(Some(graph.observed_at));
                        active.deleted_by = Set(Some(importing_user_id));
                        active.update(txn).await.or_raise(|| {
                            Error::new(
                                "cannot reconcile deleted forum thread",
                                ErrorType::DatabaseImport,
                            )
                        })?;
                        output.threads_deleted += 1;
                    }
                }
            }
        }

        let imported_post_ids: BTreeSet<i64> = graph.posts.iter().map(|p| p.id).collect();
        for post in &graph.posts {
            let (category_id, group_id) = *thread_coords
                .get(&post.thread_id)
                .ok_or_else(|| invalid("missing resolved forum thread"))?;
            let existing = forum_post::Entity::find_by_id(post.id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot inspect forum post", ErrorType::DatabaseImport)
                })?;
            let deleted_at = post.deleted.then_some(graph.observed_at);
            let deleted_by = post.deleted.then_some(importing_user_id);
            let revision_created_at =
                post.edit.as_ref().map_or(post.created_at, |e| e.created_at);
            let revision_user_id = post.edit.as_ref().map_or(post.user_id, |e| e.user_id);

            let wikitext_hash = TextService::create(ctx, post.wikitext.clone())
                .await
                .or_raise(|| {
                    Error::new(
                        "cannot store forum post wikitext",
                        ErrorType::DatabaseImport,
                    )
                })?;

            let insert_revision = |revision_number| async move {
                let rendered = ForumPostRevisionService::render_imported(
                    ctx,
                    graph.site_id,
                    &post.title,
                    post.wikitext.clone(),
                    &[],
                    revision_created_at,
                )
                .await?;
                TextService::flush_deferred(ctx).await?;
                forum_post_revision::ActiveModel {
                    forum_post_id: Set(post.id),
                    forum_thread_id: Set(post.thread_id),
                    forum_category_id: Set(category_id),
                    forum_group_id: Set(group_id),
                    site_id: Set(graph.site_id),
                    user_id: Set(revision_user_id),
                    created_at: Set(revision_created_at),
                    revision_number: Set(revision_number),
                    title: Set(post.title.clone()),
                    wikitext_hash: Set(wikitext_hash.to_vec()),
                    compiled_html_hash: Set(rendered.compiled_hash.to_vec()),
                    compiled_at: Set(rendered.compiled_at),
                    compiled_generator: Set(rendered.compiled_generator),
                    comments: Set("Imported Wikidot forum post".to_owned()),
                    from_wikidot: Set(true),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "cannot insert forum post revision",
                        ErrorType::DatabaseImport,
                    )
                })
            };

            if let Some(existing) = existing {
                if !existing.from_wikidot
                    || existing.site_id != graph.site_id
                    || existing.forum_thread_id != post.thread_id
                {
                    return Err(invalid(format!(
                        "forum post {} collides with another site, thread, or local post",
                        post.id
                    )));
                }
                let latest_rev = if let Some(latest_id) = existing.latest_revision_id {
                    forum_post_revision::Entity::find_by_id(latest_id)
                        .one(txn)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "cannot load latest forum post revision",
                                ErrorType::DatabaseImport,
                            )
                        })?
                } else {
                    None
                };
                let content_changed = latest_rev.as_ref().is_none_or(|rev| {
                    rev.title != post.title
                        || rev.wikitext_hash != wikitext_hash.as_slice()
                        || rev.created_at != revision_created_at
                        || rev.user_id != revision_user_id
                });
                let mut latest_revision_id = existing.latest_revision_id;
                if content_changed {
                    let next_number =
                        latest_rev.as_ref().map_or(0, |rev| rev.revision_number + 1);
                    let rev = insert_revision(next_number).await?;
                    latest_revision_id = Some(rev.forum_post_revision_id);
                    output.post_revisions_created += 1;
                }

                let was_deleted = existing.deleted_at.is_some();
                let needs_post_update = existing.latest_revision_id != latest_revision_id
                    || existing.deleted_at.is_some() != post.deleted
                    || existing.parent_post_id != post.parent_id;
                if needs_post_update {
                    let mut active = existing.into_active_model();
                    active.latest_revision_id = Set(latest_revision_id);
                    active.parent_post_id = Set(post.parent_id);
                    active.deleted_at = Set(deleted_at);
                    active.deleted_by = Set(deleted_by);
                    active.updated_at = Set(post.edit.as_ref().map(|e| e.created_at));
                    active.update(txn).await.or_raise(|| {
                        Error::new("cannot update forum post", ErrorType::DatabaseImport)
                    })?;
                    if !was_deleted && post.deleted {
                        output.posts_deleted += 1;
                    }
                }
            } else {
                forum_post::ActiveModel {
                    forum_post_id: Set(post.id),
                    parent_post_id: Set(post.parent_id),
                    forum_thread_id: Set(post.thread_id),
                    forum_category_id: Set(category_id),
                    forum_group_id: Set(group_id),
                    site_id: Set(graph.site_id),
                    user_id: Set(post.user_id),
                    created_at: Set(post.created_at),
                    updated_at: Set(post.edit.as_ref().map(|e| e.created_at)),
                    deleted_at: Set(deleted_at),
                    deleted_by: Set(deleted_by),
                    from_wikidot: Set(true),
                    latest_revision_id: Set(None),
                    guest_name: Set(None),
                    guest_email_md5: Set(None),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot insert forum post", ErrorType::DatabaseImport)
                })?;

                let rev = insert_revision(0).await?;

                forum_post::ActiveModel {
                    forum_post_id: Set(post.id),
                    latest_revision_id: Set(Some(rev.forum_post_revision_id)),
                    ..Default::default()
                }
                .update(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "cannot link initial forum post revision",
                        ErrorType::DatabaseImport,
                    )
                })?;
                output.posts_created += 1;
                output.post_revisions_created += 1;
            }
        }

        if graph.reconcile_deletions {
            for thread_id in thread_coords.keys().copied() {
                let existing_posts = forum_post::Entity::find()
                    .filter(forum_post::Column::SiteId.eq(graph.site_id))
                    .filter(forum_post::Column::ForumThreadId.eq(thread_id))
                    .filter(forum_post::Column::FromWikidot.eq(true))
                    .filter(forum_post::Column::DeletedAt.is_null())
                    .all(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "cannot inspect posts for deletion reconciliation",
                            ErrorType::DatabaseImport,
                        )
                    })?;
                for existing in existing_posts {
                    if !imported_post_ids.contains(&existing.forum_post_id) {
                        let mut active = existing.into_active_model();
                        active.deleted_at = Set(Some(graph.observed_at));
                        active.deleted_by = Set(Some(importing_user_id));
                        active.update(txn).await.or_raise(|| {
                            Error::new(
                                "cannot reconcile deleted forum post",
                                ErrorType::DatabaseImport,
                            )
                        })?;
                        output.posts_deleted += 1;
                    }
                }
            }
        }

        if output.post_revisions_created > 0 {
            TextService::flush_deferred(ctx).await.or_raise(|| {
                Error::new(
                    "cannot flush forum post wikitext after import",
                    ErrorType::DatabaseImport,
                )
            })?;
        }

        ctx.defer_public_content_cache_invalidate_site(graph.site_id)
            .or_raise(|| {
                Error::new(
                    "cannot invalidate public cache after forum import",
                    ErrorType::DatabaseImport,
                )
            })?;

        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    fn sample_graph() -> ImportForumGraph {
        let t0 = OffsetDateTime::UNIX_EPOCH + Duration::days(100);
        ImportForumGraph {
            site_id: 1,
            source_site: String::from("scp-wiki"),
            reference: String::from("https://scp-wiki.wikidot.com/forum/start"),
            observed_at: t0 + Duration::hours(2),
            groups: vec![ImportForumGroup {
                name: String::from("Per page discussions"),
                description: String::from("Article comments"),
                visible: true,
                sort_index: 0,
                deleted: false,
            }],
            categories: vec![ImportForumCategory {
                id: 50742,
                group_name: String::from("Per page discussions"),
                name: String::from("Per page discussions"),
                description: String::new(),
                sort_index: 0,
                per_page_discussion: Some(true),
                max_nest_level: Some(6),
                deleted: false,
            }],
            threads: vec![
                ImportForumThread {
                    id: 17768232,
                    category_id: 50742,
                    page_id: Some(1468540301),
                    title: String::from("SCP-9506"),
                    description: String::new(),
                    created_at: t0,
                    creator: DiscussionCreator::System,
                    sticky: false,
                    deleted: false,
                },
                ImportForumThread {
                    id: 17768233,
                    category_id: 50742,
                    page_id: None,
                    title: String::from("General announcement"),
                    description: String::from("Ordinary thread"),
                    created_at: t0 + Duration::minutes(10),
                    creator: DiscussionCreator::User { user_id: 9762095 },
                    sticky: true,
                    deleted: false,
                },
            ],
            posts: vec![
                ImportForumPost {
                    id: 8406617,
                    thread_id: 17768232,
                    parent_id: None,
                    user_id: 9762095,
                    created_at: t0 + Duration::minutes(1),
                    edit: None,
                    title: String::new(),
                    wikitext: String::from("Author post"),
                    deleted: false,
                },
                ImportForumPost {
                    id: 8406618,
                    thread_id: 17768232,
                    parent_id: Some(8406617),
                    user_id: 9762095,
                    created_at: t0 + Duration::minutes(5),
                    edit: Some(DiscussionPostEdit {
                        user_id: 9762095,
                        created_at: t0 + Duration::minutes(8),
                    }),
                    title: String::from("Re: Author post"),
                    wikitext: String::from("Edited reply"),
                    deleted: false,
                },
            ],
            actors: vec![DiscussionActor {
                id: 9762095,
                name: String::from("SeekGull"),
                slug: String::from("seekgull"),
            }],
            reconcile_deletions: true,
        }
    }

    #[test]
    fn validate_forum_graph_accepts_per_page_and_ordinary_threads() {
        assert!(validate_forum_graph(&sample_graph()).is_ok());
    }

    #[test]
    fn validate_forum_graph_rejects_cycles_and_cross_thread_parents() {
        let mut cyclic = sample_graph();
        cyclic.posts[0].parent_id = Some(8406618);
        assert!(validate_forum_graph(&cyclic).is_err());

        let mut cross_thread = sample_graph();
        cross_thread.posts[1].thread_id = 17768233;
        assert!(validate_forum_graph(&cross_thread).is_err());
    }

    #[test]
    fn validate_forum_graph_rejects_missing_actors_and_backdated_edits() {
        let mut missing_actor = sample_graph();
        missing_actor.actors.clear();
        assert!(validate_forum_graph(&missing_actor).is_err());

        let mut backdated = sample_graph();
        backdated.posts[1].edit = Some(DiscussionPostEdit {
            user_id: 9762095,
            created_at: backdated.posts[1].created_at - Duration::seconds(1),
        });
        assert!(validate_forum_graph(&backdated).is_err());
    }

    #[test]
    fn validate_forum_graph_rejects_duplicate_page_claims() {
        let mut duplicate_page = sample_graph();
        duplicate_page.threads[1].page_id = Some(1468540301);
        assert!(validate_forum_graph(&duplicate_page).is_err());
    }
}
