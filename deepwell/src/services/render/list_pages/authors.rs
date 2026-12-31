/*
 * services/render/list_pages/authors.rs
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

use super::super::ftml_user_info::load_stored_avatar;
use super::super::service::RenderService;
use super::batch_cache::{
    ListPagesCacheKey, ListPagesCacheValue, batch_cache, get_cached, insert_cached,
};
use super::{
    Cow, CurrentPageAuthorSource, ListPagesAuthorCacheKey, ListPagesRuntimeDisplay,
    ListPagesSnapshotDisplay, PageRevisionService, ResolvedListPagesAuthors,
    WikidotUserDisplay, list_pages_author_cache_key,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user::{self, Entity as UserTable};
use crate::models::wikidot_user::{self, Entity as WikidotUser};
use crate::services::ServiceContext;
use crate::services::page_query::{
    FoundPageRow, normalize_wikidot_author_name, wikidot_author_name_sql,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, QueryFilter, Statement,
    Value,
};
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

async fn resolve_authors_cached<F, Fut>(
    key: ListPagesAuthorCacheKey,
    cache: &mut BTreeMap<ListPagesAuthorCacheKey, ResolvedListPagesAuthors>,
    resolve: F,
) -> Result<ResolvedListPagesAuthors>
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = Result<ResolvedListPagesAuthors>>,
{
    if let Some(resolved) = cache.get(&key) {
        return Ok(resolved.clone());
    }
    let resolved = resolve().await?;
    cache.insert(key, resolved.clone());
    Ok(resolved)
}

impl RenderService {
    pub(in crate::services::render) async fn load_wikidot_user_displays(
        ctx: &ServiceContext<'_>,
        pages: &[FoundPageRow],
    ) -> Result<BTreeMap<i64, WikidotUserDisplay>> {
        let make_error = || {
            Error::new(
                "failed to load Wikidot user names for ListPages render",
                ErrorType::Render,
            )
        };

        let user_ids = pages
            .iter()
            .flat_map(|page| [page.created_by, page.updated_by])
            .flatten()
            .collect::<BTreeSet<_>>();

        if user_ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let cache = batch_cache(ctx);
        let mut displays = BTreeMap::new();
        let mut missing = Vec::new();
        for &user_id in &user_ids {
            match get_cached(&cache, &ListPagesCacheKey::UserDisplay(user_id)) {
                Some(ListPagesCacheValue::UserDisplay(display)) => {
                    if let Some(display) = display {
                        displays.insert(user_id, display);
                    }
                }
                _ => missing.push(user_id),
            }
        }
        if missing.is_empty() {
            return Ok(displays);
        }

        let mut found = BTreeMap::new();
        let wikidot_user_ids = missing
            .iter()
            .copied()
            .filter_map(|user_id| match i32::try_from(user_id) {
                Ok(user_id) => Some(user_id),
                Err(error) => {
                    warn!("Skipping Wikidot user ID {user_id} while rendering ListPages: {error}");
                    None
                }
            })
            .collect::<BTreeSet<_>>();

        if !wikidot_user_ids.is_empty() {
            let users = WikidotUser::find()
                .filter(wikidot_user::Column::UserId.is_in(wikidot_user_ids))
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?;

            found.extend(users.into_iter().filter_map(|user| {
                let name = user.name.or_else(|| user.slug.clone())?;
                Some((
                    i64::from(user.user_id),
                    WikidotUserDisplay {
                        user_id: i64::from(user.user_id),
                        name,
                        slug: user.slug,
                        wikidot_profile: true,
                        avatar_data: None,
                    },
                ))
            }));
        }

        let missing_local_user_ids = missing
            .iter()
            .copied()
            .filter(|user_id| !found.contains_key(user_id))
            .collect::<Vec<_>>();
        if !missing_local_user_ids.is_empty() {
            let users = UserTable::find()
                .filter(user::Column::UserId.is_in(missing_local_user_ids))
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?;

            let mut avatars = HashMap::<Vec<u8>, Option<Arc<str>>>::new();
            for mut user in users {
                let avatar_data = match user
                    .tinyavatar_s3_hash
                    .take()
                    .or(user.avatar_s3_hash.take())
                {
                    Some(hash) => match avatars.entry(hash) {
                        Entry::Occupied(avatar) => avatar.get().clone(),
                        Entry::Vacant(slot) => {
                            let avatar =
                                load_stored_avatar(ctx, slot.key()).await.map(Arc::from);
                            slot.insert(avatar).clone()
                        }
                    },
                    None => None,
                };
                found.insert(
                    user.user_id,
                    WikidotUserDisplay {
                        user_id: user.user_id,
                        name: user.name,
                        slug: Some(user.slug),
                        wikidot_profile: false,
                        avatar_data,
                    },
                );
            }
        }

        for user_id in missing {
            let display = found.remove(&user_id);
            insert_cached(
                &cache,
                ListPagesCacheKey::UserDisplay(user_id),
                ListPagesCacheValue::UserDisplay(display.clone()),
            );
            if let Some(display) = display {
                displays.insert(user_id, display);
            }
        }

        Ok(displays)
    }

    pub(in crate::services::render) async fn load_list_pages_snapshot_displays(
        ctx: &ServiceContext<'_>,
        pages: &[FoundPageRow],
    ) -> Result<BTreeMap<i64, ListPagesSnapshotDisplay>> {
        #[derive(FromQueryResult, Debug)]
        struct SnapshotDisplayRow {
            page_id: i64,
            title_shown: Option<String>,
            source_created_at: time::OffsetDateTime,
            source_updated_at: time::OffsetDateTime,
            created_by_user_id: Option<i64>,
            created_by_name: Option<String>,
            created_by_slug: Option<String>,
            updated_by_user_id: Option<i64>,
            updated_by_name: Option<String>,
            updated_by_slug: Option<String>,
            comments: i32,
            commented_at: Option<time::OffsetDateTime>,
            commented_by_name: Option<String>,
            rating_votes: Option<i64>,
            parent_fullname: Option<String>,
        }

        let page_ids = pages
            .iter()
            .map(|page| page.page_id)
            .collect::<BTreeSet<_>>();
        if page_ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let cache = batch_cache(ctx);
        let mut displays = BTreeMap::new();
        let mut missing = Vec::new();
        for &page_id in &page_ids {
            match get_cached(&cache, &ListPagesCacheKey::SnapshotDisplay(page_id)) {
                Some(ListPagesCacheValue::SnapshotDisplay(display)) => {
                    if let Some(display) = display {
                        displays.insert(page_id, display);
                    }
                }
                _ => missing.push(page_id),
            }
        }
        if missing.is_empty() {
            return Ok(displays);
        }

        let make_error = || {
            Error::new(
                "failed to load imported Wikidot snapshot metadata for ListPages render",
                ErrorType::Render,
            )
        };
        let values = missing
            .iter()
            .map(|page_id| format!("({page_id})"))
            .collect::<Vec<_>>()
            .join(", ");
        let txn = ctx.transaction();
        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "WITH input(page_id) AS (VALUES {values}) \
                 SELECT snapshot.page_id, snapshot.title_shown, \
                        snapshot.source_created_at, snapshot.source_updated_at, \
                        CASE \
                            WHEN snapshot.meta_json ->> 'created_by_id' ~ '^[1-9][0-9]{{0,18}}$' \
                                 AND (length(snapshot.meta_json ->> 'created_by_id') < 19 \
                                      OR snapshot.meta_json ->> 'created_by_id' <= '9223372036854775807') \
                            THEN (snapshot.meta_json ->> 'created_by_id')::bigint \
                            ELSE NULL \
                        END AS created_by_user_id, \
                        snapshot.created_by_name, \
                        NULLIF(snapshot.meta_json ->> 'created_by_unix', '') \
                            AS created_by_slug, \
                        CASE \
                            WHEN snapshot.meta_json ->> 'updated_by_id' ~ '^[1-9][0-9]{{0,18}}$' \
                                 AND (length(snapshot.meta_json ->> 'updated_by_id') < 19 \
                                      OR snapshot.meta_json ->> 'updated_by_id' <= '9223372036854775807') \
                            THEN (snapshot.meta_json ->> 'updated_by_id')::bigint \
                            ELSE NULL \
                        END AS updated_by_user_id, \
                        snapshot.updated_by_name, \
                        NULLIF(snapshot.meta_json ->> 'updated_by_unix', '') \
                            AS updated_by_slug, \
                        snapshot.comments, \
                        snapshot.commented_at, snapshot.commented_by_name, \
                        snapshot.parent_fullname, \
                        CASE \
                            WHEN snapshot.meta_json ->> 'votes_count' ~ '^[0-9]{{1,19}}$' \
                                 AND (length(snapshot.meta_json ->> 'votes_count') < 19 \
                                      OR snapshot.meta_json ->> 'votes_count' <= '9223372036854775807') \
                            THEN (snapshot.meta_json ->> 'votes_count')::bigint \
                            ELSE NULL \
                        END AS rating_votes \
                 FROM input \
                 JOIN wikidot_page_snapshot snapshot ON snapshot.page_id = input.page_id",
            ),
        );

        let rows = SnapshotDisplayRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(make_error)?;
        let mut loaded = rows
            .into_iter()
            .map(
                |SnapshotDisplayRow {
                     page_id,
                     title_shown,
                     source_created_at,
                     source_updated_at,
                     created_by_user_id,
                     created_by_name,
                     created_by_slug,
                     updated_by_user_id,
                     updated_by_name,
                     updated_by_slug,
                     comments,
                     commented_at,
                     commented_by_name,
                     rating_votes,
                     parent_fullname,
                 }| {
                    (
                        page_id,
                        ListPagesSnapshotDisplay {
                            title_shown,
                            created_at: source_created_at,
                            updated_at: source_updated_at,
                            created_by_user_id,
                            created_by_name,
                            created_by_slug,
                            updated_by_user_id,
                            updated_by_name,
                            updated_by_slug,
                            comments,
                            commented_at,
                            commented_by_name,
                            rating_votes,
                            parent_fullname,
                        },
                    )
                },
            )
            .collect::<BTreeMap<_, _>>();
        for page_id in missing {
            let display = loaded.remove(&page_id);
            insert_cached(
                &cache,
                ListPagesCacheKey::SnapshotDisplay(page_id),
                ListPagesCacheValue::SnapshotDisplay(display.clone()),
            );
            if let Some(display) = display {
                displays.insert(page_id, display);
            }
        }

        Ok(displays)
    }

    pub(in crate::services::render) async fn load_list_pages_runtime_displays(
        ctx: &ServiceContext<'_>,
        pages: &[FoundPageRow],
    ) -> Result<BTreeMap<i64, ListPagesRuntimeDisplay>> {
        #[derive(FromQueryResult, Debug)]
        struct RuntimeDisplayRow {
            page_id: i64,
            comments: i64,
            commented_at: Option<time::OffsetDateTime>,
            commented_by_user_id: Option<i64>,
            commented_by_name: Option<String>,
            commented_by_slug: Option<String>,
            commented_by_wikidot_profile: bool,
            rating_votes: i64,
            rating_type: String,
        }

        let page_ids = pages
            .iter()
            .map(|page| page.page_id)
            .collect::<BTreeSet<_>>();
        if page_ids.is_empty() {
            return Ok(BTreeMap::new());
        }

        let cache = batch_cache(ctx);
        let mut displays = BTreeMap::new();
        let mut missing = Vec::new();
        for &page_id in &page_ids {
            match get_cached(&cache, &ListPagesCacheKey::RuntimeDisplay(page_id)) {
                Some(ListPagesCacheValue::RuntimeDisplay(display)) => {
                    if let Some(display) = display {
                        displays.insert(page_id, display);
                    }
                }
                _ => missing.push(page_id),
            }
        }
        if missing.is_empty() {
            return Ok(displays);
        }

        let make_error = || {
            Error::new(
                "failed to load ListPages comment and rating metadata",
                ErrorType::Render,
            )
        };
        let values = missing
            .iter()
            .map(|page_id| format!("({page_id})"))
            .collect::<Vec<_>>()
            .join(", ");
        let statement = Statement::from_string(
            ctx.transaction().get_database_backend(),
            format!(
                "WITH input(page_id) AS (VALUES {values}) \
                 SELECT input.page_id, \
                        COALESCE(snapshot.comments, 0)::bigint + \
                            COALESCE(local_comment.comments, 0)::bigint AS comments, \
                        CASE \
                            WHEN local_comment.commented_at IS NOT NULL \
                                 AND (snapshot.commented_at IS NULL \
                                      OR local_comment.commented_at >= snapshot.commented_at) \
                            THEN local_comment.commented_at \
                            ELSE snapshot.commented_at \
                        END AS commented_at, \
                        CASE \
                            WHEN local_comment.commented_at IS NOT NULL \
                                 AND (snapshot.commented_at IS NULL \
                                      OR local_comment.commented_at >= snapshot.commented_at) \
                            THEN local_comment.commented_by_user_id \
                            ELSE CASE \
                                WHEN snapshot.meta_json ->> 'commented_by_id' \
                                         ~ '^[1-9][0-9]{{0,18}}$' \
                                     AND (length(snapshot.meta_json ->> 'commented_by_id') < 19 \
                                          OR snapshot.meta_json ->> 'commented_by_id' \
                                             <= '9223372036854775807') \
                                THEN (snapshot.meta_json ->> 'commented_by_id')::bigint \
                                ELSE NULL \
                            END \
                        END AS commented_by_user_id, \
                        CASE \
                            WHEN local_comment.commented_at IS NOT NULL \
                                 AND (snapshot.commented_at IS NULL \
                                      OR local_comment.commented_at >= snapshot.commented_at) \
                            THEN COALESCE(wikidot_commenter.name, local_commenter.name, \
                                          local_comment.commented_by_user_id::text) \
                            ELSE snapshot.commented_by_name \
                        END AS commented_by_name, \
                        CASE \
                            WHEN local_comment.commented_at IS NOT NULL \
                                 AND (snapshot.commented_at IS NULL \
                                      OR local_comment.commented_at >= snapshot.commented_at) \
                            THEN COALESCE(wikidot_commenter.slug, local_commenter.slug) \
                            ELSE NULLIF(snapshot.meta_json ->> 'commented_by_unix', '') \
                        END AS commented_by_slug, \
                        CASE \
                            WHEN local_comment.commented_at IS NOT NULL \
                                 AND (snapshot.commented_at IS NULL \
                                      OR local_comment.commented_at >= snapshot.commented_at) \
                            THEN wikidot_commenter.user_id IS NOT NULL \
                            ELSE COALESCE( \
                                snapshot.meta_json ->> 'commented_by_id' \
                                    ~ '^[1-9][0-9]{{0,18}}$' \
                                AND (length(snapshot.meta_json ->> 'commented_by_id') < 19 \
                                     OR snapshot.meta_json ->> 'commented_by_id' \
                                        <= '9223372036854775807'), \
                                FALSE) \
                        END AS commented_by_wikidot_profile, \
                        COALESCE( \
                            CASE \
                                WHEN snapshot.meta_json ->> 'votes_count' ~ '^[0-9]{{1,19}}$' \
                                     AND (length(snapshot.meta_json ->> 'votes_count') < 19 \
                                          OR snapshot.meta_json ->> 'votes_count' <= '9223372036854775807') \
                                THEN (snapshot.meta_json ->> 'votes_count')::bigint \
                                ELSE 0 \
                            END, \
                            0 \
                        ) + COALESCE(local_vote.rating_votes, 0)::bigint AS rating_votes, \
                        COALESCE(category.rating_type, default_category.rating_type, \
                                 'plus_minus') AS rating_type \
                 FROM input \
                 JOIN page ON page.page_id = input.page_id \
                 JOIN page_category category \
                   ON category.category_id = page.page_category_id \
                 LEFT JOIN page_category default_category \
                   ON default_category.site_id = page.site_id \
                  AND default_category.slug = '_default' \
                 LEFT JOIN wikidot_page_snapshot snapshot \
                   ON snapshot.page_id = input.page_id \
                 LEFT JOIN LATERAL ( \
                     SELECT ( \
                                SELECT COUNT(*)::bigint \
                                FROM forum_thread thread \
                                JOIN forum_post post \
                                  ON post.forum_thread_id = thread.forum_thread_id \
                                 AND post.site_id = thread.site_id \
                                 AND post.deleted_at IS NULL \
                                WHERE thread.page_id = input.page_id \
                                  AND thread.site_id = page.site_id \
                                  AND thread.deleted_at IS NULL \
                            ) AS comments, \
                            latest.created_at AS commented_at, \
                            latest.user_id AS commented_by_user_id \
                     FROM (SELECT 1) seed \
                     LEFT JOIN LATERAL ( \
                         SELECT latest_post.created_at, latest_post.user_id \
                         FROM forum_thread thread \
                         JOIN forum_post latest_post \
                           ON latest_post.forum_thread_id = thread.forum_thread_id \
                          AND latest_post.site_id = thread.site_id \
                          AND latest_post.deleted_at IS NULL \
                         WHERE thread.page_id = input.page_id \
                           AND thread.site_id = page.site_id \
                           AND thread.deleted_at IS NULL \
                         ORDER BY latest_post.created_at DESC, \
                                  latest_post.forum_post_id DESC \
                         LIMIT 1 \
                     ) latest ON TRUE \
                 ) local_comment ON TRUE \
                 LEFT JOIN wikidot_user wikidot_commenter \
                   ON wikidot_commenter.user_id = local_comment.commented_by_user_id \
                 LEFT JOIN \"user\" local_commenter \
                   ON local_commenter.user_id = local_comment.commented_by_user_id \
                 LEFT JOIN LATERAL ( \
                     SELECT COUNT(*)::bigint AS rating_votes \
                     FROM page_vote vote \
                     WHERE vote.page_id = input.page_id \
                       AND vote.deleted_at IS NULL \
                       AND vote.disabled_at IS NULL \
                       AND (snapshot.page_id IS NULL \
                            OR vote.from_wikidot = FALSE \
                            OR NOT COALESCE( \
                                snapshot.meta_json ->> 'votes_count' ~ '^[0-9]{{1,19}}$' \
                                AND (length(snapshot.meta_json ->> 'votes_count') < 19 \
                                     OR snapshot.meta_json ->> 'votes_count' <= '9223372036854775807'), \
                                FALSE)) \
                       AND vote.rating_system = CASE \
                           WHEN COALESCE(category.rating_type, \
                                         default_category.rating_type, \
                                         'plus_minus') = 'stars' \
                           THEN 'stars' \
                           ELSE 'points' \
                       END \
                 ) local_vote ON TRUE",
            ),
        );

        let rows = RuntimeDisplayRow::find_by_statement(statement)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let mut loaded = rows
            .into_iter()
            .map(|row| {
                (
                    row.page_id,
                    ListPagesRuntimeDisplay {
                        comments: row.comments,
                        commented_at: row.commented_at,
                        commented_by_user_id: row.commented_by_user_id,
                        commented_by_name: row.commented_by_name,
                        commented_by_slug: row.commented_by_slug,
                        commented_by_wikidot_profile: row.commented_by_wikidot_profile,
                        rating_votes: row.rating_votes,
                        rating_type: row.rating_type,
                    },
                )
            })
            .collect::<BTreeMap<_, _>>();
        for page_id in missing {
            let display = loaded.remove(&page_id);
            insert_cached(
                &cache,
                ListPagesCacheKey::RuntimeDisplay(page_id),
                ListPagesCacheValue::RuntimeDisplay(display.clone()),
            );
            if let Some(display) = display {
                displays.insert(page_id, display);
            }
        }

        Ok(displays)
    }

    pub(in crate::services::render) async fn resolve_list_pages_authors_cached(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
        current_page_id: i64,
        author_names: &[Cow<'static, str>],
        author_filter_present: bool,
        exclude_current_page_author: bool,
        cache: &mut BTreeMap<ListPagesAuthorCacheKey, ResolvedListPagesAuthors>,
    ) -> Result<ResolvedListPagesAuthors> {
        let mut key = list_pages_author_cache_key(author_names, author_filter_present);
        key.negated = exclude_current_page_author;
        let batch = batch_cache(ctx);
        let batch_key = ListPagesCacheKey::ResolvedAuthors {
            site_id: current_site_id,
            current_page_id,
            author_key: key.clone(),
        };
        if let Some(ListPagesCacheValue::ResolvedAuthors(resolved)) =
            get_cached(&batch, &batch_key)
        {
            return Ok(resolved);
        }
        let resolved = resolve_authors_cached(key, cache, || {
            Self::resolve_list_pages_authors(
                ctx,
                current_site_id,
                current_page_id,
                author_names,
                author_filter_present,
                exclude_current_page_author,
            )
        })
        .await?;
        insert_cached(
            &batch,
            batch_key,
            ListPagesCacheValue::ResolvedAuthors(resolved.clone()),
        );
        Ok(resolved)
    }

    pub(in crate::services::render) async fn resolve_list_pages_authors(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
        current_page_id: i64,
        author_names: &[Cow<'static, str>],
        author_filter_present: bool,
        exclude_current_page_author: bool,
    ) -> Result<ResolvedListPagesAuthors> {
        if !author_filter_present {
            return Ok(ResolvedListPagesAuthors::All);
        }

        let mut snapshot_names = BTreeSet::new();
        let mut user_ids = BTreeSet::new();
        let mut include_current_page_author = exclude_current_page_author;
        for author in author_names {
            if author.as_ref() == "=" {
                include_current_page_author = true;
            } else {
                let author = normalize_wikidot_author_name(author);
                if !author.is_empty() {
                    snapshot_names.insert(author);
                }
            }
        }

        if include_current_page_author {
            let current_page_author = Self::load_current_page_author_source(
                ctx,
                current_site_id,
                current_page_id,
            )
            .await?;
            match current_page_author {
                Some(CurrentPageAuthorSource {
                    snapshot_present: true,
                    created_by_name: Some(created_by_name),
                    ..
                }) => {
                    let created_by_name = normalize_wikidot_author_name(&created_by_name);
                    if !created_by_name.is_empty() {
                        snapshot_names.insert(created_by_name);
                    }
                }
                Some(CurrentPageAuthorSource {
                    snapshot_present: true,
                    created_by_name: None,
                    ..
                })
                | Some(CurrentPageAuthorSource {
                    from_wikidot: true,
                    snapshot_present: false,
                    ..
                })
                | None => {}
                Some(CurrentPageAuthorSource {
                    from_wikidot: false,
                    snapshot_present: false,
                    ..
                }) => {
                    if let Some(revision) = PageRevisionService::get_earliest_optional(
                        ctx,
                        current_site_id,
                        current_page_id,
                    )
                    .await?
                    {
                        user_ids.insert(revision.user_id);
                    }
                }
            }
        }

        user_ids.extend(Self::load_wikidot_author_ids(ctx, &snapshot_names).await?);
        user_ids.extend(Self::load_local_author_ids(ctx, &snapshot_names).await?);
        if exclude_current_page_author {
            return Ok(ResolvedListPagesAuthors::NotAny {
                user_ids: user_ids.into_iter().collect(),
                wikidot_snapshot_names: snapshot_names
                    .into_iter()
                    .map(Cow::Owned)
                    .collect(),
            });
        }
        if user_ids.is_empty() && snapshot_names.is_empty() {
            Ok(ResolvedListPagesAuthors::None)
        } else {
            Ok(ResolvedListPagesAuthors::Any {
                user_ids: user_ids.into_iter().collect(),
                wikidot_snapshot_names: snapshot_names
                    .into_iter()
                    .map(Cow::Owned)
                    .collect(),
            })
        }
    }

    pub(in crate::services::render) async fn load_wikidot_author_ids(
        ctx: &ServiceContext<'_>,
        wanted: &BTreeSet<String>,
    ) -> Result<Vec<i64>> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let cache = batch_cache(ctx);
        let cache_key =
            ListPagesCacheKey::WikidotAuthorIds(wanted.iter().cloned().collect());
        if let Some(ListPagesCacheValue::WikidotAuthorIds(user_ids)) =
            get_cached(&cache, &cache_key)
        {
            return Ok(user_ids);
        }

        #[derive(FromQueryResult)]
        struct AuthorIdRow {
            user_id: i64,
        }

        let make_error = || {
            Error::new(
                "failed to load Wikidot author IDs for ListPages render",
                ErrorType::Render,
            )
        };
        let txn = ctx.transaction();
        let placeholders = (1..=wanted.len())
            .map(|index| format!("${index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let normalized_name = wikidot_author_name_sql("name");
        let normalized_slug = wikidot_author_name_sql("slug");
        let sql = format!(
            "SELECT user_id::bigint AS user_id \
             FROM wikidot_user \
             WHERE (name IS NOT NULL AND {normalized_name} IN ({placeholders})) \
                OR (slug IS NOT NULL AND {normalized_slug} IN ({placeholders}))"
        );
        let values = wanted.iter().cloned().map(Value::from).collect::<Vec<_>>();
        let rows = AuthorIdRow::find_by_statement(Statement::from_sql_and_values(
            txn.get_database_backend(),
            sql,
            values,
        ))
        .all(txn)
        .await
        .or_raise(make_error)?;

        let user_ids = rows.into_iter().map(|row| row.user_id).collect::<Vec<_>>();
        insert_cached(
            &cache,
            cache_key,
            ListPagesCacheValue::WikidotAuthorIds(user_ids.clone()),
        );
        Ok(user_ids)
    }

    pub(in crate::services::render) async fn load_local_author_ids(
        ctx: &ServiceContext<'_>,
        wanted: &BTreeSet<String>,
    ) -> Result<Vec<i64>> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let cache = batch_cache(ctx);
        let cache_key =
            ListPagesCacheKey::LocalAuthorIds(wanted.iter().cloned().collect());
        if let Some(ListPagesCacheValue::LocalAuthorIds(user_ids)) =
            get_cached(&cache, &cache_key)
        {
            return Ok(user_ids);
        }

        #[derive(FromQueryResult)]
        struct AuthorIdRow {
            user_id: i64,
        }

        let make_error = || {
            Error::new(
                "failed to load local author IDs for ListPages render",
                ErrorType::Render,
            )
        };
        let txn = ctx.transaction();
        let placeholders = (1..=wanted.len())
            .map(|index| format!("${index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let normalized_name = wikidot_author_name_sql("name");
        let normalized_slug = wikidot_author_name_sql("slug");
        let sql = format!(
            "SELECT user_id \
             FROM \"user\" \
             WHERE {normalized_name} IN ({placeholders}) \
                OR {normalized_slug} IN ({placeholders})"
        );
        let values = wanted.iter().cloned().map(Value::from).collect::<Vec<_>>();
        let rows = AuthorIdRow::find_by_statement(Statement::from_sql_and_values(
            txn.get_database_backend(),
            sql,
            values,
        ))
        .all(txn)
        .await
        .or_raise(make_error)?;

        let user_ids = rows.into_iter().map(|row| row.user_id).collect::<Vec<_>>();
        insert_cached(
            &cache,
            cache_key,
            ListPagesCacheValue::LocalAuthorIds(user_ids.clone()),
        );
        Ok(user_ids)
    }

    pub(in crate::services::render) async fn load_current_page_author_source(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
        current_page_id: i64,
    ) -> Result<Option<CurrentPageAuthorSource>> {
        let cache = batch_cache(ctx);
        let cache_key =
            ListPagesCacheKey::CurrentPageAuthorSource(current_site_id, current_page_id);
        if let Some(ListPagesCacheValue::CurrentPageAuthorSource(source)) =
            get_cached(&cache, &cache_key)
        {
            return Ok(source);
        }
        let make_error = || {
            Error::new(
                "failed to load current page author provenance for ListPages render",
                ErrorType::Render,
            )
        };
        let txn = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            txn.get_database_backend(),
            "SELECT page.from_wikidot, snapshot.page_id IS NOT NULL AS snapshot_present, snapshot.created_by_name \
             FROM page \
             LEFT JOIN wikidot_page_snapshot snapshot ON snapshot.page_id = page.page_id \
             WHERE page.site_id = $1 AND page.page_id = $2 AND page.deleted_at IS NULL",
            [Value::from(current_site_id), Value::from(current_page_id)],
        );

        let source = CurrentPageAuthorSource::find_by_statement(statement)
            .one(txn)
            .await
            .or_raise(make_error)?;
        insert_cached(
            &cache,
            cache_key,
            ListPagesCacheValue::CurrentPageAuthorSource(source.clone()),
        );
        Ok(source)
    }
}

/// Whether a stored author name or slug matches one of the wanted
/// (already normalized) `created_by` names, under Wikidot's author-name
/// normalization: case-insensitive, with spaces and underscores folded
/// to dashes. A dot is not a separator, so the username form matches the
/// stored name while the slug form matches the stored slug.
#[cfg(test)]
fn wikidot_author_matches(
    wanted: &BTreeSet<String>,
    name: Option<&str>,
    slug: Option<&str>,
) -> bool {
    name.is_some_and(|name| wanted.contains(&normalize_wikidot_author_name(name)))
        || slug.is_some_and(|slug| wanted.contains(&normalize_wikidot_author_name(slug)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::BLOB_HASH_LENGTH;
    use crate::services::context::test_state::{
        sample_user, state_with_redis_reply_and_s3_endpoint,
    };
    use sea_orm::{DbBackend, MockDatabase, TransactionTrait};
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Serves every object as a PNG and records each request line.
    async fn serve_avatars(
        listener: tokio::net::TcpListener,
        requests: Arc<Mutex<Vec<String>>>,
    ) {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.unwrap());
            }
            let line = String::from_utf8_lossy(&request)
                .lines()
                .next()
                .unwrap()
                .to_owned();
            let body = if line.starts_with("HEAD") { "" } else { "png" };
            requests.lock().unwrap().push(line);
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: 3\r\nlast-modified: Thu, 01 Jan 2026 00:00:00 GMT\r\nconnection: close\r\n\r\n{body}",
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    }

    #[tokio::test]
    async fn users_with_the_same_avatar_share_one_download() {
        let local = |user_id, tiny: Option<u8>, full: Option<u8>| user::Model {
            tinyavatar_s3_hash: tiny.map(|byte| vec![byte; BLOB_HASH_LENGTH]),
            avatar_s3_hash: full.map(|byte| vec![byte; BLOB_HASH_LENGTH]),
            ..sample_user(user_id)
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<wikidot_user::Model>::new()])
            .append_query_results([[
                local(1, Some(0xaa), Some(0xbb)),
                local(2, None, Some(0xaa)),
                local(3, None, Some(0xcc)),
                local(4, None, None),
            ]])
            .into_connection();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let server = tokio::spawn(serve_avatars(listener, Arc::clone(&requests)));
        let state = state_with_redis_reply_and_s3_endpoint(
            database.clone(),
            b"+OK\r\n",
            endpoint,
        )
        .await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let pages = [(1, 2), (3, 4)].map(|(created_by, updated_by)| FoundPageRow {
            preview: None,
            override_title: None,
            override_description: None,
            page_id: created_by,
            site_id: 1,
            title: None,
            alt_title: None,
            slug: None,
            page_category_id: None,
            page_revision_id: None,
            tags: None,
            created_at: None,
            created_by: Some(created_by),
            updated_at: None,
            updated_by: Some(updated_by),
            score: None,
            revision_count: None,
        });
        let displays = RenderService::load_wikidot_user_displays(&ctx, &pages)
            .await
            .unwrap();
        server.abort();

        let avatar = |user_id| displays[&user_id].avatar_data.as_ref();
        assert_eq!(avatar(1).unwrap().as_ref(), "data:image/png;base64,cG5n");
        assert!(Arc::ptr_eq(avatar(1).unwrap(), avatar(2).unwrap()));
        assert!(!Arc::ptr_eq(avatar(1).unwrap(), avatar(3).unwrap()));
        assert_eq!(avatar(4), None);
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 4, "{requests:?}");
    }

    #[test]
    fn author_matching_uses_names_and_slugs_like_wikidot() {
        // LISTPAGES-DEEP D3 probe shape: a local user named
        // "staff.operator" with slug "staff-operator".
        let by_name = BTreeSet::from(["staff.operator".to_owned()]);
        assert!(wikidot_author_matches(
            &by_name,
            Some("staff.operator"),
            Some("staff-operator"),
        ));
        // The username form does not match through the slug: '.' is not a
        // name separator in Wikidot author normalization.
        assert!(!wikidot_author_matches(
            &by_name,
            Some("Someone Else"),
            Some("staff-operator"),
        ));

        let by_slug = BTreeSet::from(["staff-operator".to_owned()]);
        assert!(wikidot_author_matches(
            &by_slug,
            Some("staff.operator"),
            Some("staff-operator"),
        ));
        assert!(wikidot_author_matches(
            &by_slug,
            Some("Staff Operator"),
            Some("unrelated"),
        ));
        assert!(!wikidot_author_matches(
            &by_slug,
            Some("staff.operator"),
            Some("staff-operator-x"),
        ));
        assert!(!wikidot_author_matches(&by_slug, None, None));
    }

    #[tokio::test]
    async fn data_and_count_queries_resolve_created_by_once() {
        use crate::services::page_query::AuthorSelector;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut cache = BTreeMap::new();
        let key = list_pages_author_cache_key(&[Cow::Borrowed("artex-hunter-a")], true);
        let lookups = AtomicUsize::new(0);
        let resolve = || {
            lookups.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Ok(ResolvedListPagesAuthors::Any {
                user_ids: vec![42],
                wikidot_snapshot_names: vec![Cow::Borrowed("artex-hunter-a")],
            }))
        };

        let data = resolve_authors_cached(key.clone(), &mut cache, resolve)
            .await
            .expect("data query author resolution");
        let count = resolve_authors_cached(key, &mut cache, resolve)
            .await
            .expect("count query author resolution");

        assert_eq!(lookups.load(Ordering::SeqCst), 1);
        assert_eq!(data.as_selector(), count.as_selector());
        assert_eq!(
            data.as_selector(),
            AuthorSelector::Any {
                user_ids: &[42],
                wikidot_snapshot_names: &[Cow::Borrowed("artex-hunter-a")],
            }
        );
    }

    #[tokio::test]
    async fn negated_author_selectors_do_not_reuse_positive_resolution() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let mut cache = BTreeMap::new();
        let positive_key =
            list_pages_author_cache_key(&[Cow::Borrowed("artex-hunter-a")], true);
        let mut negated_key = positive_key.clone();
        negated_key.negated = true;
        let lookups = AtomicUsize::new(0);
        let resolve = || {
            let next = lookups.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Ok(ResolvedListPagesAuthors::Any {
                user_ids: vec![next as i64],
                wikidot_snapshot_names: Vec::new(),
            }))
        };

        let positive = resolve_authors_cached(positive_key, &mut cache, resolve)
            .await
            .expect("positive author resolution");
        let negated = resolve_authors_cached(negated_key, &mut cache, resolve)
            .await
            .expect("negated author resolution");

        assert_eq!(lookups.load(Ordering::SeqCst), 2);
        assert_ne!(positive.as_selector(), negated.as_selector());
    }
}
