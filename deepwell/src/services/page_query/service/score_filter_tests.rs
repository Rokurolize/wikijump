use super::{
    MAX_CACHED_SCORE_FILTER_PAGE_IDS, MAX_CORRELATED_SCORE_CANDIDATES,
    MAX_TOTAL_CACHED_SCORE_FILTER_PAGE_IDS, PageQueryScoreFilterCache,
    PageQueryScoreFilterSession, ScoreFilterCacheKey, ScoreFilterCacheLookup,
    ScoreFilterMembership, ScoreFilterPlan, bounded_score_page_ids,
    score_filter_plan_from_probe, score_membership_condition,
    score_membership_polarity_order, score_selector_condition, score_selectors_condition,
};
use crate::models::page;
use crate::services::page_query::{ComparisonOperation, ScoreSelector};
use crate::services::score::ScoreValue;
use sea_orm::{
    DatabaseBackend, EntityTrait, ExprTrait, QueryFilter, QueryOrder, QueryTrait, Value,
};
use sea_query::{SimpleExpr, func::Func};

#[test]
fn broad_score_filter_aggregates_site_votes_once() {
    let selector = ScoreSelector {
        score: ScoreValue::Integer(90),
        comparison: ComparisonOperation::Equal,
    };
    let statement = page::Entity::find()
        .filter(score_selector_condition(
            &selector,
            ScoreFilterPlan::SiteWide { site_id: 6_000_006 },
        ))
        .build(DatabaseBackend::Postgres);

    assert!(
        statement
            .sql
            .contains("page.page_id IN (SELECT filtered_score.page_id")
    );
    assert!(statement.sql.contains("WHERE scored_page.site_id = $1"));
    assert_eq!(statement.sql.matches("FROM page_vote vote_page").count(), 1);
    assert!(statement.sql.contains(
        "AVG(vote_page.value) FILTER (WHERE vote_page.rating_system = 'stars')"
    ));
    assert!(statement.sql.contains(
        "SUM(vote_page.value) FILTER (WHERE vote_page.rating_system = 'points')"
    ));
    assert!(statement.sql.contains("GROUP BY vote_page.page_id"));
    assert!(!statement.sql.contains("GROUP BY scored_page.page_id"));
    assert!(statement.sql.contains(
        "WHERE filtered_score.effective_score >= $2 AND filtered_score.effective_score <= $3"
    ));
    assert!(
        !statement
            .sql
            .contains("WHERE snapshot.page_id = page.page_id")
    );
}

#[test]
fn score_filter_preserves_integer_and_float_bind_types() {
    const SITE_ID: i64 = 6_000_006;
    const INTEGER_THRESHOLD: i64 = 9_007_199_254_740_993;

    for (plan, expected_values) in [
        (
            ScoreFilterPlan::CandidateCorrelated,
            vec![
                Value::BigInt(Some(INTEGER_THRESHOLD)),
                Value::BigInt(Some(INTEGER_THRESHOLD)),
            ],
        ),
        (
            ScoreFilterPlan::SiteWide { site_id: SITE_ID },
            vec![
                Value::BigInt(Some(SITE_ID)),
                Value::BigInt(Some(INTEGER_THRESHOLD)),
                Value::BigInt(Some(INTEGER_THRESHOLD)),
            ],
        ),
    ] {
        let selector = ScoreSelector {
            score: ScoreValue::Integer(INTEGER_THRESHOLD),
            comparison: ComparisonOperation::Equal,
        };
        let statement = page::Entity::find()
            .filter(score_selector_condition(&selector, plan))
            .build(DatabaseBackend::Postgres);

        assert_eq!(statement.values.unwrap().0, expected_values);
    }

    for (plan, expected_values) in [
        (
            ScoreFilterPlan::CandidateCorrelated,
            vec![Value::Double(Some(1.5)), Value::Double(Some(1.5))],
        ),
        (
            ScoreFilterPlan::SiteWide { site_id: SITE_ID },
            vec![
                Value::BigInt(Some(SITE_ID)),
                Value::Double(Some(1.5)),
                Value::Double(Some(1.5)),
            ],
        ),
    ] {
        let selector = ScoreSelector {
            score: ScoreValue::Float(1.5),
            comparison: ComparisonOperation::Equal,
        };
        let statement = page::Entity::find()
            .filter(score_selector_condition(&selector, plan))
            .build(DatabaseBackend::Postgres);

        assert_eq!(statement.values.unwrap().0, expected_values);
    }
}

#[test]
fn score_filter_plan_uses_capped_probe_boundary() {
    for observed_candidates in [0, 78, 171, 183, MAX_CORRELATED_SCORE_CANDIDATES] {
        assert_eq!(
            score_filter_plan_from_probe(6_000_006, observed_candidates),
            ScoreFilterPlan::CandidateCorrelated,
        );
    }

    for observed_candidates in [MAX_CORRELATED_SCORE_CANDIDATES + 1, 20_492, 24_436] {
        assert_eq!(
            score_filter_plan_from_probe(6_000_006, observed_candidates),
            ScoreFilterPlan::SiteWide { site_id: 6_000_006 },
        );
    }
}

#[test]
fn selectively_prefiltered_score_filter_correlates_to_candidate() {
    let selector = ScoreSelector {
        score: ScoreValue::Integer(-4),
        comparison: ComparisonOperation::GreaterOrEqualThan,
    };
    let statement = page::Entity::find()
        .filter(score_selector_condition(
            &selector,
            ScoreFilterPlan::CandidateCorrelated,
        ))
        .build(DatabaseBackend::Postgres);

    assert!(statement.sql.contains("EXISTS (SELECT 1 FROM (SELECT"));
    assert!(
        statement
            .sql
            .contains("WHERE scored_page.page_id = page.page_id")
    );
    assert!(
        statement
            .sql
            .contains("WHERE filtered_score.effective_score >= $1")
    );
    assert!(!statement.sql.contains("WHERE scored_page.site_id = $1"));
}

#[test]
fn repeated_score_selectors_share_one_aggregate_and_preserve_bind_order() {
    const SITE_ID: i64 = 6_000_006;
    let selectors = [
        ScoreSelector {
            score: ScoreValue::Integer(-4),
            comparison: ComparisonOperation::GreaterOrEqualThan,
        },
        ScoreSelector {
            score: ScoreValue::Float(1.5),
            comparison: ComparisonOperation::LessThan,
        },
    ];

    for (plan, expected_values, expected_conditions) in [
        (
            ScoreFilterPlan::CandidateCorrelated,
            vec![Value::BigInt(Some(-4)), Value::Double(Some(1.5))],
            "filtered_score.effective_score >= $1 AND filtered_score.effective_score < $2",
        ),
        (
            ScoreFilterPlan::SiteWide { site_id: SITE_ID },
            vec![
                Value::BigInt(Some(SITE_ID)),
                Value::BigInt(Some(-4)),
                Value::Double(Some(1.5)),
            ],
            "filtered_score.effective_score >= $2 AND filtered_score.effective_score < $3",
        ),
    ] {
        let statement = page::Entity::find()
            .filter(score_selectors_condition(&selectors, plan))
            .build(DatabaseBackend::Postgres);

        let vote_alias = if matches!(plan, ScoreFilterPlan::SiteWide { .. }) {
            "vote_page"
        } else {
            "score_vote"
        };
        let expected_sum_count = if matches!(plan, ScoreFilterPlan::SiteWide { .. }) {
            2
        } else {
            1
        };
        assert_eq!(
            statement
                .sql
                .matches(&format!("SUM({vote_alias}.value)"))
                .count(),
            expected_sum_count
        );
        assert_eq!(
            statement
                .sql
                .matches(&format!("AVG({vote_alias}.value)"))
                .count(),
            1
        );
        assert_eq!(statement.sql.matches("FROM page scored_page").count(), 1);
        assert!(
            statement.sql.contains(expected_conditions),
            "{}",
            statement.sql
        );
        assert_eq!(statement.values.unwrap().0, expected_values);
    }
}

#[test]
fn repeated_site_wide_score_key_materializes_once() {
    let selectors = [ScoreSelector {
        score: ScoreValue::Integer(30),
        comparison: ComparisonOperation::LessOrEqualThan,
    }];
    let key = ScoreFilterCacheKey::new(6_000_006, &selectors);
    let mut cache = PageQueryScoreFilterCache::default();

    assert_eq!(cache.touch(&key, true), ScoreFilterCacheLookup::FirstUse);
    assert_eq!(
        cache.touch(&key, true),
        ScoreFilterCacheLookup::RepeatedUnmaterialized,
    );
    cache.insert(key.clone(), ScoreFilterMembership::Included(vec![11, 22]));
    assert_eq!(
        cache.touch(&key, true),
        ScoreFilterCacheLookup::Materialized(ScoreFilterMembership::Included(vec![
            11, 22
        ]),),
    );
    assert_eq!(
        cache.touch(&key, true),
        ScoreFilterCacheLookup::Materialized(ScoreFilterMembership::Included(vec![
            11, 22
        ]),),
    );
}

#[test]
fn score_filter_session_counts_batches_as_one_logical_use() {
    let selectors = [ScoreSelector {
        score: ScoreValue::Integer(-10),
        comparison: ComparisonOperation::GreaterOrEqualThan,
    }];
    let key = ScoreFilterCacheKey::new(6_000_006, &selectors);
    let mut cache = PageQueryScoreFilterCache::default();
    let mut first_module = PageQueryScoreFilterSession::default();

    assert!(first_module.register_use(&key));
    assert_eq!(cache.touch(&key, true), ScoreFilterCacheLookup::FirstUse);
    assert!(!first_module.register_use(&key));
    assert_eq!(cache.touch(&key, false), ScoreFilterCacheLookup::FirstUse);

    let mut second_module = PageQueryScoreFilterSession::default();
    assert!(second_module.register_use(&key));
    assert_eq!(
        cache.touch(&key, true),
        ScoreFilterCacheLookup::RepeatedUnmaterialized,
    );
}

#[test]
fn score_cache_separates_sites_comparisons_and_numeric_types() {
    let integer = [ScoreSelector {
        score: ScoreValue::Integer(30),
        comparison: ComparisonOperation::LessOrEqualThan,
    }];
    let float = [ScoreSelector {
        score: ScoreValue::Float(30.0),
        comparison: ComparisonOperation::LessOrEqualThan,
    }];
    let strict = [ScoreSelector {
        score: ScoreValue::Integer(30),
        comparison: ComparisonOperation::LessThan,
    }];
    let mut cache = PageQueryScoreFilterCache::default();

    for key in [
        ScoreFilterCacheKey::new(1, &integer),
        ScoreFilterCacheKey::new(2, &integer),
        ScoreFilterCacheKey::new(1, &float),
        ScoreFilterCacheKey::new(1, &strict),
    ] {
        assert_eq!(cache.touch(&key, true), ScoreFilterCacheLookup::FirstUse);
    }
}

#[test]
fn cached_score_memberships_use_one_typed_array_predicate() {
    for (membership, operator, page_ids) in [
        (
            ScoreFilterMembership::Included(Vec::<i64>::new()),
            "= ANY",
            Vec::<i64>::new(),
        ),
        (
            ScoreFilterMembership::Included(vec![11, 22]),
            "= ANY",
            vec![11_i64, 22],
        ),
        (
            ScoreFilterMembership::Excluded(Vec::<i64>::new()),
            "!= ALL",
            Vec::<i64>::new(),
        ),
        (
            ScoreFilterMembership::Excluded(vec![11, 22]),
            "!= ALL",
            vec![11_i64, 22],
        ),
    ] {
        let statement = page::Entity::find()
            .filter(score_membership_condition(membership))
            .build(DatabaseBackend::Postgres);

        assert!(
            statement
                .sql
                .contains(&format!("\"page\".\"page_id\" {operator}($1)")),
            "{}",
            statement.sql,
        );
        assert_eq!(statement.values.unwrap().0, vec![Value::from(page_ids)]);
        assert!(!statement.sql.contains("random"));
    }
}

#[test]
fn score_membership_prefers_the_side_containing_fewer_zero_scores() {
    let broad = [ScoreSelector {
        score: ScoreValue::Integer(-10),
        comparison: ComparisonOperation::GreaterOrEqualThan,
    }];
    let narrow = [ScoreSelector {
        score: ScoreValue::Integer(10),
        comparison: ComparisonOperation::GreaterThan,
    }];
    let bounded_range = [
        ScoreSelector {
            score: ScoreValue::Float(-0.5),
            comparison: ComparisonOperation::GreaterThan,
        },
        ScoreSelector {
            score: ScoreValue::Float(0.5),
            comparison: ComparisonOperation::LessThan,
        },
    ];

    assert_eq!(score_membership_polarity_order(&broad), [true, false]);
    assert_eq!(score_membership_polarity_order(&narrow), [false, true]);
    assert_eq!(
        score_membership_polarity_order(&bounded_range),
        [true, false],
    );
}

#[test]
fn excluded_score_membership_negates_the_complete_selector_conjunction() {
    let selectors = [
        ScoreSelector {
            score: ScoreValue::Integer(-10),
            comparison: ComparisonOperation::GreaterOrEqualThan,
        },
        ScoreSelector {
            score: ScoreValue::Integer(30),
            comparison: ComparisonOperation::LessOrEqualThan,
        },
    ];
    let statement = page::Entity::find()
        .filter(
            score_selectors_condition(
                &selectors,
                ScoreFilterPlan::SiteWide { site_id: 6_000_006 },
            )
            .not(),
        )
        .build(DatabaseBackend::Postgres);

    assert!(
        statement.sql.contains("NOT (page.page_id IN"),
        "{}",
        statement.sql,
    );
    assert!(
        statement
            .sql
            .contains("effective_score >= $2 AND filtered_score.effective_score <= $3")
    );
    assert_eq!(
        statement.values.unwrap().0,
        vec![
            Value::BigInt(Some(6_000_006)),
            Value::BigInt(Some(-10)),
            Value::BigInt(Some(30))
        ],
    );
}

#[test]
fn materialized_score_ids_are_available_before_probe_without_state_updates() {
    let selectors = [ScoreSelector {
        score: ScoreValue::Integer(-10),
        comparison: ComparisonOperation::GreaterOrEqualThan,
    }];
    let key = ScoreFilterCacheKey::new(6_000_006, &selectors);
    let mut cache = PageQueryScoreFilterCache::default();
    let session = PageQueryScoreFilterSession::default();

    assert_eq!(cache.materialized_membership(&key), None);
    assert_eq!(cache.touch(&key, true), ScoreFilterCacheLookup::FirstUse);
    assert_eq!(cache.materialized_membership(&key), None);
    assert_eq!(
        cache.touch(&key, true),
        ScoreFilterCacheLookup::RepeatedUnmaterialized,
    );
    assert_eq!(cache.materialized_membership(&key), None);
    cache.insert(key.clone(), ScoreFilterMembership::Excluded(vec![11, 22]));
    let seen_before = cache.seen.clone();

    let membership = cache
        .materialized_membership(&key)
        .expect("materialized membership should bypass the candidate probe");
    let statement = page::Entity::find()
        .filter(score_membership_condition(membership))
        .build(DatabaseBackend::Postgres);

    assert!(statement.sql.contains("\"page\".\"page_id\" != ALL($1)"));
    assert_eq!(
        statement.values.unwrap().0,
        vec![Value::from(vec![11_i64, 22])]
    );
    assert_eq!(cache.seen, seen_before);
    assert!(session.seen.is_empty());
}

#[test]
fn cached_score_ids_do_not_replace_independent_random_ordering() {
    let statement = page::Entity::find()
        .filter(score_membership_condition(ScoreFilterMembership::Included(
            vec![11, 22],
        )))
        .order_by_desc(SimpleExpr::FunctionCall(Func::random()))
        .build(DatabaseBackend::Postgres);

    assert!(statement.sql.contains("\"page\".\"page_id\" = ANY($1)"));
    assert!(statement.sql.contains("ORDER BY RANDOM() DESC"));
}

#[test]
fn correlated_score_plan_remains_outside_the_site_wide_cache() {
    let cache = PageQueryScoreFilterCache::default();
    assert_eq!(
        score_filter_plan_from_probe(6_000_006, MAX_CORRELATED_SCORE_CANDIDATES),
        ScoreFilterPlan::CandidateCorrelated,
    );
    assert!(cache.seen.is_empty());
    assert!(cache.memberships.is_empty());
}

#[test]
fn score_cache_id_limit_accepts_boundary_and_rejects_limit_plus_one() {
    let boundary = vec![0; MAX_CACHED_SCORE_FILTER_PAGE_IDS];
    assert_eq!(
        bounded_score_page_ids(boundary).map(|page_ids| page_ids.len()),
        Some(MAX_CACHED_SCORE_FILTER_PAGE_IDS),
    );
    assert!(
        bounded_score_page_ids(vec![0; MAX_CACHED_SCORE_FILTER_PAGE_IDS + 1]).is_none()
    );
}

#[test]
fn score_cache_total_id_limit_marks_new_keys_uncacheable() {
    let first_selectors = [ScoreSelector {
        score: ScoreValue::Integer(30),
        comparison: ComparisonOperation::LessOrEqualThan,
    }];
    let second_selectors = [ScoreSelector {
        score: ScoreValue::Integer(31),
        comparison: ComparisonOperation::LessOrEqualThan,
    }];
    let first_key = ScoreFilterCacheKey::new(6_000_006, &first_selectors);
    let second_key = ScoreFilterCacheKey::new(6_000_006, &second_selectors);
    let mut cache = PageQueryScoreFilterCache::default();

    cache.insert(
        first_key.clone(),
        ScoreFilterMembership::Included(vec![1; MAX_CACHED_SCORE_FILTER_PAGE_IDS]),
    );
    cache.insert(
        second_key.clone(),
        ScoreFilterMembership::Included(vec![2; MAX_CACHED_SCORE_FILTER_PAGE_IDS]),
    );
    let overflow_selectors = [ScoreSelector {
        score: ScoreValue::Integer(32),
        comparison: ComparisonOperation::LessOrEqualThan,
    }];
    let overflow_key = ScoreFilterCacheKey::new(6_000_006, &overflow_selectors);
    cache.insert(
        overflow_key.clone(),
        ScoreFilterMembership::Included(vec![3]),
    );

    assert_eq!(
        cache.cached_page_ids,
        MAX_TOTAL_CACHED_SCORE_FILTER_PAGE_IDS
    );
    assert!(cache.memberships.contains_key(&first_key));
    assert!(cache.memberships.contains_key(&second_key));
    assert_eq!(
        cache.touch(&overflow_key, true),
        ScoreFilterCacheLookup::Uncacheable
    );
    assert_eq!(cache.materialized_membership(&overflow_key), None);
}

#[test]
fn uncacheable_score_key_stays_on_the_site_wide_fallback() {
    let selectors = [ScoreSelector {
        score: ScoreValue::Integer(30),
        comparison: ComparisonOperation::LessOrEqualThan,
    }];
    let key = ScoreFilterCacheKey::new(6_000_006, &selectors);
    let mut cache = PageQueryScoreFilterCache::default();

    assert_eq!(cache.touch(&key, true), ScoreFilterCacheLookup::FirstUse);
    assert_eq!(
        cache.touch(&key, true),
        ScoreFilterCacheLookup::RepeatedUnmaterialized,
    );
    cache.insert(key.clone(), ScoreFilterMembership::Included(vec![11, 22]));
    cache.mark_uncacheable(key.clone());
    assert_eq!(cache.touch(&key, true), ScoreFilterCacheLookup::Uncacheable);
    assert_eq!(cache.touch(&key, true), ScoreFilterCacheLookup::Uncacheable);
    assert_eq!(cache.materialized_membership(&key), None);
    assert!(cache.memberships.is_empty());
}

#[test]
fn equality_score_selector_uses_inclusive_bounds_in_both_plans() {
    let selector = ScoreSelector {
        score: ScoreValue::Integer(0),
        comparison: ComparisonOperation::Equal,
    };
    for (plan, expected_condition, expected_values) in [
        (
            ScoreFilterPlan::CandidateCorrelated,
            "WHERE filtered_score.effective_score >= $1 AND filtered_score.effective_score <= $2",
            vec![Value::BigInt(Some(0)), Value::BigInt(Some(0))],
        ),
        (
            ScoreFilterPlan::SiteWide { site_id: 6_000_005 },
            "WHERE filtered_score.effective_score >= $2 AND filtered_score.effective_score <= $3",
            vec![
                Value::BigInt(Some(6_000_005)),
                Value::BigInt(Some(0)),
                Value::BigInt(Some(0)),
            ],
        ),
    ] {
        let statement = page::Entity::find()
            .filter(score_selector_condition(&selector, plan))
            .build(DatabaseBackend::Postgres);

        assert!(
            statement.sql.contains(expected_condition),
            "{}",
            statement.sql,
        );
        assert_eq!(statement.values.unwrap().0, expected_values);
    }
}

#[test]
fn non_equality_score_operators_are_unchanged() {
    for (comparison, operator) in [
        (ComparisonOperation::GreaterThan, ">"),
        (ComparisonOperation::LessThan, "<"),
        (ComparisonOperation::GreaterOrEqualThan, ">="),
        (ComparisonOperation::LessOrEqualThan, "<="),
        (ComparisonOperation::NotEqual, "!="),
    ] {
        let selector = ScoreSelector {
            score: ScoreValue::Integer(0),
            comparison,
        };
        let statement = page::Entity::find()
            .filter(score_selector_condition(
                &selector,
                ScoreFilterPlan::CandidateCorrelated,
            ))
            .build(DatabaseBackend::Postgres);

        assert!(
            statement.sql.contains(&format!(
                "WHERE filtered_score.effective_score {operator} $1"
            )),
            "{}",
            statement.sql,
        );
    }
}

#[test]
fn equality_rewrite_keeps_the_same_matched_scores() {
    let scores = [i64::MIN, -1_000, -1, 0, 1, 1_000, i64::MAX];
    for target in [i64::MIN, -1, 0, 1, i64::MAX] {
        let equality: Vec<i64> = scores
            .iter()
            .copied()
            .filter(|score| *score == target)
            .collect();
        let bounds: Vec<i64> = scores
            .iter()
            .copied()
            .filter(|score| target <= *score && *score <= target)
            .collect();
        assert_eq!(equality, bounds, "target {target}");
    }
}
