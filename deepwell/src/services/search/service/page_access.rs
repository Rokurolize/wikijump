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
use super::SearchService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::services::{PermissionService, RelationService, ServiceContext};
use crate::types::PageVisibilityPolicy;
use sea_orm::{
    ColumnTrait, Condition, DerivePartialModel, EntityTrait, QueryFilter, QueryOrder,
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

impl SearchService {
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
    use crate::models::{relation, role_permission};
    use crate::services::context::test_state::{
        sample_page, sample_site, state_with_database, state_with_redis_reply,
    };
    use crate::types::{Action, Permission, Resource};
    use sea_orm::{
        DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, TransactionTrait, Value,
    };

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
}
