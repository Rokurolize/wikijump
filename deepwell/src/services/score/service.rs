/*
 * services/score/service.rs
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

use super::impls::{MeanScorer, SumScorer};
use super::scorer::Scorer;
use super::structs::{ReportedPageScore, ScoreType, VoteMap, VoteType, VoteValue};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_vote::{self, Entity as PageVote};
use crate::services::ServiceContext;
use crate::services::settings::PageRatingType;
use crate::services::{PageService, SettingsService};
use ftml::data::ScoreValue;
use sea_orm::Statement;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseTransaction, EntityTrait,
    FromQueryResult, QueryFilter, QuerySelect,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::Ordering;
use time::{Duration, OffsetDateTime};

/// Compute the timestamp until which a page's score should remain hidden, if active.
pub fn score_hidden_until(
    page_created_at: OffsetDateTime,
    hide_duration_seconds: Option<i64>,
    now: OffsetDateTime,
) -> Option<OffsetDateTime> {
    let seconds = hide_duration_seconds.filter(|seconds| *seconds > 0)?;
    let hidden_until = page_created_at.checked_add(Duration::seconds(seconds))?;
    if now < hidden_until {
        Some(hidden_until)
    } else {
        None
    }
}

/// Evaluate whether a page's score should be suppressed or reported.
pub fn evaluate_score_visibility(
    page_created_at: OffsetDateTime,
    hide_duration_seconds: Option<i64>,
    now: OffsetDateTime,
    raw_score: ScoreValue,
) -> ReportedPageScore {
    if let Some(hidden_until) =
        score_hidden_until(page_created_at, hide_duration_seconds, now)
    {
        ReportedPageScore {
            score: None,
            score_hidden: true,
            score_hidden_until: Some(hidden_until),
        }
    } else {
        ReportedPageScore {
            score: Some(raw_score),
            score_hidden: false,
            score_hidden_until: None,
        }
    }
}

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub struct VoteExclusionPolicy {
    pub exclude_deleted_users: bool,
    pub exclude_banned_users: bool,
    pub exclude_departed_users: bool,
}

#[derive(Debug)]
pub struct ScoreService;

#[derive(Debug)]
enum ConfiguredScorer {
    Sum(SumScorer),
    Mean(MeanScorer),
}

impl ConfiguredScorer {
    fn new(rating_type: PageRatingType) -> Self {
        match rating_type {
            PageRatingType::Stars => Self::Mean(MeanScorer),
            PageRatingType::Plus | PageRatingType::PlusMinus => Self::Sum(SumScorer),
        }
    }

    fn vote_store_key(&self) -> &'static str {
        match self {
            Self::Sum(_) => "points",
            Self::Mean(_) => "stars",
        }
    }
}

impl Scorer for ConfiguredScorer {
    fn score_type(&self) -> ScoreType {
        match self {
            Self::Sum(scorer) => scorer.score_type(),
            Self::Mean(scorer) => scorer.score_type(),
        }
    }

    fn accepts_vote_type(&self, vote_type: VoteType) -> bool {
        match self {
            Self::Sum(scorer) => scorer.accepts_vote_type(vote_type),
            Self::Mean(scorer) => scorer.accepts_vote_type(vote_type),
        }
    }

    async fn score(
        &self,
        txn: &DatabaseTransaction,
        condition: Condition,
    ) -> Result<ScoreValue> {
        match self {
            Self::Sum(scorer) => scorer.score(txn, condition).await,
            Self::Mean(scorer) => scorer.score(txn, condition).await,
        }
    }
}

impl ScoreService {
    pub async fn scores_bulk(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<Vec<(i64, ScoreValue)>> {
        if page_ids.is_empty() {
            return Ok(Vec::new());
        }

        let score_types = Self::score_types(ctx, page_ids).await?;
        let of_type = |score_type| {
            page_ids
                .iter()
                .copied()
                .filter(|page_id| score_types.get(page_id) == Some(&score_type))
                .collect::<Vec<_>>()
        };
        let mean_page_ids = of_type(ScoreType::Mean);
        if mean_page_ids.is_empty() {
            return Self::sum_scores_bulk(ctx, page_ids).await;
        }
        let sum_page_ids = of_type(ScoreType::Sum);
        let mut scores = Self::mean_scores_bulk(ctx, &mean_page_ids).await?;
        if !sum_page_ids.is_empty() {
            scores.extend(Self::sum_scores_bulk(ctx, &sum_page_ids).await?);
        }
        Ok(page_ids
            .iter()
            .filter_map(|page_id| Some((*page_id, scores.get(page_id).copied()?)))
            .collect())
    }

    async fn mean_scores_bulk(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<HashMap<i64, ScoreValue>> {
        #[derive(FromQueryResult, Debug)]
        struct BulkMeanRow {
            page_id: i64,
            sum: Option<i64>,
            count: i64,
        }

        let txn = ctx.transaction();
        let exclusion_sql = Self::vote_exclusion_sql_predicate("vote", "site");
        let rows = BulkMeanRow::find_by_statement(Statement::from_sql_and_values(
            txn.get_database_backend(),
            format!(
                "SELECT page.page_id, SUM(vote.value) AS sum, COUNT(vote.value) AS count \
                 FROM page \
                 JOIN site ON site.site_id = page.site_id \
                 LEFT JOIN page_vote vote ON vote.page_id = page.page_id \
                   AND vote.rating_system = 'stars' \
                   AND vote.deleted_at IS NULL \
                   AND vote.disabled_at IS NULL \
                   AND {exclusion_sql} \
                 WHERE page.page_id = ANY($1) \
                 GROUP BY page.page_id",
            ),
            [page_ids.to_vec().into()],
        ))
        .all(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to evaluate mean page scores in bulk",
                ErrorType::PageVote,
            )
        })?;
        Ok(rows
            .into_iter()
            .map(|row| (row.page_id, MeanScorer::mean(row.sum, row.count)))
            .collect())
    }

    async fn sum_scores_bulk(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<Vec<(i64, ScoreValue)>> {
        #[derive(FromQueryResult, Debug)]
        struct BulkScoreRow {
            page_id: i64,
            initial_score: i64,
            imported_rating: Option<i64>,
            local_score: Option<i64>,
        }

        let txn = ctx.transaction();
        let values = page_ids
            .iter()
            .enumerate()
            .map(|(index, page_id)| format!("({}, {})", page_id, index))
            .collect::<Vec<_>>()
            .join(", ");
        let exclusion_sql = Self::vote_exclusion_sql_predicate("vote", "site");
        let statement = if Self::imported_rating_table_exists(ctx).await? {
            Statement::from_string(
                txn.get_database_backend(),
                format!(
                    "WITH input(page_id, ordinal) AS (VALUES {values}) \
                     SELECT input.page_id, site.initial_score, snapshot.imported_rating, COALESCE(SUM(vote.value), 0) AS local_score \
                     FROM input \
                     JOIN page ON page.page_id = input.page_id \
                     JOIN site ON site.site_id = page.site_id \
                     LEFT JOIN wikidot_page_snapshot snapshot ON snapshot.page_id = input.page_id \
                     LEFT JOIN page_vote vote ON vote.page_id = input.page_id \
                       AND vote.rating_system = 'points' \
                       AND vote.deleted_at IS NULL \
                       AND vote.disabled_at IS NULL \
                       AND (snapshot.imported_rating IS NULL OR vote.from_wikidot = false) \
                       AND {exclusion_sql} \
                     GROUP BY input.page_id, input.ordinal, site.initial_score, snapshot.imported_rating \
                     ORDER BY input.ordinal",
                ),
            )
        } else {
            Statement::from_string(
                txn.get_database_backend(),
                format!(
                    "WITH input(page_id, ordinal) AS (VALUES {values}) \
                     SELECT input.page_id, site.initial_score, NULL::BIGINT AS imported_rating, COALESCE(SUM(vote.value), 0) AS local_score \
                     FROM input \
                     JOIN page ON page.page_id = input.page_id \
                     JOIN site ON site.site_id = page.site_id \
                     LEFT JOIN page_vote vote ON vote.page_id = input.page_id \
                       AND vote.rating_system = 'points' \
                       AND vote.deleted_at IS NULL \
                       AND vote.disabled_at IS NULL \
                       AND {exclusion_sql} \
                     GROUP BY input.page_id, input.ordinal, site.initial_score \
                     ORDER BY input.ordinal",
                ),
            )
        };

        let rows = BulkScoreRow::find_by_statement(statement)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to evaluate page scores in bulk",
                    ErrorType::PageVote,
                )
            })?;
        let mut scores = Vec::with_capacity(rows.len());
        for BulkScoreRow {
            page_id,
            initial_score,
            imported_rating,
            local_score,
        } in rows
        {
            let local_score = ScoreValue::Integer(local_score.unwrap_or(0));
            let score = match imported_rating {
                Some(imported_rating) => {
                    Self::combine_imported_rating(imported_rating, local_score)?
                }
                None => local_score,
            };
            let score = Self::apply_initial_score(ScoreType::Sum, initial_score, score)?;
            scores.push((page_id, score));
        }
        Ok(scores)
    }

    pub async fn score(ctx: &ServiceContext<'_>, page_id: i64) -> Result<ScoreValue> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to evaluate score for page ID {}", page_id),
                ErrorType::PageVote,
            )
        };

        let (site_id, scorer, initial_score, exclusions) =
            Self::get_scorer_and_baseline(ctx, page_id)
                .await
                .or_raise(make_error)?;
        let imported_rating = if scorer.score_type() == ScoreType::Mean {
            None
        } else {
            Self::imported_rating(ctx, page_id)
                .await
                .or_raise(make_error)?
        };
        let condition = Self::build_condition(
            page_id,
            site_id,
            imported_rating.is_some(),
            scorer.vote_store_key(),
            exclusions,
        );
        let local_score = scorer.score(txn, condition).await.or_raise(make_error)?;

        let score = match imported_rating {
            Some(imported_rating) => {
                Self::combine_imported_rating(imported_rating, local_score)?
            }
            None => local_score,
        };
        Self::apply_initial_score(scorer.score_type(), initial_score, score)
    }

    /// Return the page's reported score, suppressing the numeric value as `None`
    /// (`null` in JSON) with `score_hidden = true` when the category's score-hiding
    /// window is still active.
    pub async fn reported_score(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<ReportedPageScore> {
        let make_error = || {
            Error::new(
                format!("failed to evaluate reported score for page ID {}", page_id),
                ErrorType::PageVote,
            )
        };
        let page = PageService::get_direct(ctx, page_id, true)
            .await
            .or_raise(make_error)?;
        let settings = SettingsService::get_page_rating_settings(
            ctx,
            page.site_id,
            page.page_category_id,
        )
        .await
        .or_raise(make_error)?;
        let now = OffsetDateTime::now_utc();
        if let Some(hidden_until) = score_hidden_until(
            page.created_at,
            settings.rating_hide_duration_seconds,
            now,
        ) {
            return Ok(ReportedPageScore {
                score: None,
                score_hidden: true,
                score_hidden_until: Some(hidden_until),
            });
        }
        let score = Self::score(ctx, page_id).await?;
        Ok(ReportedPageScore {
            score: Some(score),
            score_hidden: false,
            score_hidden_until: None,
        })
    }

    async fn get_scorer_and_baseline(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<(i64, ConfiguredScorer, i64, VoteExclusionPolicy)> {
        let page = PageService::get_direct(ctx, page_id, true).await?;
        let settings = SettingsService::get_page_rating_settings(
            ctx,
            page.site_id,
            page.page_category_id,
        )
        .await?;
        let scorer = ConfiguredScorer::new(settings.rating_type);
        let exclusions = VoteExclusionPolicy {
            exclude_deleted_users: settings.exclude_deleted_user_votes,
            exclude_banned_users: settings.exclude_banned_user_votes,
            exclude_departed_users: settings.exclude_departed_user_votes,
        };
        Ok((page.site_id, scorer, settings.initial_score, exclusions))
    }

    async fn score_types(
        ctx: &ServiceContext<'_>,
        page_ids: &[i64],
    ) -> Result<HashMap<i64, ScoreType>> {
        #[derive(FromQueryResult, Debug)]
        struct PageCategoryRow {
            page_id: i64,
            site_id: i64,
            page_category_id: i64,
        }

        let txn = ctx.transaction();
        let rows = PageCategoryRow::find_by_statement(Statement::from_sql_and_values(
            txn.get_database_backend(),
            "SELECT page_id, site_id, page_category_id FROM page WHERE page_id = ANY($1)",
            [page_ids.to_vec().into()],
        ))
        .all(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to load page categories for scoring",
                ErrorType::PageVote,
            )
        })?;

        let found = rows.iter().map(|row| row.page_id).collect::<BTreeSet<_>>();
        if let Some(&missing) = page_ids.iter().find(|page_id| !found.contains(page_id)) {
            PageService::get_direct(ctx, missing, true).await?;
        }

        let mut category_types = HashMap::new();
        let mut score_types = HashMap::with_capacity(rows.len());
        for row in rows {
            let category = (row.site_id, row.page_category_id);
            let score_type = match category_types.get(&category) {
                Some(&score_type) => score_type,
                None => {
                    let settings = SettingsService::get_page_rating_settings(
                        ctx, category.0, category.1,
                    )
                    .await?;
                    let score_type =
                        ConfiguredScorer::new(settings.rating_type).score_type();
                    category_types.insert(category, score_type);
                    score_type
                }
            };
            score_types.insert(row.page_id, score_type);
        }
        Ok(score_types)
    }

    pub(crate) async fn collect_votes(
        txn: &DatabaseTransaction,
        condition: Condition,
    ) -> Result<VoteMap> {
        #[derive(FromQueryResult, Debug)]
        struct VoteCountRow {
            value: VoteValue,
            count: u64,
        }

        let counts = PageVote::find()
            .column(page_vote::Column::Value)
            .column_as(page_vote::Column::Value.count(), "count")
            .filter(condition)
            .group_by(page_vote::Column::Value)
            .into_model::<VoteCountRow>()
            .all(txn)
            .await
            .or_raise(|| Error::new("failed to collect votes", ErrorType::PageVote))?;

        let mut map = VoteMap::new();

        for VoteCountRow { value, count } in counts {
            map.insert(value, count);
        }

        Ok(map)
    }

    pub(crate) async fn imported_rating(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Option<i64>> {
        #[derive(FromQueryResult, Debug)]
        struct ImportedRatingRow {
            imported_rating: i64,
        }

        let txn = ctx.transaction();
        if !Self::imported_rating_table_exists(ctx).await? {
            return Ok(None);
        }

        let statement = Statement::from_string(
            txn.get_database_backend(),
            format!(
                "SELECT imported_rating FROM wikidot_page_snapshot WHERE page_id = {}",
                page_id,
            ),
        );

        let row = ImportedRatingRow::find_by_statement(statement)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load imported page rating", ErrorType::PageVote)
            })?;

        Ok(row.map(|row| row.imported_rating))
    }

    async fn imported_rating_table_exists(ctx: &ServiceContext<'_>) -> Result<bool> {
        if ctx
            .state()
            .wikidot_page_snapshot_table_exists
            .load(Ordering::Relaxed)
        {
            return Ok(true);
        }

        #[derive(FromQueryResult, Debug)]
        struct TableExistsRow {
            exists: bool,
        }

        let txn = ctx.transaction();
        let table_exists_statement = Statement::from_string(
            txn.get_database_backend(),
            "SELECT to_regclass('wikidot_page_snapshot') IS NOT NULL AS exists",
        );
        let exists = TableExistsRow::find_by_statement(table_exists_statement)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check imported page rating table",
                    ErrorType::PageVote,
                )
            })?
            .map(|row| row.exists)
            .unwrap_or(false);
        if exists {
            ctx.state()
                .wikidot_page_snapshot_table_exists
                .store(true, Ordering::Relaxed);
        }
        Ok(exists)
    }

    fn combine_imported_rating(
        imported_rating: i64,
        local_score: ScoreValue,
    ) -> Result<ScoreValue> {
        match local_score {
            ScoreValue::Integer(value) => {
                let combined = imported_rating.checked_add(value).ok_or_else(|| {
                    Error::new(
                        "imported page rating overflowed while combining local votes",
                        ErrorType::PageVote,
                    )
                })?;
                Ok(ScoreValue::Integer(combined))
            }
            ScoreValue::Float(value) => {
                Ok(ScoreValue::Float(imported_rating as f64 + value))
            }
        }
    }

    pub fn apply_initial_score(
        score_type: ScoreType,
        initial_score: i64,
        score: ScoreValue,
    ) -> Result<ScoreValue> {
        if score_type == ScoreType::Mean || initial_score == 0 {
            return Ok(score);
        }

        match score {
            ScoreValue::Integer(value) => {
                let combined = initial_score.checked_add(value).ok_or_else(|| {
                    Error::new(
                        "site initial score baseline overflowed while combining votes",
                        ErrorType::PageVote,
                    )
                })?;
                Ok(ScoreValue::Integer(combined))
            }
            ScoreValue::Float(value) => {
                Ok(ScoreValue::Float(initial_score as f64 + value))
            }
        }
    }

    pub fn vote_exclusion_sql_predicate(vote_alias: &str, site_alias: &str) -> String {
        format!(
            "(NOT {site_alias}.exclude_deleted_user_votes OR NOT EXISTS (\
                SELECT 1 FROM \"user\" excluded_u \
                WHERE excluded_u.user_id = {vote_alias}.user_id \
                  AND excluded_u.deleted_at IS NOT NULL\
             )) \
             AND (NOT {site_alias}.exclude_banned_user_votes OR NOT EXISTS (\
                SELECT 1 FROM relation excluded_ban \
                WHERE excluded_ban.dest_type = 'site' \
                  AND excluded_ban.dest_id = {site_alias}.site_id \
                  AND excluded_ban.from_type = 'user' \
                  AND excluded_ban.from_id = {vote_alias}.user_id \
                  AND excluded_ban.relation_type IN ('ban', 'site-ban') \
                  AND excluded_ban.deleted_at IS NULL \
                  AND excluded_ban.overwritten_at IS NULL\
             )) \
             AND (NOT {site_alias}.exclude_departed_user_votes OR NOT (\
                EXISTS (\
                    SELECT 1 FROM relation departed_old \
                    WHERE departed_old.dest_type = 'site' \
                      AND departed_old.dest_id = {site_alias}.site_id \
                      AND departed_old.from_type = 'user' \
                      AND departed_old.from_id = {vote_alias}.user_id \
                      AND departed_old.relation_type IN ('member', 'site-member') \
                      AND departed_old.deleted_at IS NOT NULL\
                ) AND NOT EXISTS (\
                    SELECT 1 FROM relation departed_active \
                    WHERE departed_active.dest_type = 'site' \
                      AND departed_active.dest_id = {site_alias}.site_id \
                      AND departed_active.from_type = 'user' \
                      AND departed_active.from_id = {vote_alias}.user_id \
                      AND departed_active.relation_type IN ('member', 'site-member') \
                      AND departed_active.deleted_at IS NULL \
                      AND departed_active.overwritten_at IS NULL\
                )\
             ))"
        )
    }

    fn build_condition(
        page_id: i64,
        site_id: i64,
        local_votes_only: bool,
        rating_system: &str,
        exclusions: VoteExclusionPolicy,
    ) -> Condition {
        let mut condition = Condition::all()
            .add(page_vote::Column::PageId.eq(page_id))
            .add(page_vote::Column::RatingSystem.eq(rating_system))
            .add(page_vote::Column::DeletedAt.is_null())
            .add(page_vote::Column::DisabledAt.is_null());

        if local_votes_only {
            condition = condition.add(page_vote::Column::FromWikidot.eq(false));
        }

        if exclusions.exclude_deleted_users {
            condition = condition.add(Expr::cust(
                "NOT EXISTS (SELECT 1 FROM \"user\" excluded_u \
                 WHERE excluded_u.user_id = page_vote.user_id \
                   AND excluded_u.deleted_at IS NOT NULL)",
            ));
        }
        if exclusions.exclude_banned_users {
            condition = condition.add(Expr::cust_with_values(
                "NOT EXISTS (SELECT 1 FROM relation excluded_ban \
                 WHERE excluded_ban.dest_type = 'site' \
                   AND excluded_ban.dest_id = $1 \
                   AND excluded_ban.from_type = 'user' \
                   AND excluded_ban.from_id = page_vote.user_id \
                   AND excluded_ban.relation_type IN ('ban', 'site-ban') \
                   AND excluded_ban.deleted_at IS NULL \
                   AND excluded_ban.overwritten_at IS NULL)",
                [site_id],
            ));
        }
        if exclusions.exclude_departed_users {
            condition = condition.add(Expr::cust_with_values(
                "NOT (EXISTS (SELECT 1 FROM relation departed_old \
                 WHERE departed_old.dest_type = 'site' \
                   AND departed_old.dest_id = $1 \
                   AND departed_old.from_type = 'user' \
                   AND departed_old.from_id = page_vote.user_id \
                   AND departed_old.relation_type IN ('member', 'site-member') \
                   AND departed_old.deleted_at IS NOT NULL) \
                 AND NOT EXISTS (SELECT 1 FROM relation departed_active \
                 WHERE departed_active.dest_type = 'site' \
                   AND departed_active.dest_id = $2 \
                   AND departed_active.from_type = 'user' \
                   AND departed_active.from_id = page_vote.user_id \
                   AND departed_active.relation_type IN ('member', 'site-member') \
                   AND departed_active.deleted_at IS NULL \
                   AND departed_active.overwritten_at IS NULL))",
                [site_id, site_id],
            ));
        }

        condition
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::page_category;
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_site, state_with_database,
    };
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait, Value};
    use std::collections::BTreeMap;

    #[test]
    fn combines_imported_rating_with_local_scores() {
        assert_eq!(
            ScoreService::combine_imported_rating(10, ScoreValue::Integer(5),).unwrap(),
            ScoreValue::Integer(15),
        );
        assert_eq!(
            ScoreService::combine_imported_rating(10, ScoreValue::Float(2.5),).unwrap(),
            ScoreValue::Float(12.5),
        );
    }

    #[test]
    fn rejects_imported_rating_integer_overflow() {
        let error =
            ScoreService::combine_imported_rating(i64::MAX, ScoreValue::Integer(1))
                .unwrap_err();

        assert!(error.to_string().contains("overflowed"));
    }

    #[test]
    fn applies_initial_score_baseline_to_sum_scores_only() {
        assert_eq!(
            ScoreService::apply_initial_score(
                ScoreType::Sum,
                -10,
                ScoreValue::Integer(0)
            )
            .unwrap(),
            ScoreValue::Integer(-10),
        );
        assert_eq!(
            ScoreService::apply_initial_score(ScoreType::Sum, 5, ScoreValue::Integer(3))
                .unwrap(),
            ScoreValue::Integer(8),
        );
        assert_eq!(
            ScoreService::apply_initial_score(ScoreType::Sum, 0, ScoreValue::Integer(4))
                .unwrap(),
            ScoreValue::Integer(4),
        );
        assert_eq!(
            ScoreService::apply_initial_score(
                ScoreType::Mean,
                -10,
                ScoreValue::Float(4.5)
            )
            .unwrap(),
            ScoreValue::Float(4.5),
        );
    }

    #[test]
    fn rejects_initial_score_baseline_integer_overflow() {
        let error = ScoreService::apply_initial_score(
            ScoreType::Sum,
            i64::MAX,
            ScoreValue::Integer(1),
        )
        .unwrap_err();
        assert!(error.to_string().contains("overflowed"));
    }

    #[test]
    fn builds_vote_exclusion_sql_predicate_for_deleted_banned_and_departed_users() {
        let sql = ScoreService::vote_exclusion_sql_predicate("vote", "site");
        assert!(sql.contains("site.exclude_deleted_user_votes"));
        assert!(sql.contains("site.exclude_banned_user_votes"));
        assert!(sql.contains("site.exclude_departed_user_votes"));
        assert!(sql.contains("excluded_u.user_id = vote.user_id"));
        assert!(sql.contains("relation_type IN ('ban', 'site-ban')"));
        assert!(sql.contains("relation_type IN ('member', 'site-member')"));
    }

    #[test]
    fn build_condition_adds_exclusion_clauses_only_when_enabled() {
        use sea_orm::{DatabaseBackend, QueryTrait};

        let default_sql = PageVote::find()
            .filter(ScoreService::build_condition(
                10,
                1,
                false,
                "points",
                VoteExclusionPolicy::default(),
            ))
            .build(DatabaseBackend::Postgres)
            .to_string();
        assert!(!default_sql.contains("excluded_u"));
        assert!(!default_sql.contains("excluded_ban"));
        assert!(!default_sql.contains("departed_old"));

        let filtered_sql = PageVote::find()
            .filter(ScoreService::build_condition(
                10,
                1,
                false,
                "points",
                VoteExclusionPolicy {
                    exclude_deleted_users: true,
                    exclude_banned_users: true,
                    exclude_departed_users: true,
                },
            ))
            .build(DatabaseBackend::Postgres)
            .to_string();
        assert!(filtered_sql.contains("excluded_u"));
        assert!(filtered_sql.contains("excluded_ban"));
        assert!(filtered_sql.contains("departed_old"));
        assert!(filtered_sql.contains("departed_active"));
    }

    #[test]
    fn score_visibility_hides_during_window_and_reveals_after() {
        let created_at = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
        let during = created_at + Duration::seconds(1_800);
        let at_expiry = created_at + Duration::seconds(3_600);
        let after = created_at + Duration::seconds(7_200);

        let disabled =
            evaluate_score_visibility(created_at, None, during, ScoreValue::Integer(42));
        assert_eq!(disabled.score, Some(ScoreValue::Integer(42)));
        assert!(!disabled.score_hidden);
        assert_eq!(disabled.score_hidden_until, None);

        let zero = evaluate_score_visibility(
            created_at,
            Some(0),
            during,
            ScoreValue::Integer(42),
        );
        assert_eq!(zero.score, Some(ScoreValue::Integer(42)));
        assert!(!zero.score_hidden);

        let hidden = evaluate_score_visibility(
            created_at,
            Some(3_600),
            during,
            ScoreValue::Integer(42),
        );
        assert_eq!(hidden.score, None);
        assert!(hidden.score_hidden);
        assert_eq!(hidden.score_hidden_until, Some(at_expiry));

        let revealed_at_boundary = evaluate_score_visibility(
            created_at,
            Some(3_600),
            at_expiry,
            ScoreValue::Integer(42),
        );
        assert_eq!(revealed_at_boundary.score, Some(ScoreValue::Integer(42)));
        assert!(!revealed_at_boundary.score_hidden);
        assert_eq!(revealed_at_boundary.score_hidden_until, None);

        let revealed_after = evaluate_score_visibility(
            created_at,
            Some(3_600),
            after,
            ScoreValue::Integer(42),
        );
        assert_eq!(revealed_after.score, Some(ScoreValue::Integer(42)));
        assert!(!revealed_after.score_hidden);
    }

    fn page_row(page_id: i64, category_id: i64) -> BTreeMap<&'static str, Value> {
        BTreeMap::from([
            ("page_id", page_id.into()),
            ("site_id", 1_i64.into()),
            ("page_category_id", category_id.into()),
        ])
    }

    fn mean_row(
        page_id: i64,
        sum: Option<i64>,
        count: i64,
    ) -> BTreeMap<&'static str, Value> {
        BTreeMap::from([
            ("page_id", page_id.into()),
            ("sum", sum.into()),
            ("count", count.into()),
        ])
    }

    fn category(category_id: i64, rating_type: &str) -> page_category::Model {
        page_category::Model {
            category_id,
            rating_type: Some(rating_type.to_owned()),
            ..sample_category("_default")
        }
    }

    async fn scores_bulk(
        db: MockDatabase,
        page_ids: &[i64],
    ) -> (Result<Vec<(i64, ScoreValue)>>, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let scores = ScoreService::scores_bulk(&ctx, page_ids).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.contains("page_vote"))
            .collect();
        (scores, queries)
    }

    #[tokio::test]
    async fn star_pages_are_scored_with_one_vote_query() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page_row(12, 5), page_row(11, 5), page_row(13, 5)]])
            .append_query_results([[sample_site()]])
            .append_query_results([[category(5, "stars")]])
            .append_query_results([[mean_row(11, Some(9), 2), mean_row(12, None, 0)]]);
        let (scores, queries) = scores_bulk(db, &[12, 11, 13, 11]).await;
        assert_eq!(
            scores.unwrap(),
            [
                (12, ScoreValue::Float(0.0)),
                (11, ScoreValue::Float(4.5)),
                (11, ScoreValue::Float(4.5)),
            ]
        );
        assert_eq!(queries.len(), 1, "{queries:?}");
    }

    #[tokio::test]
    async fn mixed_categories_keep_the_requested_order() {
        let sum_row = BTreeMap::from([
            ("page_id", Value::from(12_i64)),
            ("initial_score", 3_i64.into()),
            ("imported_rating", None::<i64>.into()),
            ("local_score", Some(4_i64).into()),
        ]);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page_row(11, 5), page_row(12, 6)]])
            .append_query_results([[sample_site()]])
            .append_query_results([[category(5, "stars")]])
            .append_query_results([[category(6, "plus_minus")]])
            .append_query_results([[mean_row(11, Some(9), 2)]])
            .append_query_results([[BTreeMap::from([("exists", Value::from(false))])]])
            .append_query_results([[sum_row]]);
        let (scores, queries) = scores_bulk(db, &[12, 11]).await;
        assert_eq!(
            scores.unwrap(),
            [(12, ScoreValue::Integer(7)), (11, ScoreValue::Float(4.5))]
        );
        assert_eq!(queries.len(), 2, "{queries:?}");
    }

    #[tokio::test]
    async fn point_rated_pages_skip_the_star_query() {
        let sum_row = BTreeMap::from([
            ("page_id", Value::from(12_i64)),
            ("initial_score", 0_i64.into()),
            ("imported_rating", None::<i64>.into()),
            ("local_score", Some(4_i64).into()),
        ]);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page_row(12, 6)]])
            .append_query_results([[sample_site()]])
            .append_query_results([[category(6, "plus_minus")]])
            .append_query_results([[BTreeMap::from([("exists", Value::from(false))])]])
            .append_query_results([[sum_row]]);
        let (scores, queries) = scores_bulk(db, &[12]).await;
        assert_eq!(scores.unwrap(), [(12, ScoreValue::Integer(4))]);
        assert_eq!(queries.len(), 1, "{queries:?}");
    }

    #[tokio::test]
    async fn single_star_page_score_is_the_mean_vote() {
        let page = sample_page();
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page.clone()]])
            .append_query_results([[sample_site()]])
            .append_query_results([[category(page.page_category_id, "stars")]])
            .append_query_results([[mean_row(page.page_id, Some(9), 2)]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let score = ScoreService::score(&ctx, page.page_id).await.unwrap();
        assert_eq!(score, ScoreValue::Float(4.5));
    }

    #[tokio::test]
    async fn star_score_database_errors_are_reported() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page_row(11, 5)]])
            .append_query_results([[sample_site()]])
            .append_query_results([[category(5, "stars")]])
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let error = scores_bulk(db, &[11]).await.0.unwrap_err();
        assert!(error.to_string().contains("mean page scores in bulk"));
    }
}
