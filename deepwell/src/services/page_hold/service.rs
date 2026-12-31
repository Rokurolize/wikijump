use std::collections::HashMap;
use std::net::IpAddr;

use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    EntityTrait, QueryFilter, QueryOrder, Set, Statement, Value,
};
use time::format_description::well_known::Rfc3339;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::Model as PageModel;
use crate::models::page_hold::{self, Entity as PageHold, Model as PageHoldModel};
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::{PageService, ServiceContext};
use crate::types::Reference;
use crate::utils::now;

use super::structs::CreatePageHoldInput;

#[derive(Debug, Clone)]
pub struct PageHoldService;

impl PageHoldService {
    async fn active_hold_for_page<C>(
        txn: &C,
        page_id: i64,
    ) -> Result<Option<PageHoldModel>>
    where
        C: ConnectionTrait,
    {
        PageHold::find()
            .filter(
                Condition::all()
                    .add(page_hold::Column::PageId.eq(page_id))
                    .add(page_hold::Column::LiftedAt.is_null()),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load active hold for page ID {page_id}"),
                    ErrorType::Page,
                )
            })
    }

    pub(crate) async fn active_holds(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<HashMap<i64, PageHoldModel>> {
        let holds = PageHold::find()
            .filter(page_hold::Column::PageId.is_in(page_ids.iter().copied()))
            .filter(page_hold::Column::LiftedAt.is_null())
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load active holds for page IDs {page_ids:?}"),
                    ErrorType::Page,
                )
            })?;
        Ok(holds.into_iter().map(|hold| (hold.page_id, hold)).collect())
    }

    pub(crate) fn hold_active_error(hold: &PageHoldModel) -> Error {
        let created_at = hold
            .created_at
            .format(&Rfc3339)
            .unwrap_or_else(|_| hold.created_at.to_string());
        Error::new(
            format!(
                "page ID {} is held by user ID {} since {}: {}",
                hold.page_id, hold.user_id, created_at, hold.reason
            ),
            ErrorType::PageHoldActive {
                page_hold_id: hold.page_hold_id,
                user_id: hold.user_id,
                created_at,
                reason: hold.reason.clone(),
            },
        )
    }

    pub async fn require_not_held(ctx: &ServiceContext<'_>, page_id: i64) -> Result<()> {
        let txn = ctx.transaction();
        if let Some(hold) = Self::active_hold_for_page(txn, page_id).await? {
            return Err(Self::hold_active_error(&hold).into());
        }
        Ok(())
    }

    pub async fn require_not_held_for_page(
        ctx: &ServiceContext<'_>,
        page: &PageModel,
    ) -> Result<()> {
        Self::require_not_held(ctx, page.page_id).await
    }

    pub async fn get_active(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
    ) -> Result<Option<PageHoldModel>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to get active hold for page {page_ref:?}"),
                ErrorType::Page,
            )
        };
        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;
        Self::active_hold_for_page(txn, page_id)
            .await
            .or_raise(make_error)
    }

    pub async fn get_history(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
    ) -> Result<Vec<PageHoldModel>> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to get hold history for page {page_ref:?}"),
                ErrorType::Page,
            )
        };
        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;
        PageHold::find()
            .filter(page_hold::Column::PageId.eq(page_id))
            .order_by_desc(page_hold::Column::CreatedAt)
            .all(txn)
            .await
            .or_raise(make_error)
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        page_ref: Reference<'_>,
        input: CreatePageHoldInput,
    ) -> Result<PageHoldModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to create hold for page {page_ref:?}"),
                ErrorType::Page,
            )
        };

        let reason = input.reason.trim().to_string();
        if reason.is_empty() {
            return Err(Error::new(
                "hold reason must not be empty",
                ErrorType::BadRequest,
            )
            .into());
        }

        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;

        txn.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-page-hold:' || $1::TEXT, 0))",
            [Value::from(page_id)],
        ))
        .await
        .or_raise(make_error)?;

        if let Some(existing) = Self::active_hold_for_page(txn, page_id)
            .await
            .or_raise(make_error)?
        {
            return Err(Self::hold_active_error(&existing).into());
        }

        let hold = page_hold::ActiveModel {
            page_id: Set(page_id),
            site_id: Set(site_id),
            user_id: Set(user_id),
            reason: Set(reason),
            created_at: Set(now()),
            lifted_at: Set(None),
            lifted_by_user_id: Set(None),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::PageHoldCreate {
                user_id,
                site_id,
                page_id,
                page_hold_id: hold.page_hold_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(hold)
    }

    pub async fn lift(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        page_ref: Reference<'_>,
        ip_address: IpAddr,
    ) -> Result<PageHoldModel> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to lift hold for page {page_ref:?}"),
                ErrorType::Page,
            )
        };

        let page_id = PageService::get(ctx, site_id, page_ref.borrow())
            .await
            .or_raise(make_error)?
            .page_id;

        txn.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-page-hold:' || $1::TEXT, 0))",
            [Value::from(page_id)],
        ))
        .await
        .or_raise(make_error)?;

        let hold = Self::active_hold_for_page(txn, page_id)
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    format!("no active hold exists for page ID {page_id}"),
                    ErrorType::BadRequest,
                )
            })?;

        let lifted_at = now();
        let lifted = page_hold::ActiveModel {
            page_hold_id: Set(hold.page_hold_id),
            lifted_at: Set(Some(lifted_at)),
            lifted_by_user_id: Set(Some(user_id)),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PageHoldLift {
                user_id,
                site_id,
                page_id,
                page_hold_id: hold.page_hold_id,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(lifted)
    }
}

#[cfg(test)]
mod lifecycle_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{DbErr, MockDatabase, TransactionTrait};
    use time::OffsetDateTime;

    #[tokio::test]
    async fn active_holds_are_loaded_with_one_query() {
        let hold = |page_hold_id, page_id| PageHoldModel {
            page_hold_id,
            page_id,
            site_id: 1,
            user_id: 5,
            reason: "review".to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            lifted_at: None,
            lifted_by_user_id: None,
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[hold(1, 10), hold(2, 12)]])
            .append_query_errors([DbErr::Custom("hold query failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let holds = PageHoldService::active_holds(&ctx, &[10, 11, 12])
            .await
            .unwrap();
        assert_eq!(holds.len(), 2);
        assert_eq!(holds[&12].page_hold_id, 2);
        let error = PageHoldService::active_holds(&ctx, &[10])
            .await
            .expect_err("a failed hold query should be reported");
        assert_eq!(error.error_type, ErrorType::Page);
    }
}
