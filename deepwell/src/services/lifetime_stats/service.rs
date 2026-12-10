use super::structs::{GetLifetimeStatsInput, LifetimeStatKind, UserLifetimeStatsReport};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user_lifetime_stats::{
    Entity as UserLifetimeStats, Model as UserLifetimeStatsModel,
};
use crate::services::ServiceContext;
use sea_orm::{ConnectionTrait, DatabaseBackend, EntityTrait, Statement, Value};
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct LifetimeStatsService;

pub fn clamp_monotonic_delta(delta: i64) -> i64 {
    delta.max(0)
}

pub fn fold_stat_increments(
    increments: &[(LifetimeStatKind, i64)],
) -> BTreeMap<LifetimeStatKind, i64> {
    let mut folded = BTreeMap::new();
    for &(kind, delta) in increments {
        let clamped = clamp_monotonic_delta(delta);
        if clamped > 0 {
            let entry = folded.entry(kind).or_insert(0i64);
            *entry = entry.saturating_add(clamped);
        }
    }
    folded
}

impl From<UserLifetimeStatsModel> for UserLifetimeStatsReport {
    fn from(model: UserLifetimeStatsModel) -> Self {
        let total_votes_cast = model
            .votes_cast_up
            .saturating_add(model.votes_cast_down)
            .saturating_add(model.votes_cast_stars);
        Self {
            user_id: model.user_id,
            pages_created: model.pages_created,
            pages_deleted: model.pages_deleted,
            page_revisions: model.page_revisions,
            forum_posts_created: model.forum_posts_created,
            forum_posts_deleted: model.forum_posts_deleted,
            forum_post_revisions: model.forum_post_revisions,
            votes_cast_up: model.votes_cast_up,
            votes_cast_down: model.votes_cast_down,
            votes_cast_stars: model.votes_cast_stars,
            total_votes_cast,
            votes_removed: model.votes_removed,
            tags_added: model.tags_added,
            tags_removed: model.tags_removed,
            logins: model.logins,
            logouts: model.logouts,
            pages_viewed: model.pages_viewed,
            pms_sent: model.pms_sent,
            pms_received: model.pms_received,
            updated_at: Some(model.updated_at),
        }
    }
}

impl LifetimeStatsService {
    pub async fn increment(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        kind: LifetimeStatKind,
        delta: i64,
    ) -> Result<()> {
        let delta = clamp_monotonic_delta(delta);
        if delta == 0 || user_id <= 0 {
            return Ok(());
        }
        let col = kind.column_name();
        let sql = format!(
            "INSERT INTO user_lifetime_stats (user_id, {col}, updated_at) \
             VALUES ($1, $2, NOW()) \
             ON CONFLICT (user_id) DO UPDATE \
             SET {col} = user_lifetime_stats.{col} + EXCLUDED.{col}, updated_at = NOW()"
        );
        ctx.transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                sql,
                [Value::from(user_id), Value::from(delta)],
            ))
            .await
            .or_raise(|| {
                Error::new(
                    "failed to increment user lifetime statistic",
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(())
    }

    pub async fn increment_batch(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        increments: &[(LifetimeStatKind, i64)],
    ) -> Result<()> {
        let folded = fold_stat_increments(increments);
        for (kind, delta) in folded {
            Self::increment(ctx, user_id, kind, delta).await?;
        }
        Ok(())
    }

    pub async fn get_user_stats(
        ctx: &ServiceContext<'_>,
        input: GetLifetimeStatsInput,
    ) -> Result<UserLifetimeStatsReport> {
        let row = UserLifetimeStats::find_by_id(input.user_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load user lifetime statistics",
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(row
            .map(UserLifetimeStatsReport::from)
            .unwrap_or_else(|| UserLifetimeStatsReport::empty(input.user_id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    #[test]
    fn monotonic_deltas_reject_negatives_and_fold_duplicates() {
        assert_eq!(clamp_monotonic_delta(-5), 0);
        assert_eq!(clamp_monotonic_delta(0), 0);
        assert_eq!(clamp_monotonic_delta(7), 7);

        let folded = fold_stat_increments(&[
            (LifetimeStatKind::TagsAdded, 2),
            (LifetimeStatKind::TagsAdded, 3),
            (LifetimeStatKind::TagsRemoved, -1),
            (LifetimeStatKind::PagesCreated, 1),
        ]);
        assert_eq!(folded.get(&LifetimeStatKind::TagsAdded), Some(&5));
        assert_eq!(folded.get(&LifetimeStatKind::TagsRemoved), None);
        assert_eq!(folded.get(&LifetimeStatKind::PagesCreated), Some(&1));
    }

    #[test]
    fn report_computes_total_votes_cast_and_maps_all_columns() {
        let model = UserLifetimeStatsModel {
            user_id: 42,
            pages_created: 3,
            pages_deleted: 1,
            page_revisions: 15,
            forum_posts_created: 7,
            forum_posts_deleted: 2,
            forum_post_revisions: 9,
            votes_cast_up: 100,
            votes_cast_down: 25,
            votes_cast_stars: 10,
            votes_removed: 4,
            tags_added: 30,
            tags_removed: 5,
            logins: 50,
            logouts: 48,
            pages_viewed: 1200,
            pms_sent: 12,
            pms_received: 19,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        };
        let report = UserLifetimeStatsReport::from(model);
        assert_eq!(report.total_votes_cast, 135);
        assert_eq!(report.pages_viewed, 1200);
        assert_eq!(LifetimeStatKind::PmsReceived.column_name(), "pms_received");
        assert_eq!(
            LifetimeStatKind::ForumPostRevisions.column_name(),
            "forum_post_revisions"
        );
    }
}
