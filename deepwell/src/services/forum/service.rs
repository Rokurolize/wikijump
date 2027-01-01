/*
 * services/forum/service.rs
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
    CreateForumCategory, CreateForumGroup, DeleteForumCategory, DeleteForumGroup,
    ForumGroupStructure, GetForumCategory, GetForumGroups, GetForumStructure,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_category::{
    self, Entity as ForumCategory, Model as ForumCategoryModel,
};
use crate::models::forum_group::{self, Entity as ForumGroup, Model as ForumGroupModel};
use crate::services::ServiceContext;
use crate::utils::now;
use pastey::paste;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use sea_query::Expr;
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct ForumService;

impl ForumService {
    pub async fn create_group(
        ctx: &ServiceContext<'_>,
        CreateForumGroup {
            site_id,
            user_id,
            name,
            description,
            visible,
            sort_index,
            from_wikidot,
        }: CreateForumGroup,
    ) -> Result<ForumGroupModel> {
        let sort_index = match sort_index {
            Some(sort_index) => {
                Self::check_sort_index(sort_index, "group sort index")?;
                sort_index
            }
            None => Self::next_group_sort_index(ctx, site_id).await?,
        };

        let make_error = || {
            Error::new(
                format!(
                    "failed to create forum group in site ID {} by user ID {}",
                    site_id, user_id,
                ),
                ErrorType::ForumGroup,
            )
        };

        let txn = ctx.transaction();
        let model = forum_group::ActiveModel {
            site_id: Set(site_id),
            created_by: Set(user_id),
            name: Set(name),
            description: Set(description),
            visible: Set(visible),
            sort_index: Set(sort_index),
            from_wikidot: Set(from_wikidot),
            ..Default::default()
        };

        let group = model.insert(txn).await.or_raise(make_error)?;
        Ok(group)
    }

    pub async fn delete_group(
        ctx: &ServiceContext<'_>,
        DeleteForumGroup {
            forum_group_id,
            user_id,
        }: DeleteForumGroup,
    ) -> Result<ForumGroupModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to delete forum group ID {} by user ID {}",
                    forum_group_id, user_id,
                ),
                ErrorType::ForumGroup,
            )
        };

        let group = Self::get_group_direct(ctx, forum_group_id, false)
            .await
            .or_raise(make_error)?;

        let model = forum_group::ActiveModel {
            forum_group_id: Set(group.forum_group_id),
            deleted_by: Set(Some(user_id)),
            deleted_at: Set(Some(now())),
            ..Default::default()
        };

        let group = model.update(txn).await.or_raise(make_error)?;
        Ok(group)
    }

    pub async fn get_group_direct_optional(
        ctx: &ServiceContext<'_>,
        forum_group_id: i64,
        include_deleted: bool,
    ) -> Result<Option<ForumGroupModel>> {
        let txn = ctx.transaction();
        let group = ForumGroup::find()
            .filter(
                Condition::all()
                    .add(forum_group::Column::ForumGroupId.eq(forum_group_id))
                    .add_option(Self::deleted_condition(
                        include_deleted,
                        forum_group::Column::DeletedAt,
                    )),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get forum group ID {} directly", forum_group_id),
                    ErrorType::ForumGroup,
                )
            })?;

        Ok(group)
    }

    pub async fn get_group_direct(
        ctx: &ServiceContext<'_>,
        forum_group_id: i64,
        include_deleted: bool,
    ) -> Result<ForumGroupModel> {
        find_or_error!(
            Self::get_group_direct_optional(ctx, forum_group_id, include_deleted),
            "forum group",
            ForumGroup,
        )
    }

    pub async fn list_groups(
        ctx: &ServiceContext<'_>,
        GetForumGroups {
            site_id,
            include_deleted,
            visible_groups_only,
        }: GetForumGroups,
    ) -> Result<Vec<ForumGroupModel>> {
        let txn = ctx.transaction();
        let groups = ForumGroup::find()
            .filter(
                Condition::all()
                    .add(forum_group::Column::SiteId.eq(site_id))
                    .add_option(Self::deleted_condition(
                        include_deleted,
                        forum_group::Column::DeletedAt,
                    ))
                    .add_option(
                        visible_groups_only
                            .then(|| forum_group::Column::Visible.eq(true)),
                    ),
            )
            .order_by_asc(forum_group::Column::SortIndex)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list forum groups in site ID {}", site_id),
                    ErrorType::ForumGroup,
                )
            })?;

        Ok(groups)
    }

    pub async fn create_category(
        ctx: &ServiceContext<'_>,
        CreateForumCategory {
            forum_group_id,
            user_id,
            name,
            description,
            sort_index,
            max_nest_level,
            per_page_discussion,
            layout,
            from_wikidot,
        }: CreateForumCategory,
    ) -> Result<ForumCategoryModel> {
        let group = Self::get_group_direct(ctx, forum_group_id, false).await?;

        let sort_index = match sort_index {
            Some(sort_index) => {
                Self::check_sort_index(sort_index, "category sort index")?;
                sort_index
            }
            None => Self::next_category_sort_index(ctx, forum_group_id).await?,
        };

        if let Some(max_nest_level) = max_nest_level {
            Self::check_max_nest_level(max_nest_level)?;
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to create forum category in group ID {} by user ID {}",
                    forum_group_id, user_id,
                ),
                ErrorType::ForumCategory,
            )
        };

        let txn = ctx.transaction();
        let model = forum_category::ActiveModel {
            forum_group_id: Set(group.forum_group_id),
            site_id: Set(group.site_id),
            created_by: Set(user_id),
            name: Set(name),
            description: Set(description),
            sort_index: Set(sort_index),
            max_nest_level: Set(max_nest_level),
            per_page_discussion: Set(per_page_discussion),
            layout: Set(layout),
            from_wikidot: Set(from_wikidot),
            ..Default::default()
        };

        let category = model.insert(txn).await.or_raise(make_error)?;
        Ok(category)
    }

    pub async fn delete_category(
        ctx: &ServiceContext<'_>,
        DeleteForumCategory {
            forum_category_id,
            user_id,
        }: DeleteForumCategory,
    ) -> Result<ForumCategoryModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!(
                    "failed to delete forum category ID {} by user ID {}",
                    forum_category_id, user_id,
                ),
                ErrorType::ForumCategory,
            )
        };

        let category = Self::get_category_direct(ctx, forum_category_id, false)
            .await
            .or_raise(make_error)?;

        let model = forum_category::ActiveModel {
            forum_category_id: Set(category.forum_category_id),
            deleted_by: Set(Some(user_id)),
            deleted_at: Set(Some(now())),
            ..Default::default()
        };

        let category = model.update(txn).await.or_raise(make_error)?;
        Ok(category)
    }

    pub async fn get_category_optional(
        ctx: &ServiceContext<'_>,
        GetForumCategory {
            site_id,
            forum_category_id,
            include_deleted,
        }: GetForumCategory,
    ) -> Result<Option<ForumCategoryModel>> {
        let txn = ctx.transaction();
        let category = ForumCategory::find()
            .filter(
                Condition::all()
                    .add(forum_category::Column::SiteId.eq(site_id))
                    .add(forum_category::Column::ForumCategoryId.eq(forum_category_id))
                    .add_option(Self::deleted_condition(
                        include_deleted,
                        forum_category::Column::DeletedAt,
                    )),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to get forum category ID {} in site ID {}",
                        forum_category_id, site_id,
                    ),
                    ErrorType::ForumCategory,
                )
            })?;

        Ok(category)
    }

    pub async fn get_category(
        ctx: &ServiceContext<'_>,
        key: GetForumCategory,
    ) -> Result<ForumCategoryModel> {
        find_or_error!(
            Self::get_category_optional(ctx, key),
            "forum category",
            ForumCategory,
        )
    }

    pub async fn get_category_direct_optional(
        ctx: &ServiceContext<'_>,
        forum_category_id: i64,
        include_deleted: bool,
    ) -> Result<Option<ForumCategoryModel>> {
        let txn = ctx.transaction();
        let category = ForumCategory::find()
            .filter(
                Condition::all()
                    .add(forum_category::Column::ForumCategoryId.eq(forum_category_id))
                    .add_option(Self::deleted_condition(
                        include_deleted,
                        forum_category::Column::DeletedAt,
                    )),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to get forum category ID {} directly",
                        forum_category_id,
                    ),
                    ErrorType::ForumCategory,
                )
            })?;

        Ok(category)
    }

    pub async fn get_category_direct(
        ctx: &ServiceContext<'_>,
        forum_category_id: i64,
        include_deleted: bool,
    ) -> Result<ForumCategoryModel> {
        find_or_error!(
            Self::get_category_direct_optional(ctx, forum_category_id, include_deleted),
            "forum category",
            ForumCategory,
        )
    }

    pub async fn get_structure(
        ctx: &ServiceContext<'_>,
        GetForumStructure {
            site_id,
            include_deleted,
            visible_groups_only,
        }: GetForumStructure,
    ) -> Result<Vec<ForumGroupStructure>> {
        let make_error = || {
            Error::new(
                format!("failed to get forum structure in site ID {}", site_id),
                ErrorType::Forum,
            )
        };

        let groups = Self::list_groups(
            ctx,
            GetForumGroups {
                site_id,
                include_deleted,
                visible_groups_only,
            },
        )
        .await
        .or_raise(make_error)?;
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let group_ids = groups
            .iter()
            .map(|group| group.forum_group_id)
            .collect::<Vec<_>>();
        let categories = ForumCategory::find()
            .filter(
                Condition::all()
                    .add(forum_category::Column::SiteId.eq(site_id))
                    .add(forum_category::Column::ForumGroupId.is_in(group_ids))
                    .add_option(Self::deleted_condition(
                        include_deleted,
                        forum_category::Column::DeletedAt,
                    )),
            )
            .order_by_asc(forum_category::Column::SortIndex)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let mut grouped_categories: BTreeMap<i64, Vec<ForumCategoryModel>> =
            BTreeMap::new();

        for category in categories {
            grouped_categories
                .entry(category.forum_group_id)
                .or_default()
                .push(category);
        }

        let mut structure = Vec::new();
        for group in groups {
            let categories = grouped_categories
                .remove(&group.forum_group_id)
                .unwrap_or_default();

            structure.push(ForumGroupStructure { group, categories });
        }

        Ok(structure)
    }

    async fn next_group_sort_index(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<i32> {
        let txn = ctx.transaction();
        let group = ForumGroup::find()
            .filter(
                Condition::all()
                    .add(forum_group::Column::SiteId.eq(site_id))
                    .add(forum_group::Column::DeletedAt.is_null()),
            )
            .order_by_desc(forum_group::Column::SortIndex)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to determine next forum group sort index in site ID {}",
                        site_id,
                    ),
                    ErrorType::ForumGroup,
                )
            })?;

        Ok(group.map(|group| group.sort_index + 1).unwrap_or(0))
    }

    async fn next_category_sort_index(
        ctx: &ServiceContext<'_>,
        forum_group_id: i64,
    ) -> Result<i32> {
        let txn = ctx.transaction();
        let category = ForumCategory::find()
            .filter(
                Condition::all()
                    .add(forum_category::Column::ForumGroupId.eq(forum_group_id))
                    .add(forum_category::Column::DeletedAt.is_null()),
            )
            .order_by_desc(forum_category::Column::SortIndex)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to determine next forum category sort index in group ID {}",
                        forum_group_id,
                    ),
                    ErrorType::ForumCategory,
                )
            })?;

        Ok(category
            .map(|category| category.sort_index + 1)
            .unwrap_or(0))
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

    fn check_sort_index(sort_index: i32, name: &str) -> Result<()> {
        if sort_index < 0 {
            bail!(Error::new(
                format!("{name} cannot be negative, got {sort_index}"),
                ErrorType::BadRequest,
            ));
        }

        Ok(())
    }

    fn check_max_nest_level(max_nest_level: i16) -> Result<()> {
        if !(0..=10).contains(&max_nest_level) {
            bail!(Error::new(
                format!(
                    "forum max_nest_level must be between 0 and 10, got {}",
                    max_nest_level,
                ),
                ErrorType::BadRequest,
            ));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::forum::test_database::{SITE_ID, TestDatabase, USER_ID};
    use time::OffsetDateTime;

    const GROUP_ID: i64 = 3;
    const CATEGORY_ID: i64 = 5;
    const GROUPS: &str = r#"FROM "forum_group""#;
    const CATEGORIES: &str = r#"FROM "forum_category""#;

    fn group(forum_group_id: i64, sort_index: i32) -> ForumGroupModel {
        ForumGroupModel {
            forum_group_id,
            site_id: SITE_ID,
            created_by: USER_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            name: "Main".to_owned(),
            description: String::new(),
            visible: true,
            sort_index,
            from_wikidot: false,
        }
    }

    fn category(
        forum_category_id: i64,
        forum_group_id: i64,
        sort_index: i32,
    ) -> ForumCategoryModel {
        ForumCategoryModel {
            forum_category_id,
            forum_group_id,
            site_id: SITE_ID,
            created_by: USER_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            name: "General".to_owned(),
            description: String::new(),
            sort_index,
            from_wikidot: false,
            max_nest_level: None,
            per_page_discussion: None,
            layout: None,
        }
    }

    fn new_group(sort_index: Option<i32>) -> CreateForumGroup {
        CreateForumGroup {
            site_id: SITE_ID,
            user_id: USER_ID,
            name: "Main".to_owned(),
            description: "about".to_owned(),
            visible: false,
            sort_index,
            from_wikidot: true,
        }
    }

    fn new_category(
        sort_index: Option<i32>,
        max_nest_level: Option<i16>,
    ) -> CreateForumCategory {
        CreateForumCategory {
            forum_group_id: GROUP_ID,
            user_id: USER_ID,
            name: "General".to_owned(),
            description: "talk".to_owned(),
            sort_index,
            max_nest_level,
            per_page_discussion: Some(true),
            layout: Some("wikidot".to_owned()),
            from_wikidot: false,
        }
    }

    #[tokio::test]
    async fn new_groups_go_to_the_requested_place_or_after_the_last_group() {
        let database =
            TestDatabase::new().on(r#"INSERT INTO "forum_group""#, [group(GROUP_ID, 0)]);
        for (existing, requested, written, statement_count) in [
            (vec![], None, 0, 2),
            (vec![group(2, 4)], None, 5, 2),
            (vec![group(2, 4)], Some(1), 1, 1),
        ] {
            let (created, statements) = database
                .clone()
                .on(GROUPS, existing)
                .run(async |ctx| {
                    ForumService::create_group(ctx, new_group(requested)).await
                })
                .await;
            assert_eq!(created.unwrap(), group(GROUP_ID, 0));
            assert_eq!(statements.len(), statement_count);
            assert!(statements[statement_count - 1].contains(&format!(
                "VALUES (1, 60, 'Main', 'about', FALSE, {written}, TRUE)"
            )));
        }

        let create = async |ctx: &ServiceContext<'_>| {
            ForumService::create_group(ctx, new_group(None)).await
        };
        let (_, statements) = database.run(create).await;
        assert!(statements[0].contains(r#""forum_group"."site_id" = 1"#));
        assert!(statements[0].contains(r#""forum_group"."deleted_at" IS NULL"#));
        assert!(statements[0].contains(r#"ORDER BY "forum_group"."sort_index" DESC"#));
        assert_eq!(
            database.failures(create).await,
            [
                "failed to determine next forum group sort index in site ID 1",
                "failed to create forum group in site ID 1 by user ID 60",
            ],
        );
    }

    #[tokio::test]
    async fn new_categories_take_the_site_of_their_group() {
        let mut other_site = group(GROUP_ID, 0);
        other_site.site_id = 9;
        let database = TestDatabase::new().on(GROUPS, [other_site]).on(
            r#"INSERT INTO "forum_category""#,
            [category(CATEGORY_ID, GROUP_ID, 0)],
        );
        for (existing, requested, written, statement_count) in [
            (vec![], None, 0, 3),
            (vec![category(4, GROUP_ID, 7)], None, 8, 3),
            (vec![category(4, GROUP_ID, 7)], Some(2), 2, 2),
        ] {
            let (created, statements) = database
                .clone()
                .on(CATEGORIES, existing)
                .run(async |ctx| {
                    let input = new_category(requested, Some(10));
                    ForumService::create_category(ctx, input).await
                })
                .await;
            assert_eq!(created.unwrap().forum_category_id, CATEGORY_ID);
            assert_eq!(statements.len(), statement_count);
            assert!(statements[statement_count - 1].contains(&format!(
                "VALUES (3, 9, 60, 'General', 'talk', {written}, FALSE, 10, TRUE, 'wikidot')"
            )));
        }

        let create = async |ctx: &ServiceContext<'_>| {
            ForumService::create_category(ctx, new_category(None, None)).await
        };
        let (_, statements) = database.run(create).await;
        assert!(statements[1].contains(r#""forum_category"."forum_group_id" = 3"#));
        assert!(statements[1].contains(r#""forum_category"."deleted_at" IS NULL"#));
        assert!(statements[1].contains(r#"ORDER BY "forum_category"."sort_index" DESC"#));
        assert_eq!(
            database.failures(create).await,
            [
                "failed to get forum group ID 3 directly",
                "failed to determine next forum category sort index in group ID 3",
                "failed to create forum category in group ID 3 by user ID 60",
            ],
        );
        let (missing, statements) = TestDatabase::new().run(create).await;
        assert_eq!(
            missing.unwrap_err().error_type,
            ErrorType::ForumGroupNotFound
        );
        assert_eq!(statements.len(), 1);
    }

    #[tokio::test]
    async fn out_of_range_settings_are_rejected_before_anything_is_written() {
        let database = TestDatabase::new().on(GROUPS, [group(GROUP_ID, 0)]);
        let (error, statements) = database
            .run(async |ctx| {
                ForumService::create_group(ctx, new_group(Some(-1)))
                    .await
                    .unwrap_err()
            })
            .await;
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert_eq!(error.message, "group sort index cannot be negative, got -1");
        assert!(statements.is_empty());

        for (sort_index, max_nest_level, message) in [
            (-2, 0, "category sort index cannot be negative, got -2"),
            (
                0,
                -1,
                "forum max_nest_level must be between 0 and 10, got -1",
            ),
            (
                0,
                11,
                "forum max_nest_level must be between 0 and 10, got 11",
            ),
        ] {
            let input = new_category(Some(sort_index), Some(max_nest_level));
            let (error, statements) = database
                .run(async |ctx| {
                    ForumService::create_category(ctx, input).await.unwrap_err()
                })
                .await;
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert_eq!(error.message, message);
            assert_eq!(statements.len(), 1);
        }
    }

    #[tokio::test]
    async fn deleting_marks_only_existing_rows_with_who_and_when() {
        let database = TestDatabase::new()
            .on(GROUPS, [group(GROUP_ID, 0)])
            .on(r#"UPDATE "forum_group""#, [group(GROUP_ID, 0)])
            .on(CATEGORIES, [category(CATEGORY_ID, GROUP_ID, 0)])
            .on(
                r#"UPDATE "forum_category""#,
                [category(CATEGORY_ID, GROUP_ID, 0)],
            );
        let delete_group = async |ctx: &ServiceContext<'_>| {
            let input = DeleteForumGroup {
                forum_group_id: GROUP_ID,
                user_id: USER_ID,
            };
            ForumService::delete_group(ctx, input)
                .await
                .map(|group| group.forum_group_id)
        };
        let delete_category = async |ctx: &ServiceContext<'_>| {
            let input = DeleteForumCategory {
                forum_category_id: CATEGORY_ID,
                user_id: USER_ID,
            };
            ForumService::delete_category(ctx, input)
                .await
                .map(|category| category.forum_category_id)
        };

        let (deleted_id, statements) = database.run(delete_group).await;
        assert_eq!(deleted_id.unwrap(), GROUP_ID);
        assert_eq!(statements.len(), 2);
        assert!(statements[0].contains(r#""forum_group"."deleted_at" IS NULL"#));
        assert!(statements[1].contains(r#"SET "deleted_by" = 60, "deleted_at" = '"#));
        assert!(statements[1].contains(r#"WHERE "forum_group"."forum_group_id" = 3"#));
        assert_eq!(
            database.failures(delete_group).await,
            ["failed to delete forum group ID 3 by user ID 60"],
        );

        let (deleted_id, statements) = database.run(delete_category).await;
        assert_eq!(deleted_id.unwrap(), CATEGORY_ID);
        assert_eq!(statements.len(), 2);
        assert!(statements[0].contains(r#""forum_category"."deleted_at" IS NULL"#));
        assert!(statements[1].contains(r#"SET "deleted_by" = 60, "deleted_at" = '"#));
        assert!(
            statements[1].contains(r#"WHERE "forum_category"."forum_category_id" = 5"#)
        );
        assert_eq!(
            database.failures(delete_category).await,
            ["failed to delete forum category ID 5 by user ID 60"],
        );

        let empty = TestDatabase::new();
        let (missing_group, group_statements) = empty.run(delete_group).await;
        let (missing_category, category_statements) = empty.run(delete_category).await;
        assert!(missing_group.is_err() && missing_category.is_err());
        assert_eq!((group_statements.len(), category_statements.len()), (1, 1));
    }

    #[tokio::test]
    async fn category_lookups_hide_deleted_rows_unless_asked() {
        let database =
            TestDatabase::new().on(CATEGORIES, [category(CATEGORY_ID, GROUP_ID, 0)]);
        for include_deleted in [false, true] {
            let on_site = async |ctx: &ServiceContext<'_>| {
                let key = GetForumCategory {
                    site_id: SITE_ID,
                    forum_category_id: CATEGORY_ID,
                    include_deleted,
                };
                ForumService::get_category(ctx, key).await
            };
            let direct = async |ctx: &ServiceContext<'_>| {
                ForumService::get_category_direct(ctx, CATEGORY_ID, include_deleted).await
            };

            let (found, on_site_sql) = database.run(on_site).await;
            assert_eq!(found.unwrap().forum_category_id, CATEGORY_ID);
            let (found, direct_sql) = database.run(direct).await;
            assert_eq!(found.unwrap().forum_category_id, CATEGORY_ID);
            assert!(on_site_sql[0].contains(r#""forum_category"."site_id" = 1"#));
            assert!(!direct_sql[0].contains(r#""forum_category"."site_id" ="#));
            for sql in [&on_site_sql[0], &direct_sql[0]] {
                assert!(sql.contains(r#""forum_category"."forum_category_id" = 5"#));
                assert_eq!(sql.contains("IS NULL"), !include_deleted);
            }

            let missing = TestDatabase::new();
            for result in [missing.run(on_site).await.0, missing.run(direct).await.0] {
                let error = result.unwrap_err();
                assert_eq!(error.error_type, ErrorType::ForumCategoryNotFound);
                assert_eq!(error.message, "forum category does not exist");
            }
            assert_eq!(
                database.failures(on_site).await,
                ["failed to get forum category ID 5 in site ID 1"],
            );
            assert_eq!(
                database.failures(direct).await,
                ["failed to get forum category ID 5 directly"],
            );
        }
    }

    #[tokio::test]
    async fn structure_lists_categories_under_their_groups_in_display_order() {
        let database = TestDatabase::new()
            .on(GROUPS, [group(2, 0), group(1, 1), group(4, 2)])
            .on(
                CATEGORIES,
                [category(8, 1, 0), category(6, 2, 1), category(7, 1, 2)],
            );
        for restricted in [true, false] {
            let read = async |ctx: &ServiceContext<'_>| {
                let input = GetForumStructure {
                    site_id: SITE_ID,
                    include_deleted: !restricted,
                    visible_groups_only: restricted,
                };
                ForumService::get_structure(ctx, input).await
            };

            let (structure, statements) = database.run(read).await;
            let ids = structure
                .unwrap()
                .into_iter()
                .map(|ForumGroupStructure { group, categories }| {
                    let category_ids = categories.iter().map(|it| it.forum_category_id);
                    (group.forum_group_id, category_ids.collect::<Vec<_>>())
                })
                .collect::<Vec<_>>();
            assert_eq!(ids, [(2, vec![6]), (1, vec![8, 7]), (4, vec![])]);
            assert_eq!(statements.len(), 2);
            assert_eq!(
                statements[0].contains(r#""forum_group"."visible" = TRUE"#),
                restricted,
            );
            assert!(statements[0].contains(r#"ORDER BY "forum_group"."sort_index" ASC"#));
            assert!(
                statements[1]
                    .contains(r#""forum_category"."forum_group_id" IN (2, 1, 4)"#)
            );
            assert!(
                statements[1].contains(r#"ORDER BY "forum_category"."sort_index" ASC"#)
            );
            for sql in &statements {
                assert!(sql.contains(r#""site_id" = 1"#));
                assert_eq!(sql.contains(r#""deleted_at" IS NULL"#), restricted);
            }
            assert_eq!(
                database.failures(read).await,
                ["failed to get forum structure in site ID 1"],
            );

            let (structure, statements) = TestDatabase::new().run(read).await;
            assert!(structure.unwrap().is_empty());
            assert_eq!(statements.len(), 1);
        }
    }
}
