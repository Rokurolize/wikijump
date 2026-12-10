/*
 * services/forum_thread/service.rs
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

use super::structs::{
    CreateForumThread, ForumThreadSummary, GetForumThread, ListSiteForumThreads,
    ListSiteForumThreadsOutput, TouchForumThread,
};
use crate::constants::ANONYMOUS_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_category::{
    self, Entity as ForumCategory, Model as ForumCategoryModel,
};
use crate::models::forum_group::{self, Entity as ForumGroup};
use crate::models::forum_thread::{
    self, Entity as ForumThread, Model as ForumThreadModel,
};
use crate::models::page::Model as PageModel;
use crate::services::forum::{CreateForumCategory, CreateForumGroup};
use crate::services::{
    ForumLockService, ForumService, MutationAuthorization, PermissionService,
    ServiceContext,
};
use crate::utils::now;
use pastey::paste;
use sea_orm::sea_query::{ArrayType, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait,
    FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Set,
    Statement, Value,
};
use sea_query::Expr;

const DEFAULT_THREAD_LIST_LIMIT: u64 = 20;
const MAX_THREAD_LIST_LIMIT: u64 = 100;

pub fn normalize_thread_list_pagination(
    limit: Option<u64>,
    offset: Option<u64>,
) -> (u64, u64) {
    let limit = limit
        .unwrap_or(DEFAULT_THREAD_LIST_LIMIT)
        .clamp(1, MAX_THREAD_LIST_LIMIT);
    let offset = offset.unwrap_or(0);
    (limit, offset)
}

#[derive(Debug, FromQueryResult)]
struct SiteThreadRow {
    forum_thread_id: i64,
    forum_category_id: i64,
    forum_group_id: i64,
    site_id: i64,
    category_name: String,
    group_name: String,
    page_id: Option<i64>,
    created_by: i64,
    created_at: time::OffsetDateTime,
    updated_at: Option<time::OffsetDateTime>,
    title: String,
    description: String,
    sticky: bool,
    post_count: i64,
}

#[derive(Debug, FromQueryResult)]
struct CountRow {
    total_count: i64,
}

#[derive(Debug)]
pub struct ForumThreadService;

impl ForumThreadService {
    pub async fn get_or_create_page_discussion(
        ctx: &ServiceContext<'_>,
        page: &PageModel,
        user_id: i64,
        title: &str,
    ) -> Result<ForumThreadModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get or create page discussion for page ID {}",
                    page.page_id,
                ),
                ErrorType::ForumThread,
            )
        };
        let txn = ctx.transaction();
        let user_id = MutationAuthorization::require_matching_actor(
            ctx,
            user_id,
            "create a page discussion",
        )?;
        let can_view_page =
            PermissionService::check_user_can_view_page(ctx, Some(user_id), page)
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to check page-view permission for page ID {}",
                            page.page_id,
                        ),
                        ErrorType::Permission,
                    )
                })?;
        if !can_view_page {
            bail!(Error::new(
                format!(
                    "user ID {user_id} cannot create a page discussion for page ID {}",
                    page.page_id,
                ),
                ErrorType::PermissionDenied,
            ));
        }

        let pointed_thread = match page.discussion_thread_id {
            Some(thread_id) => ForumThread::find_by_id(thread_id)
                .lock_exclusive()
                .one(txn)
                .await
                .or_raise(make_error)?,
            None => None,
        };
        let associated_thread = ForumThread::find()
            .filter(forum_thread::Column::PageId.eq(page.page_id))
            .lock_exclusive()
            .one(txn)
            .await
            .or_raise(make_error)?;

        if let Some(mut thread) = pointed_thread {
            Self::ensure_page_discussion_site(&thread, page)?;
            if thread.page_id.is_some() && thread.page_id != Some(page.page_id) {
                bail!(Error::new(
                    format!(
                        "page discussion thread ID {} points to page ID {:?}, not page ID {}",
                        thread.forum_thread_id, thread.page_id, page.page_id,
                    ),
                    ErrorType::ForumThread,
                ));
            }

            if thread.deleted_at.is_some() {
                bail!(Error::new(
                    format!(
                        "page discussion thread ID {} has been deleted",
                        thread.forum_thread_id,
                    ),
                    ErrorType::ForumThread,
                ));
            }
            Self::ensure_page_discussion_container_active(ctx, &thread, page).await?;

            if let Some(associated) = associated_thread.as_ref() {
                Self::ensure_page_discussion_site(associated, page)?;
                if associated.forum_thread_id != thread.forum_thread_id {
                    bail!(Error::new(
                        format!(
                            "page ID {} has conflicting discussion thread IDs {} and {}",
                            page.page_id,
                            thread.forum_thread_id,
                            associated.forum_thread_id,
                        ),
                        ErrorType::ForumThread,
                    ));
                }
            }
            if thread.page_id != Some(page.page_id) {
                let claim = ForumThread::update_many()
                    .set(forum_thread::ActiveModel {
                        page_id: Set(Some(page.page_id)),
                        ..Default::default()
                    })
                    .filter(
                        Condition::all()
                            .add(
                                forum_thread::Column::ForumThreadId
                                    .eq(thread.forum_thread_id),
                            )
                            .add(forum_thread::Column::PageId.is_null()),
                    )
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
                if claim.rows_affected != 1 {
                    bail!(Error::new(
                        format!(
                            "page discussion thread ID {} could not be claimed by page ID {}",
                            thread.forum_thread_id, page.page_id,
                        ),
                        ErrorType::ForumThread,
                    ));
                }
                thread.page_id = Some(page.page_id);
            }
            return Ok(thread);
        }

        if let Some(thread) = associated_thread {
            Self::ensure_page_discussion_site(&thread, page)?;
            if thread.deleted_at.is_some() {
                bail!(Error::new(
                    format!(
                        "page discussion thread ID {} has been deleted",
                        thread.forum_thread_id,
                    ),
                    ErrorType::ForumThread,
                ));
            }
            Self::ensure_page_discussion_container_active(ctx, &thread, page).await?;
            if page.discussion_thread_id != Some(thread.forum_thread_id) {
                let mut page = page.clone().into_active_model();
                page.discussion_thread_id = Set(Some(thread.forum_thread_id));
                page.update(txn).await.or_raise(make_error)?;
            }
            return Ok(thread);
        }

        let category = Self::ensure_page_discussion_category(ctx, page.site_id).await?;

        let lock_status = ForumLockService::check_category_posting_allowed(
            ctx,
            category.site_id,
            category.forum_category_id,
            category.forum_group_id,
            user_id,
        )
        .await
        .or_raise(make_error)?;
        if !lock_status.can_post {
            bail!(Error::new(
                "forum category or group is locked",
                ErrorType::PermissionDenied,
            ));
        }

        ForumThread::insert(forum_thread::ActiveModel {
            forum_category_id: Set(category.forum_category_id),
            forum_group_id: Set(category.forum_group_id),
            site_id: Set(category.site_id),
            page_id: Set(Some(page.page_id)),
            created_by: Set(user_id),
            title: Set(title.to_owned()),
            description: Set(format!(
                "This is the discussion related to the wiki page {title} .",
            )),
            sticky: Set(false),
            from_wikidot: Set(true),
            ..Default::default()
        })
        .on_conflict(
            OnConflict::column(forum_thread::Column::PageId)
                .do_nothing()
                .to_owned(),
        )
        .exec_without_returning(txn)
        .await
        .or_raise(make_error)?;

        let thread = ForumThread::find()
            .filter(forum_thread::Column::PageId.eq(page.page_id))
            .filter(forum_thread::Column::DeletedAt.is_null())
            .lock_exclusive()
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_else(make_error)?;

        let mut page = page.clone().into_active_model();
        page.discussion_thread_id = Set(Some(thread.forum_thread_id));
        page.update(txn).await.or_raise(make_error)?;
        Ok(thread)
    }

    async fn ensure_page_discussion_category(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<ForumCategoryModel> {
        if let Some(category) =
            Self::active_page_discussion_category(ctx, site_id).await?
        {
            return Ok(category);
        }

        let txn = ctx.transaction();
        let group =
            ForumGroup::find()
                .filter(forum_group::Column::SiteId.eq(site_id))
                .filter(forum_group::Column::Name.eq("Hidden"))
                .filter(forum_group::Column::DeletedAt.is_null())
                .order_by_asc(forum_group::Column::SortIndex)
                .lock_exclusive()
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to find the hidden forum group in site ID {site_id}",
                        ),
                        ErrorType::ForumGroup,
                    )
                })?;
        let group = match group {
            Some(group) => group,
            None => ForumService::create_group(
                ctx,
                CreateForumGroup {
                    site_id,
                    user_id: ANONYMOUS_USER_ID,
                    name: "Hidden".to_owned(),
                    description: "Hidden group used for storing some discussion threads."
                        .to_owned(),
                    visible: false,
                    sort_index: None,
                    from_wikidot: true,
                },
            )
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to create the hidden forum group in site ID {site_id}",
                    ),
                    ErrorType::ForumGroup,
                )
            })?,
        };

        ForumService::create_category(
            ctx,
            CreateForumCategory {
                forum_group_id: group.forum_group_id,
                user_id: ANONYMOUS_USER_ID,
                name: "Per page discussions".to_owned(),
                description: concat!(
                    "This category groups discussions related to particular pages ",
                    "within this site.",
                )
                .to_owned(),
                sort_index: None,
                max_nest_level: None,
                per_page_discussion: Some(true),
                layout: None,
                from_wikidot: true,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to create the per-page discussion forum category in site ID {site_id}",
                ),
                ErrorType::ForumCategory,
            )
        })
    }

    async fn active_page_discussion_category(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Option<ForumCategoryModel>> {
        let txn = ctx.transaction();
        let categories = ForumCategory::find()
            .filter(forum_category::Column::SiteId.eq(site_id))
            .filter(forum_category::Column::DeletedAt.is_null())
            .filter(forum_category::Column::PerPageDiscussion.eq(true))
            .order_by_asc(forum_category::Column::SortIndex)
            .order_by_asc(forum_category::Column::ForumCategoryId)
            .lock_exclusive()
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to find active per-page discussion categories in site ID {}",
                        site_id,
                    ),
                    ErrorType::ForumCategory,
                )
            })?;

        for category in categories {
            let group = ForumGroup::find_by_id(category.forum_group_id)
                .lock_exclusive()
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        format!(
                            "failed to load forum group ID {} for page discussion category ID {}",
                            category.forum_group_id, category.forum_category_id,
                        ),
                        ErrorType::ForumGroup,
                    )
                })?
                .ok_or_else(|| {
                    Error::new(
                        format!(
                            "page discussion category ID {} has no forum group ID {}",
                            category.forum_category_id, category.forum_group_id,
                        ),
                        ErrorType::ForumGroup,
                    )
                })?;
            if group.site_id != site_id {
                bail!(Error::new(
                    format!(
                        "page discussion category ID {} belongs to site ID {}, but group ID {} belongs to site ID {}",
                        category.forum_category_id,
                        category.site_id,
                        group.forum_group_id,
                        group.site_id,
                    ),
                    ErrorType::ForumGroup,
                ));
            }
            if group.deleted_at.is_none() {
                return Ok(Some(category));
            }
        }

        Ok(None)
    }

    fn ensure_page_discussion_site(
        thread: &ForumThreadModel,
        page: &PageModel,
    ) -> Result<()> {
        if thread.site_id == page.site_id {
            return Ok(());
        }
        bail!(Error::new(
            format!(
                "page discussion thread ID {} belongs to site ID {}, not page site ID {}",
                thread.forum_thread_id, thread.site_id, page.site_id,
            ),
            ErrorType::ForumThread,
        ));
    }

    async fn ensure_page_discussion_container_active(
        ctx: &ServiceContext<'_>,
        thread: &ForumThreadModel,
        page: &PageModel,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let category = ForumCategory::find_by_id(thread.forum_category_id)
            .lock_exclusive()
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to load forum category ID {} for page discussion thread ID {}",
                        thread.forum_category_id, thread.forum_thread_id,
                    ),
                    ErrorType::ForumCategory,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "page discussion thread ID {} has no forum category ID {}",
                        thread.forum_thread_id, thread.forum_category_id,
                    ),
                    ErrorType::ForumCategory,
                )
            })?;
        if category.deleted_at.is_some()
            || category.site_id != page.site_id
            || category.forum_group_id != thread.forum_group_id
        {
            bail!(Error::new(
                format!(
                    "page discussion thread ID {} belongs to an inactive or inconsistent forum category ID {}",
                    thread.forum_thread_id, category.forum_category_id,
                ),
                ErrorType::ForumCategory,
            ));
        }

        let group = ForumGroup::find_by_id(thread.forum_group_id)
            .lock_exclusive()
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to load forum group ID {} for page discussion thread ID {}",
                        thread.forum_group_id, thread.forum_thread_id,
                    ),
                    ErrorType::ForumGroup,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "page discussion thread ID {} has no forum group ID {}",
                        thread.forum_thread_id, thread.forum_group_id,
                    ),
                    ErrorType::ForumGroup,
                )
            })?;
        if group.deleted_at.is_some() || group.site_id != page.site_id {
            bail!(Error::new(
                format!(
                    "page discussion thread ID {} belongs to inactive or cross-site forum group ID {}",
                    thread.forum_thread_id, group.forum_group_id,
                ),
                ErrorType::ForumGroup,
            ));
        }

        Ok(())
    }

    fn ensure_thread_creation_allowed(category: &ForumCategoryModel) -> Result<()> {
        if category.per_page_discussion == Some(true) {
            bail!(Error::new(
                format!(
                    "cannot create a forum thread manually in per-page discussion category ID {}",
                    category.forum_category_id,
                ),
                ErrorType::PermissionDenied,
            ));
        }
        Ok(())
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        CreateForumThread {
            forum_category_id,
            user_id,
            associated_page_id,
            title,
            description,
            sticky,
            from_wikidot,
        }: CreateForumThread,
    ) -> Result<ForumThreadModel> {
        let category = ForumService::get_category_direct(ctx, forum_category_id, false)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to create forum thread in category ID {}",
                        forum_category_id,
                    ),
                    ErrorType::ForumThread,
                )
            })?;
        Self::ensure_thread_creation_allowed(&category)?;

        let status = ForumLockService::check_category_posting_allowed(
            ctx,
            category.site_id,
            category.forum_category_id,
            category.forum_group_id,
            user_id,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to check forum tier locks for category ID {}",
                    forum_category_id,
                ),
                ErrorType::ForumCategory,
            )
        })?;
        if !status.can_post {
            bail!(Error::new(
                "forum category or group is locked",
                ErrorType::PermissionDenied,
            ));
        }

        let txn = ctx.transaction();
        let model = forum_thread::ActiveModel {
            forum_category_id: Set(category.forum_category_id),
            forum_group_id: Set(category.forum_group_id),
            site_id: Set(category.site_id),
            page_id: Set(associated_page_id),
            created_by: Set(user_id),
            title: Set(title),
            description: Set(description),
            sticky: Set(sticky),
            from_wikidot: Set(from_wikidot),
            ..Default::default()
        };

        let thread = model.insert(txn).await.or_raise(|| {
            Error::new(
                format!(
                    "failed to create forum thread in category ID {} by user ID {}",
                    forum_category_id, user_id,
                ),
                ErrorType::ForumThread,
            )
        })?;

        // WJ-1340 (unresolved): creating a thread does not notify category watchers.
        // Resolving it needs a forum-category watcher-delivery pipeline and live Wikidot
        // evidence of which thread creations produce notifications.

        Ok(thread)
    }

    pub async fn touch_activity(
        ctx: &ServiceContext<'_>,
        TouchForumThread {
            forum_thread_id,
            user_id,
        }: TouchForumThread,
    ) -> Result<ForumThreadModel> {
        let thread = Self::get(
            ctx,
            GetForumThread {
                forum_thread_id,
                include_deleted: false,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to touch activity for forum thread ID {}",
                    forum_thread_id,
                ),
                ErrorType::ForumThread,
            )
        })?;

        let txn = ctx.transaction();
        let model = forum_thread::ActiveModel {
            forum_thread_id: Set(thread.forum_thread_id),
            updated_by: Set(user_id),
            updated_at: Set(Some(now())),
            ..Default::default()
        };

        let thread = model.update(txn).await.or_raise(|| {
            Error::new(
                format!(
                    "failed to touch activity for forum thread ID {}",
                    forum_thread_id,
                ),
                ErrorType::ForumThread,
            )
        })?;

        Ok(thread)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        GetForumThread {
            forum_thread_id,
            include_deleted,
        }: GetForumThread,
    ) -> Result<Option<ForumThreadModel>> {
        let txn = ctx.transaction();
        let thread = ForumThread::find()
            .filter(
                Condition::all()
                    .add(forum_thread::Column::ForumThreadId.eq(forum_thread_id))
                    .add_option(Self::deleted_condition(
                        include_deleted,
                        forum_thread::Column::DeletedAt,
                    )),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get forum thread ID {}", forum_thread_id),
                    ErrorType::ForumThread,
                )
            })?;

        Ok(thread)
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        key: GetForumThread,
    ) -> Result<ForumThreadModel> {
        find_or_error!(Self::get_optional(ctx, key), "forum thread", ForumThread)
    }

    pub async fn list_site_threads(
        ctx: &ServiceContext<'_>,
        input: ListSiteForumThreads,
    ) -> Result<ListSiteForumThreadsOutput> {
        let make_error = || {
            Error::new(
                format!("failed to list forum threads for site ID {}", input.site_id),
                ErrorType::ForumThread,
            )
        };
        let txn = ctx.transaction();
        let backend = txn.get_database_backend();
        let (limit, offset) = normalize_thread_list_pagination(input.limit, input.offset);

        let mut where_clauses = vec![
            "ft.site_id = $1".to_owned(),
            "ft.deleted_at IS NULL".to_owned(),
            "fc.deleted_at IS NULL".to_owned(),
            "fg.deleted_at IS NULL".to_owned(),
        ];
        let mut values: Vec<Value> = vec![Value::BigInt(Some(input.site_id))];

        if !input.include_hidden_groups {
            where_clauses.push("fg.visible = TRUE".to_owned());
        }
        if let Some(category_ids) = input.category_ids.filter(|ids| !ids.is_empty()) {
            let idx = values.len() + 1;
            where_clauses.push(format!("ft.forum_category_id = ANY(${idx})"));
            values.push(Value::Array(
                ArrayType::BigInt,
                Some(Box::new(
                    category_ids
                        .into_iter()
                        .map(|id| Value::BigInt(Some(id)))
                        .collect(),
                )),
            ));
        }
        if let Some(exclude_ids) =
            input.exclude_category_ids.filter(|ids| !ids.is_empty())
        {
            let idx = values.len() + 1;
            where_clauses.push(format!("NOT (ft.forum_category_id = ANY(${idx}))"));
            values.push(Value::Array(
                ArrayType::BigInt,
                Some(Box::new(
                    exclude_ids
                        .into_iter()
                        .map(|id| Value::BigInt(Some(id)))
                        .collect(),
                )),
            ));
        }
        if let Some(created_by) = input.created_by {
            let idx = values.len() + 1;
            where_clauses.push(format!("ft.created_by = ${idx}"));
            values.push(Value::BigInt(Some(created_by)));
        }
        if let Some(sticky) = input.sticky {
            let idx = values.len() + 1;
            where_clauses.push(format!("ft.sticky = ${idx}"));
            values.push(Value::Bool(Some(sticky)));
        }
        if let Some(has_page) = input.has_page {
            if has_page {
                where_clauses.push("ft.page_id IS NOT NULL".to_owned());
            } else {
                where_clauses.push("ft.page_id IS NULL".to_owned());
            }
        }

        let where_sql = where_clauses.join(" AND ");
        let count_sql = format!(
            "SELECT COUNT(*)::BIGINT AS total_count \
             FROM forum_thread ft \
             INNER JOIN forum_category fc ON fc.forum_category_id = ft.forum_category_id \
             INNER JOIN forum_group fg ON fg.forum_group_id = ft.forum_group_id \
             WHERE {where_sql}"
        );
        let total_count = CountRow::find_by_statement(Statement::from_sql_and_values(
            backend,
            count_sql,
            values.clone(),
        ))
        .one(txn)
        .await
        .or_raise(make_error)?
        .map_or(0, |row| row.total_count.max(0) as u64);

        let limit_idx = values.len() + 1;
        let offset_idx = values.len() + 2;
        values.push(Value::BigInt(Some(limit as i64)));
        values.push(Value::BigInt(Some(offset as i64)));

        let order_sql = input.order.order_by_sql();
        let list_sql = format!(
            "SELECT \
                ft.forum_thread_id, \
                ft.forum_category_id, \
                ft.forum_group_id, \
                ft.site_id, \
                fc.name AS category_name, \
                fg.name AS group_name, \
                ft.page_id, \
                ft.created_by, \
                ft.created_at, \
                ft.updated_at, \
                ft.title, \
                ft.description, \
                ft.sticky, \
                COALESCE(pc.post_count, 0)::BIGINT AS post_count \
             FROM forum_thread ft \
             INNER JOIN forum_category fc ON fc.forum_category_id = ft.forum_category_id \
             INNER JOIN forum_group fg ON fg.forum_group_id = ft.forum_group_id \
             LEFT JOIN ( \
                SELECT forum_thread_id, COUNT(*)::BIGINT AS post_count \
                FROM forum_post \
                WHERE deleted_at IS NULL \
                GROUP BY forum_thread_id \
             ) pc ON pc.forum_thread_id = ft.forum_thread_id \
             WHERE {where_sql} \
             ORDER BY {order_sql} \
             LIMIT ${limit_idx} OFFSET ${offset_idx}"
        );

        let rows = SiteThreadRow::find_by_statement(Statement::from_sql_and_values(
            backend, list_sql, values,
        ))
        .all(txn)
        .await
        .or_raise(make_error)?;

        let threads = rows
            .into_iter()
            .map(|row| ForumThreadSummary {
                forum_thread_id: row.forum_thread_id,
                forum_category_id: row.forum_category_id,
                forum_group_id: row.forum_group_id,
                site_id: row.site_id,
                category_name: row.category_name,
                group_name: row.group_name,
                page_id: row.page_id,
                created_by: row.created_by,
                created_at: row.created_at,
                updated_at: row.updated_at,
                title: row.title,
                description: row.description,
                sticky: row.sticky,
                post_count: row.post_count,
            })
            .collect();

        Ok(ListSiteForumThreadsOutput {
            threads,
            total_count,
        })
    }

    /// Soft-deletes a forum thread (default normal operation).
    pub async fn soft_delete(
        ctx: &ServiceContext<'_>,
        input: super::structs::ForumThreadSoftDeleteInput,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let thread = ForumThread::find_by_id(input.forum_thread_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load forum thread for soft delete",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new("forum thread not found", ErrorType::ForumThreadNotFound)
            })?;

        if thread.deleted_at.is_some() {
            return Ok(());
        }
        let mut active: forum_thread::ActiveModel = thread.into();
        active.deleted_at = Set(Some(now()));
        active.deleted_by = Set(Some(input.actor_user_id));
        active.update(txn).await.or_raise(|| {
            Error::new(
                "failed to soft-delete forum thread",
                ErrorType::DatabaseQuery,
            )
        })?;
        Ok(())
    }

    /// Permanently hard-deletes a forum thread and all its posts after verifying the molly guard
    /// (`confirm_hard_delete == true` and `confirmation_phrase` matches thread title or `DELETE <id>`).
    pub async fn hard_delete(
        ctx: &ServiceContext<'_>,
        input: super::structs::ForumThreadHardDeleteInput,
    ) -> Result<super::structs::ForumThreadHardDeleteOutput> {
        let reason = input.reason.trim();
        if reason.len() < 3 || reason.len() > 1000 {
            bail!(Error::new(
                "hard-delete reason must be between 3 and 1000 characters",
                ErrorType::BadRequest,
            ));
        }

        let txn = ctx.transaction();
        let thread = ForumThread::find_by_id(input.forum_thread_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load forum thread for hard delete",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new("forum thread not found", ErrorType::ForumThreadNotFound)
            })?;

        validate_hard_delete_molly_guard(
            thread.forum_thread_id,
            &thread.title,
            input.confirm_hard_delete,
            &input.confirmation_phrase,
        )?;

        let posts = crate::models::forum_post::Entity::find()
            .filter(
                crate::models::forum_post::Column::ForumThreadId
                    .eq(thread.forum_thread_id),
            )
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list posts for hard-deleted thread",
                    ErrorType::DatabaseQuery,
                )
            })?;
        let deleted_post_count = posts.len() as i64;

        if let Some(page_id) = thread.page_id
            && let Some(page_model) = crate::models::page::Entity::find_by_id(page_id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("failed to load linked page", ErrorType::DatabaseQuery)
                })?
            && page_model.discussion_thread_id == Some(thread.forum_thread_id)
        {
            let mut page_active: crate::models::page::ActiveModel = page_model.into();
            page_active.discussion_thread_id = Set(None);
            page_active.update(txn).await.or_raise(|| {
                Error::new(
                    "failed to clear page discussion_thread_id",
                    ErrorType::DatabaseQuery,
                )
            })?;
        }

        crate::models::forum_thread_lock::Entity::delete_many()
            .filter(
                crate::models::forum_thread_lock::Column::ForumThreadId
                    .eq(thread.forum_thread_id),
            )
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to delete forum thread locks",
                    ErrorType::DatabaseQuery,
                )
            })?;

        crate::models::forum_post::Entity::delete_many()
            .filter(
                crate::models::forum_post::Column::ForumThreadId
                    .eq(thread.forum_thread_id),
            )
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to hard-delete forum thread posts",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let site_id = thread.site_id;
        let title = thread.title.clone();
        let thread_id = thread.forum_thread_id;
        ForumThread::delete_by_id(thread_id)
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to hard-delete forum thread",
                    ErrorType::DatabaseQuery,
                )
            })?;

        crate::services::AuditService::log(
            ctx,
            input.ip_address,
            crate::services::audit::AuditEvent::ForumThreadHardDeleted {
                site_id,
                forum_thread_id: thread_id,
                actor_user_id: input.actor_user_id,
                reason,
                deleted_post_count,
            },
        )
        .await?;

        Ok(super::structs::ForumThreadHardDeleteOutput {
            forum_thread_id: thread_id,
            site_id,
            title,
            deleted_post_count,
        })
    }

    fn deleted_condition(
        include_deleted: bool,
        column: impl ColumnTrait,
    ) -> Option<Expr> {
        if include_deleted {
            None
        } else {
            Some(column.is_null())
        }
    }
}

/// Validates the molly guard for hard-deleting a forum thread: requires `confirm_hard_delete == true`
/// and `confirmation_phrase` matching either the thread's title (case-insensitive) or `DELETE <id>`.
pub fn validate_hard_delete_molly_guard(
    forum_thread_id: i64,
    thread_title: &str,
    confirm_hard_delete: bool,
    confirmation_phrase: &str,
) -> Result<()> {
    if !confirm_hard_delete {
        bail!(Error::new(
            "hard deletion of a forum thread requires confirm_hard_delete = true",
            ErrorType::BadRequest,
        ));
    }
    let phrase = confirmation_phrase.trim();
    let expected_token = format!("DELETE {forum_thread_id}");
    let matches_title = !thread_title.trim().is_empty()
        && phrase.eq_ignore_ascii_case(thread_title.trim());
    let matches_token = phrase.eq_ignore_ascii_case(&expected_token);
    if !matches_title && !matches_token {
        bail!(Error::new(
            format!(
                "molly-guard confirmation mismatch: enter the thread title or '{expected_token}'"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::forum_thread::ForumThreadOrder;

    fn category(per_page_discussion: Option<bool>) -> ForumCategoryModel {
        ForumCategoryModel {
            forum_category_id: 7,
            forum_group_id: 3,
            site_id: 1,
            created_by: 2,
            created_at: now(),
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            name: "Category".to_owned(),
            description: String::new(),
            sort_index: 0,
            from_wikidot: false,
            max_nest_level: None,
            per_page_discussion,
            layout: None,
        }
    }

    #[test]
    fn rejects_thread_creation_in_per_page_discussion_category() {
        let error =
            ForumThreadService::ensure_thread_creation_allowed(&category(Some(true)))
                .expect_err("per-page discussion categories must reject manual threads");

        assert_eq!(error.error_type, ErrorType::PermissionDenied);
        assert!(error.message.contains("per-page discussion"));
    }

    #[test]
    fn allows_thread_creation_in_ordinary_categories() {
        for per_page_discussion in [Some(false), None] {
            ForumThreadService::ensure_thread_creation_allowed(&category(
                per_page_discussion,
            ))
            .expect("ordinary categories must keep allowing thread creation");
        }
    }

    #[test]
    fn thread_list_pagination_and_order_parsing() {
        assert_eq!(normalize_thread_list_pagination(None, None), (20, 0));
        assert_eq!(normalize_thread_list_pagination(Some(0), Some(5)), (1, 5));
        assert_eq!(
            normalize_thread_list_pagination(Some(250), Some(10)),
            (100, 10)
        );

        assert_eq!(
            ForumThreadOrder::parse_module_order("created_at desc"),
            Some(ForumThreadOrder::CreatedAtDesc)
        );
        assert_eq!(
            ForumThreadOrder::parse_module_order("updated_at asc"),
            Some(ForumThreadOrder::UpdatedAtAsc)
        );
        assert_eq!(
            ForumThreadOrder::parse_module_order("title asc"),
            Some(ForumThreadOrder::TitleAsc)
        );
        assert_eq!(
            ForumThreadOrder::parse_module_order("posts desc"),
            Some(ForumThreadOrder::PostCountDesc)
        );
        assert_eq!(
            ForumThreadOrder::parse_module_order("sticky"),
            Some(ForumThreadOrder::StickyUpdatedAtDesc)
        );
        assert_eq!(ForumThreadOrder::parse_module_order("invalid"), None);
    }

    #[test]
    fn molly_guard_rejects_unconfirmed_or_mismatched_hard_delete() {
        assert!(
            validate_hard_delete_molly_guard(42, "Spam Thread", false, "DELETE 42")
                .is_err()
        );
        assert!(
            validate_hard_delete_molly_guard(42, "Spam Thread", true, "wrong").is_err()
        );
        assert!(
            validate_hard_delete_molly_guard(42, "Spam Thread", true, "DELETE 99")
                .is_err()
        );
        assert!(
            validate_hard_delete_molly_guard(42, "Spam Thread", true, "DELETE 42")
                .is_ok()
        );
        assert!(
            validate_hard_delete_molly_guard(42, "Spam Thread", true, "spam thread")
                .is_ok()
        );
    }
}
