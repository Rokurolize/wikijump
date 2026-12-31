/*
 * services/search/service/page_access.rs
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
use super::{SearchService, push_value};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_category::{self, Entity as PageCategory};
use crate::models::relation::{self, Entity as Relation};
use crate::services::permission::PermissionTarget;
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::services::{PermissionService, RelationService, ServiceContext};
use crate::types::{Action, PageVisibilityPolicy, RelationObjectType, RelationType};
use sea_orm::{
    ColumnTrait, Condition, DerivePartialModel, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, QueryTrait, Value,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The pages a page-level restriction closes to one viewer.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ClosedPages {
    /// Pages the viewer may not open.
    pub hidden: Vec<i64>,
    /// Pages the viewer may open without reading their source.
    pub source_closed: Vec<i64>,
}

#[derive(DerivePartialModel, Debug)]
#[sea_orm(entity = "Page")]
struct RestrictedPage {
    page_id: i64,
    page_category_id: i64,
    slug: String,
    source_restricted: bool,
    visibility_policy: PageVisibilityPolicy,
}

/// The facts that decide a restricted page for a given viewer. The page ID is
/// set only where the page itself matters: `PageAuthor` applies to attributed
/// pages alone, and the reserved admin page has its own gate.
#[derive(Debug, PartialEq, Eq, Hash)]
struct AccessGroup {
    page_id: Option<i64>,
    page_category_id: i64,
    source_restricted: bool,
    visibility_policy: PageVisibilityPolicy,
}

fn policy_restricts_view() -> Condition {
    Condition::all().add(page::Column::VisibilityPolicy.is_not_in([
        PageVisibilityPolicy::Default,
        PageVisibilityPolicy::Unlisted,
    ]))
}

impl ClosedPages {
    pub async fn on_site(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        site_id: i64,
    ) -> Result<Self> {
        let restricted = Condition::any()
            .add(page::Column::SourceRestricted.eq(true))
            .add(policy_restricts_view());
        Self::load(
            ctx,
            viewer_user_id,
            Condition::all()
                .add(page::Column::SiteId.eq(site_id))
                .add(page::Column::DeletedAt.is_null())
                .add(restricted),
        )
        .await
    }

    async fn load(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        condition: Condition,
    ) -> Result<Self> {
        let make_error =
            || Error::new("failed to check page restrictions", ErrorType::Permission);
        let txn = ctx.transaction();

        let restricted = Page::find()
            .filter(condition)
            .order_by_asc(page::Column::PageId)
            .into_partial_model::<RestrictedPage>()
            .all(txn)
            .await
            .or_raise(make_error)?;
        let mut closed = Self::default();
        if restricted.is_empty() {
            return Ok(closed);
        }

        let attributed = match viewer_user_id {
            Some(user_id) => {
                let page_ids =
                    restricted.iter().map(|row| row.page_id).collect::<Vec<_>>();
                RelationService::filter_attributed_page_ids(ctx, user_id, &page_ids)
                    .await
                    .or_raise(make_error)?
            }
            None => BTreeSet::new(),
        };
        let mut groups: HashMap<AccessGroup, Vec<i64>> = HashMap::new();
        for row in restricted {
            let decided_alone = attributed.contains(&row.page_id)
                || PermissionService::slug_targets_reserved_admin_page(&row.slug);
            groups
                .entry(AccessGroup {
                    page_id: decided_alone.then_some(row.page_id),
                    page_category_id: row.page_category_id,
                    source_restricted: row.source_restricted,
                    visibility_policy: row.visibility_policy,
                })
                .or_default()
                .push(row.page_id);
        }

        let mut members_by_representative = groups
            .into_values()
            .map(|page_ids| (page_ids[0], page_ids))
            .collect::<BTreeMap<_, _>>();
        let representatives = Page::find()
            .filter(page::Column::PageId.is_in(members_by_representative.keys().copied()))
            .all(txn)
            .await
            .or_raise(make_error)?;
        for page in representatives {
            let page_ids = members_by_representative
                .remove(&page.page_id)
                .unwrap_or_default();
            if !PermissionService::check_user_can_view_page(ctx, viewer_user_id, &page)
                .await
                .or_raise(make_error)?
            {
                closed.hidden.extend(page_ids);
            } else if !PermissionService::check_user_can_view_page_source(
                ctx,
                viewer_user_id,
                &page,
            )
            .await
            .or_raise(make_error)?
            {
                closed.source_closed.extend(page_ids);
            }
        }
        closed
            .hidden
            .extend(members_by_representative.into_values().flatten());
        Ok(closed)
    }
}

/// The pages of a site one viewer may open, for queries that summarize pages
/// instead of returning them.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::services) struct OpenPages {
    /// Pages left out whatever their category.
    hidden_pages: Vec<i64>,
    /// Categories the viewer may not view.
    closed_categories: Vec<i64>,
    /// Pages of a closed category the viewer may open through an attribution.
    attributed_pages: Vec<i64>,
    /// Whether the viewer may open the reserved admin page.
    admin_page_open: bool,
}

impl OpenPages {
    pub(super) async fn on_site(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        site_id: i64,
        hidden_pages: Vec<i64>,
    ) -> Result<Self> {
        let make_error =
            || Error::new("failed to check category access", ErrorType::Permission);

        let category_ids = PageCategory::find()
            .select_only()
            .column(page_category::Column::CategoryId)
            .filter(page_category::Column::SiteId.eq(site_id))
            .order_by_asc(page_category::Column::CategoryId)
            .into_tuple::<i64>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let decisions = PermissionService::batch_check_page_view_without_page_roles(
            ctx,
            viewer_user_id,
            site_id,
            &category_ids.iter().copied().map(Some).collect::<Vec<_>>(),
            &mut BTreeMap::new(),
        )
        .await
        .or_raise(make_error)?;
        let closed_categories = category_ids
            .into_iter()
            .zip(decisions)
            .filter_map(|(category_id, can_view)| (!can_view).then_some(category_id))
            .collect::<Vec<_>>();
        let attributed_pages = match viewer_user_id {
            Some(user_id) if !closed_categories.is_empty() => {
                Self::attributed_pages(ctx, user_id, site_id, &closed_categories)
                    .await
                    .or_raise(make_error)?
            }
            _ => Vec::new(),
        };
        let admin_page_open =
            PermissionService::check_user_can_access_admin(ctx, viewer_user_id, site_id)
                .await
                .or_raise(make_error)?;

        Ok(Self {
            hidden_pages,
            closed_categories,
            attributed_pages,
            admin_page_open,
        })
    }

    /// The pages of `closed_categories` that `PageAuthor` opens to the user. The
    /// role grants the same permissions on every attributed page of a category,
    /// so one page decides for the others.
    async fn attributed_pages(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: i64,
        closed_categories: &[i64],
    ) -> Result<Vec<i64>> {
        let make_error = || {
            Error::new(
                "failed to load attributed pages in closed categories",
                ErrorType::PageAttributionRelation,
            )
        };
        let attributed_page_ids = Relation::find()
            .select_only()
            .column(relation::Column::DestId)
            .filter(relation::Column::RelationType.eq(RelationType::PageAttribution))
            .filter(relation::Column::DestType.eq(RelationObjectType::Page))
            .filter(relation::Column::FromType.eq(RelationObjectType::User))
            .filter(relation::Column::FromId.eq(user_id))
            .filter(relation::Column::OverwrittenAt.is_null())
            .filter(relation::Column::DeletedAt.is_null())
            .into_query();
        let rows = Page::find()
            .select_only()
            .column(page::Column::PageCategoryId)
            .column(page::Column::PageId)
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::DeletedAt.is_null())
            .filter(page::Column::PageCategoryId.is_in(closed_categories.iter().copied()))
            .filter(page::Column::PageId.in_subquery(attributed_page_ids))
            .order_by_asc(page::Column::PageId)
            .into_tuple::<(i64, i64)>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut pages_by_category: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for (category_id, page_id) in rows {
            pages_by_category
                .entry(category_id)
                .or_default()
                .push(page_id);
        }
        let mut open = Vec::new();
        for (category_id, page_ids) in pages_by_category {
            if PermissionService::can_user_as(
                ctx,
                Some(user_id),
                Some(site_id),
                Action::View,
                PermissionTarget::Page {
                    page_id: page_ids[0],
                    category_id,
                },
            )
            .await
            .or_raise(make_error)?
            {
                open.extend(page_ids);
            }
        }
        Ok(open)
    }

    /// A SQL condition that holds for the open pages of a `page` row aliased `p`.
    pub fn page_condition(&self, values: &mut Vec<Value>) -> String {
        let hidden = push_value(values, self.hidden_pages.clone().into());
        let categories = self.closed_categories_parameter(values);
        let attributed = push_value(values, self.attributed_pages.clone().into());
        let admin = push_value(values, self.admin_page_open.into());
        format!(
            "(p.page_id <> ALL({hidden}::BIGINT[]) \
             AND (p.page_category_id <> ALL({categories}::BIGINT[]) \
             OR p.page_id = ANY({attributed}::BIGINT[])) \
             AND ({admin}::BOOLEAN OR p.slug <> '_admin'))"
        )
    }

    pub fn closed_categories_parameter(&self, values: &mut Vec<Value>) -> String {
        push_value(values, self.closed_categories.clone().into())
    }
}

impl SearchService {
    pub(in crate::services) async fn open_pages(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        site_id: i64,
    ) -> Result<OpenPages> {
        let closed = ClosedPages::on_site(ctx, viewer_user_id, site_id).await?;
        OpenPages::on_site(ctx, viewer_user_id, site_id, closed.hidden).await
    }

    /// [`view_decisions_for_scanned_pages`], less the pages whose visibility policy
    /// excludes the viewer.
    pub(in crate::services) async fn page_view_decisions(
        ctx: &ServiceContext<'_>,
        viewer_user_id: Option<i64>,
        pages: &[ViewablePageRef],
    ) -> Result<Vec<bool>> {
        let mut decisions = view_decisions_for_scanned_pages(
            ctx,
            viewer_user_id,
            pages,
            &mut BTreeMap::new(),
        )
        .await?;

        let viewable_ids = pages
            .iter()
            .zip(&decisions)
            .filter(|(_, can_view)| **can_view)
            .map(|(page, _)| page.page_id)
            .collect::<Vec<_>>();
        if viewable_ids.is_empty() {
            return Ok(decisions);
        }

        let hidden = ClosedPages::load(
            ctx,
            viewer_user_id,
            policy_restricts_view().add(page::Column::PageId.is_in(viewable_ids)),
        )
        .await?
        .hidden
        .into_iter()
        .collect::<HashSet<_>>();
        for (page, can_view) in pages.iter().zip(&mut decisions) {
            *can_view &= !hidden.contains(&page.page_id);
        }
        Ok(decisions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{role, role_permission};
    use crate::services::context::test_state::{
        sample_page, sample_site, state_with_database, state_with_redis_reply,
    };
    use crate::types::{Action, Permission, Resource};
    use sea_orm::{
        DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, TransactionTrait, Value,
    };
    use time::OffsetDateTime;

    const SITE_ID: i64 = 1;
    const VIEW_IS_CACHED_AS_ALLOWED: &[u8] = b"$1\r\n1\r\n";

    fn restricted(
        page_id: i64,
        slug: &str,
        source_restricted: bool,
        visibility_policy: PageVisibilityPolicy,
    ) -> page::Model {
        page::Model {
            page_id,
            slug: slug.to_owned(),
            source_restricted,
            visibility_policy,
            ..sample_page()
        }
    }

    fn row(page: &page::Model) -> MockRow {
        BTreeMap::from([
            ("page_id", Value::from(page.page_id)),
            ("page_category_id", Value::from(page.page_category_id)),
            ("slug", Value::from(page.slug.clone())),
            ("source_restricted", Value::from(page.source_restricted)),
            ("visibility_policy", Value::from(page.visibility_policy)),
        ])
        .into_mock_row()
    }

    async fn closed_to(
        db: MockDatabase,
        viewer_user_id: Option<i64>,
        permission: Permission<'static>,
    ) -> Result<ClosedPages> {
        let database = db.into_connection();
        let state =
            state_with_redis_reply(database.clone(), VIEW_IS_CACHED_AS_ALLOWED).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_user_permissions_without_page_roles(
            viewer_user_id,
            SITE_ID,
            &HashSet::from([permission]),
        );
        ClosedPages::on_site(&ctx, viewer_user_id, SITE_ID).await
    }

    const VIEW_PAGES: Permission<'static> = Permission {
        resource_type: Resource::Page,
        resource_category: None,
        action: Action::View,
    };

    #[tokio::test]
    async fn pages_with_the_same_restriction_share_one_decision() {
        let pages = [
            restricted(1, "vault", true, PageVisibilityPolicy::Default),
            restricted(2, "staff", false, PageVisibilityPolicy::StaffOnly),
            restricted(3, "vault-annex", true, PageVisibilityPolicy::Default),
            restricted(4, "staff-annex", false, PageVisibilityPolicy::StaffOnly),
        ];
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([pages.iter().map(row).collect::<Vec<_>>()])
            .append_query_results([[pages[0].clone(), pages[1].clone()]])
            .append_query_results([[sample_site()], [sample_site()]])
            .append_query_results([Vec::<role_permission::Model>::new()])
            .append_query_results([[sample_site()]]);

        assert_eq!(
            closed_to(db, None, VIEW_PAGES).await.unwrap(),
            ClosedPages {
                hidden: vec![2, 4],
                source_closed: vec![1, 3],
            },
        );
    }

    #[tokio::test]
    async fn the_admin_page_is_open_to_a_site_editor() {
        let admin = restricted(1, "_admin", true, PageVisibilityPolicy::Default);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[row(&admin)]])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([[admin]])
            .append_query_results([[sample_site()], [sample_site()]]);

        let edit_site = Permission {
            resource_type: Resource::Site,
            resource_category: None,
            action: Action::Edit,
        };
        assert_eq!(
            closed_to(db, Some(7), edit_site).await.unwrap(),
            ClosedPages::default(),
        );
    }

    #[tokio::test]
    async fn pages_already_closed_need_no_policy_lookup() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_allows_view(None, SITE_ID, false);

        let page = ViewablePageRef {
            page_id: 1,
            site_id: SITE_ID,
            page_category_id: Some(5),
            slug: Some("vault".to_owned()),
        };
        let decisions = SearchService::page_view_decisions(&ctx, None, &[page])
            .await
            .unwrap();
        assert_eq!(decisions, [false]);
    }

    #[tokio::test]
    async fn failed_lookups_name_the_step() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let error = closed_to(db, None, VIEW_PAGES).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to check page restrictions")
        );
    }

    async fn open_to(
        db: MockDatabase,
        viewer_user_id: Option<i64>,
        permissions: &[Permission<'static>],
    ) -> Result<OpenPages> {
        let database = db.into_connection();
        let state =
            state_with_redis_reply(database.clone(), VIEW_IS_CACHED_AS_ALLOWED).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_allows_view(viewer_user_id, SITE_ID, true);
        ctx.cache_user_permissions_without_page_roles(
            viewer_user_id,
            SITE_ID,
            &permissions.iter().cloned().collect(),
        );
        OpenPages::on_site(&ctx, viewer_user_id, SITE_ID, vec![90]).await
    }

    fn scoped_to(category_id: i64) -> role_permission::Model {
        role_permission::Model {
            permission_id: 1,
            role_id: 11,
            site_id: SITE_ID,
            resource_type: Resource::Page,
            resource_category_id: Some(category_id),
            action: Action::View,
        }
    }

    fn category_ids(ids: &[i64]) -> Vec<MockRow> {
        ids.iter()
            .map(|id| BTreeMap::from([("category_id", Value::from(*id))]).into_mock_row())
            .collect()
    }

    #[tokio::test]
    async fn a_category_scoped_to_another_role_is_closed() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([category_ids(&[5, 6])])
            .append_query_results([[scoped_to(6)]])
            .append_query_results([[sample_site()]]);
        let open = open_to(db, None, &[VIEW_PAGES]).await.unwrap();
        assert_eq!(open.hidden_pages, [90]);
        assert_eq!(open.closed_categories, [6]);
        assert!(open.attributed_pages.is_empty());

        let mut values = vec![Value::from(SITE_ID)];
        let condition = open.page_condition(&mut values);
        assert!(condition.contains("p.page_category_id <> ALL($3::BIGINT[])"));
        assert_eq!(values.len(), 5);
        assert_eq!(values[2], Value::from(vec![6_i64]));
    }

    /// The answers that give the viewer one role holding `grants`.
    fn answer_role(
        db: MockDatabase,
        grants: Vec<role_permission::Model>,
    ) -> MockDatabase {
        let role = role::Model {
            role_id: 11,
            site_id: SITE_ID,
            parent_role_id: None,
            name: "reader".to_owned(),
            description: String::new(),
            is_virtual: false,
            from_wikidot: false,
            require_mfa: false,
            revision: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        };
        db.append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([vec![role], Vec::new()])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([grants])
    }

    #[tokio::test]
    async fn one_attributed_page_decides_for_its_closed_category() {
        let attributed =
            [(6_i64, 60_i64), (6, 61), (7, 70)].map(|(category_id, page_id)| {
                BTreeMap::from([
                    ("page_category_id", Value::from(category_id)),
                    ("page_id", Value::from(page_id)),
                ])
                .into_mock_row()
            });
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([category_ids(&[5, 6, 7])])
            .append_query_results([[scoped_to(6), scoped_to(7)]])
            .append_query_results([attributed]);
        let db =
            answer_role(db, vec![scoped_to(6)]).append_query_results([[sample_site()]]);
        let db = answer_role(db, Vec::new()).append_query_results([[sample_site()]]);
        let open = open_to(db, Some(7), &[VIEW_PAGES]).await.unwrap();
        assert_eq!(open.closed_categories, [6, 7]);
        assert_eq!(open.attributed_pages, [60, 61]);
    }

    #[tokio::test]
    async fn failed_category_lookups_name_the_step() {
        let offline = || DbErr::Custom("offline".to_owned());
        let db = MockDatabase::new(DbBackend::Postgres).append_query_errors([offline()]);
        let error = open_to(db, None, &[VIEW_PAGES]).await.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to check category access")
        );

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([category_ids(&[6])])
            .append_query_results([[scoped_to(6)]])
            .append_query_errors([offline()]);
        let error = open_to(db, Some(7), &[VIEW_PAGES]).await.unwrap_err();
        assert!(
            format!("{error:?}")
                .contains("failed to load attributed pages in closed categories")
        );
    }
}
