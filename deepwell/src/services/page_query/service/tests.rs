use super::{
    apply_sql_ordering, category_local_wikidot_name_patterns, date_span_bounds,
    excluded_tags_condition, list_pages_deferred_ordering,
    needs_effective_revision_projection, nestloop_guard_applies,
    order_by_candidate_revision_count, project_effective_revision_count,
    wikidot_name_condition, wikidot_name_pattern,
};
use crate::error::prelude::Result;
use crate::models::page;
use crate::services::ServiceContext;
use crate::services::context::test_state::state_with_database;
use crate::services::page_query::{
    AuthorSelector, CategoriesSelector, ComparisonOperation, DateSelector,
    DateTimeResolution, FoundPageFields, IncludedCategories, OrderBySelector,
    OrderProperty, PageParentSelector, PageQuery, PageQueryResultEnvelope,
    PageQueryService, PageTypeSelector, PaginationSelector, ScoreSelector, TagCondition,
};
use crate::services::score::ScoreValue;
use sea_orm::{
    ColumnTrait, DatabaseBackend, EntityTrait, MockDatabase, MockExecResult, QueryFilter,
    QueryTrait, TransactionTrait, Value,
};
use std::borrow::Cow;
use std::cmp::Ordering;

fn ordering_page(page_id: i64, slug: &str) -> page::Model {
    page::Model {
        page_id,
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        from_wikidot: true,
        site_id: 1,
        latest_revision_id: None,
        page_category_id: 1,
        slug: slug.to_owned(),
        discussion_thread_id: None,
        layout: None,
        theme_kind: String::from("inherit"),
        theme_builtin_id: None,
        theme_external_url: None,
        theme_custom_css: None,
        rating_disabled: false,
        source_restricted: false,
        history_restricted: false,
        visibility_policy: crate::types::PageVisibilityPolicy::Default,
        license: None,
        license_other: None,
        bot_access: None,
        base_theme_page_id: None,
        source_revision_count: None,
        history_import_mode: String::from("none"),
        watchers_imported_at: None,
        max_source_length_override: None,
    }
}

#[test]
fn deferred_score_ties_follow_page_identity_in_the_requested_direction() {
    let older = ordering_page(20, "z-last-by-slug");
    let newer = ordering_page(10, "a-first-by-slug");

    assert_eq!(
        list_pages_deferred_ordering(Ordering::Equal, true, 100, 200, &older, &newer,),
        Ordering::Less,
    );
    assert_eq!(
        list_pages_deferred_ordering(Ordering::Equal, false, 100, 200, &older, &newer,),
        Ordering::Greater,
    );
}

#[test]
fn revision_ordering_keeps_internal_count_out_of_unrequested_public_field() {
    let fields = FoundPageFields::default();
    let order = OrderBySelector {
        property: OrderProperty::Revisions,
        ascending: false,
    };

    assert!(needs_effective_revision_projection(&fields, &order));
    assert_eq!(project_effective_revision_count(&fields, Some(53)), None,);

    let requested = FoundPageFields {
        revision_count: true,
        ..FoundPageFields::default()
    };
    assert_eq!(
        project_effective_revision_count(&requested, Some(53)),
        Some(53),
    );
}

#[test]
fn wikidot_name_patterns_keep_the_trailing_prefix_wildcard_and_escape_literals() {
    assert_eq!(wikidot_name_pattern("scp-%"), "scp-%");
    assert_eq!(wikidot_name_pattern("scp-*"), "scp-%");
    assert_eq!(
        wikidot_name_pattern("fragment:site-69-footage-%"),
        "fragment:site-69-footage-%"
    );
    assert_eq!(wikidot_name_pattern("%"), "%");
    assert_eq!(wikidot_name_pattern("fragment:part%"), "fragment:part%");
    assert_eq!(
        wikidot_name_pattern("fragment:literal%part"),
        "fragment:literal\\%part"
    );
    assert_eq!(wikidot_name_pattern("literal_name"), "literal\\_name");
    assert_eq!(wikidot_name_pattern("image-block"), "image-block");
}

#[test]
fn author_selectors_scope_first_revisions_to_the_queried_site() {
    use crate::services::page_query::AuthorSelector;

    let sql = |author| {
        page::Entity::find()
            .filter(
                super::author_condition(author, 6000000).expect("an author condition"),
            )
            .build(DatabaseBackend::Postgres)
            .sql
    };
    let user_ids = [7, 11];
    let any = sql(AuthorSelector::Any {
        user_ids: &user_ids,
        wikidot_snapshot_names: &[],
    });
    let not_any = sql(AuthorSelector::NotAny {
        user_ids: &user_ids,
        wikidot_snapshot_names: &[],
    });

    for (sql, operator) in [
        (&any, "page.page_id IN ("),
        (&not_any, "page.page_id NOT IN ("),
    ] {
        assert!(sql.contains(operator), "{sql}");
        assert!(!sql.contains("DISTINCT ON (pr.page_id)"), "{sql}");
        assert!(sql.contains("first_author.revision_number = 0"), "{sql}");
        assert!(sql.contains("first_author.revision_number <> 0"), "{sql}");
        assert!(sql.contains("first_author.user_id IN ($1, $2)"), "{sql}");
        assert!(sql.contains("first_author.site_id = 6000000"), "{sql}");
        assert!(sql.contains("NOT EXISTS"), "{sql}");
        assert!(
            sql.contains("earlier_author.page_id = first_author.page_id"),
            "{sql}"
        );
        assert!(!sql.contains("pr.page_id = page.page_id"), "{sql}");
    }

    let snapshot_names = [std::borrow::Cow::Owned("example-author".to_owned())];
    let combined = sql(AuthorSelector::Any {
        user_ids: &user_ids,
        wikidot_snapshot_names: &snapshot_names,
    });
    assert!(!any.contains("ANY(ARRAY("), "{any}");
    assert!(
        combined.contains("page.page_id = ANY(ARRAY(SELECT first_author.page_id"),
        "{combined}"
    );
    assert!(combined.contains(" UNION ALL "), "{combined}");
    assert!(
        combined.contains("snapshot.page_id FROM wikidot_page_snapshot snapshot"),
        "{combined}"
    );
}

#[test]
fn wildcard_free_names_use_the_slug_index_and_wildcards_keep_ilike() {
    let sql = |name: &str| {
        page::Entity::find()
            .filter(wikidot_name_condition(&wikidot_name_pattern(name)))
            .build(DatabaseBackend::Postgres)
    };

    let literal = sql("Component:Literal_Name");
    assert!(
        literal.sql.contains(r#""page"."slug" = LOWER($1)"#),
        "{}",
        literal.sql
    );
    assert!(!literal.sql.contains("ILIKE"), "{}", literal.sql);
    assert_eq!(
        literal.values.unwrap().0,
        vec![Value::from("Component:Literal_Name".to_owned())],
    );

    for name in ["scp-%", "fragment:site-69-footage-%"] {
        let pattern = sql(name);
        assert!(
            pattern.sql.contains(r#""page"."slug" ILIKE $1"#),
            "{name}: {}",
            pattern.sql
        );
        assert_eq!(
            pattern.values.unwrap().0,
            vec![Value::from(wikidot_name_pattern(name))],
            "{name}",
        );
    }

    let literal_slug = sql("image-block");
    assert!(
        literal_slug.sql.contains(r#""page"."slug" = LOWER($1)"#),
        "{}",
        literal_slug.sql
    );
    assert!(!literal_slug.sql.contains("ILIKE"), "{}", literal_slug.sql);
}

#[test]
fn explicit_categories_project_short_names_to_stored_full_slugs() {
    let categories = vec![Cow::Borrowed("component"), Cow::Borrowed("_default")];
    assert_eq!(
        category_local_wikidot_name_patterns(
            IncludedCategories::List(&categories),
            "image-block",
        ),
        Some(vec![
            "component:image-block".to_owned(),
            "image-block".to_owned(),
        ]),
    );
    assert_eq!(
        category_local_wikidot_name_patterns(
            IncludedCategories::List(&categories),
            "image%",
        ),
        Some(vec!["component:image%".to_owned(), "image%".to_owned(),]),
    );
    assert_eq!(
        category_local_wikidot_name_patterns(
            IncludedCategories::List(&categories),
            "component:image-block",
        ),
        None,
    );
    assert_eq!(
        category_local_wikidot_name_patterns(IncludedCategories::All, "image-block",),
        None,
    );
}

#[test]
fn month_date_spans_use_calendar_boundaries() {
    let timestamp = time::Date::from_calendar_date(2026, time::Month::June, 17)
        .unwrap()
        .with_time(time::Time::from_hms(12, 34, 56).unwrap())
        .assume_utc();
    let (start, end) = date_span_bounds(timestamp, DateTimeResolution::Month);
    let end = end.expect("ordinary month should have a representable upper bound");

    assert_eq!(
        start.date(),
        time::Date::from_calendar_date(2026, time::Month::June, 1).unwrap(),
    );
    assert_eq!(
        end.date(),
        time::Date::from_calendar_date(2026, time::Month::July, 1).unwrap(),
    );
    assert_eq!(start.time(), time::Time::MIDNIGHT);
    assert_eq!(end.time(), time::Time::MIDNIGHT);
}

#[test]
fn maximum_year_date_spans_use_an_open_upper_bound() {
    let timestamp = time::Date::MAX
        .with_time(time::Time::from_hms(23, 59, 59).unwrap())
        .assume_utc();

    for resolution in [
        DateTimeResolution::Second,
        DateTimeResolution::Day,
        DateTimeResolution::Month,
        DateTimeResolution::Year,
    ] {
        let (_, end) = date_span_bounds(timestamp, resolution);
        assert_eq!(end, None, "resolution {resolution:?}");
    }

    let equal = page::Entity::find()
        .filter(super::date_selector_condition(
            page::Column::CreatedAt,
            crate::services::page_query::DateSelector::Span {
                timestamp,
                resolution: DateTimeResolution::Year,
                comparison: ComparisonOperation::Equal,
            },
        ))
        .build(DatabaseBackend::Postgres);
    assert!(equal.sql.contains("\"created_at\" >="), "{}", equal.sql);
    assert!(!equal.sql.contains("\"created_at\" <"), "{}", equal.sql);

    let greater = page::Entity::find()
        .filter(super::date_selector_condition(
            page::Column::CreatedAt,
            crate::services::page_query::DateSelector::Span {
                timestamp,
                resolution: DateTimeResolution::Year,
                comparison: ComparisonOperation::GreaterThan,
            },
        ))
        .build(DatabaseBackend::Postgres);
    assert!(greater.sql.contains("FALSE"), "{}", greater.sql);
}

#[test]
fn updated_at_ordering_uses_creation_time_for_never_edited_pages() {
    // LISTPAGES-DEEP D1: order="updated_at" must rank a never-edited page
    // by its created_at. page.updated_at is NULL for such pages, and a
    // bare DESC sort would place every NULL first (NULLS FIRST), ahead of
    // a page whose latest revision is genuinely the newest.
    for (ascending, direction) in [(false, "DESC"), (true, "ASC")] {
        let order = OrderBySelector {
            property: OrderProperty::UpdatedAt,
            ascending,
        };
        let sql = apply_sql_ordering(page::Entity::find(), &order, false, 6000402)
            .build(DatabaseBackend::Postgres)
            .sql;
        assert!(
            sql.contains(&format!(
                "COALESCE(page.updated_at, page.created_at) {direction}"
            )),
            "{sql}",
        );
    }
}

#[test]
fn comments_order_uses_one_grouped_count_join() {
    let order = OrderBySelector {
        property: OrderProperty::Comments,
        ascending: false,
    };
    let sql = apply_sql_ordering(page::Entity::find(), &order, false, 6000402)
        .build(DatabaseBackend::Postgres)
        .sql;
    assert_eq!(sql.matches("\"forum_post\"").count(), 1, "{sql}");
    assert_eq!(sql.matches("\"forum_thread\"").count(), 1, "{sql}");
    assert!(sql.contains("GROUP BY"), "{sql}");
    assert!(
        sql.contains("COALESCE(page_query_comment_count.comment_count, 0) DESC"),
        "{sql}",
    );
}

#[test]
fn score_order_keeps_deferred_tie_break_ordering_in_sql() {
    for (ascending, direction) in [(false, "DESC"), (true, "ASC")] {
        let order = OrderBySelector {
            property: OrderProperty::Score,
            ascending,
        };
        let sql = apply_sql_ordering(page::Entity::find(), &order, false, 6000402)
            .build(DatabaseBackend::Postgres)
            .sql;
        assert!(
            sql.contains(&format!(
                "COALESCE(page_query_score.effective_score, 0) {direction}"
            )),
            "{sql}",
        );
        assert!(
            sql.contains(
                "COALESCE(translate(page_revision.title, 'ABCDEFGHIJKLMNOPQRSTUVWXYZ', 'abcdefghijklmnopqrstuvwxyz'), '') ASC"
            ),
            "{sql}",
        );
        assert!(
            sql.contains("COALESCE(page_revision.title, '') ASC"),
            "{sql}"
        );
        assert!(
            sql.contains(&format!("\"page\".\"page_id\" {direction}")),
            "{sql}"
        );
    }
}

#[test]
fn score_and_revision_orders_aggregate_only_the_candidate_pages() {
    let candidates = || {
        page::Entity::find()
            .filter(page::Column::SiteId.eq(6000402_i64))
            .filter(page::Column::Slug.eq("only-candidate"))
    };
    let score = apply_sql_ordering(
        candidates(),
        &OrderBySelector {
            property: OrderProperty::Score,
            ascending: false,
        },
        false,
        6000402,
    );
    let revisions = order_by_candidate_revision_count(candidates(), false);

    for (query, table, bound_site) in
        [(score, "page_vote", 2), (revisions, "page_revision", 1)]
    {
        let statement = query.build(DatabaseBackend::Postgres);
        let sql = &statement.sql;
        assert_eq!(
            sql.matches("MATERIALIZED (SELECT \"page\".\"page_id\" FROM \"page\" WHERE")
                .count(),
            1,
            "{sql}",
        );
        assert_eq!(sql.matches("\"page\".\"slug\" =").count(), 1, "{sql}");
        assert_eq!(
            sql.matches(&format!("JOIN \"{table}\" AS")).count(),
            1,
            "{sql}"
        );
        assert!(
            sql.contains("GROUP BY \"page_query_candidate\".\"page_id\""),
            "{sql}"
        );
        let values = statement.values.expect("candidate filters bind values").0;
        assert_eq!(
            values
                .iter()
                .filter(|value| **value == Value::from(6000402_i64))
                .count(),
            bound_site,
        );
    }
}

fn revision_ordered_query<'a>(
    page_parent: PageParentSelector<'a>,
    score: &'a [ScoreSelector],
) -> PageQuery<'a> {
    PageQuery {
        current_page_id: 0,
        current_site_id: 6000402,
        queried_site_id: None,
        page_type: PageTypeSelector::All,
        categories: CategoriesSelector {
            included_categories: IncludedCategories::All,
            excluded_categories: &[],
        },
        tags: TagCondition {
            any_present: &[],
            all_present: &[],
            none_present: &[],
            untagged: false,
        },
        page_parent,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: time::OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: time::OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score,
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &[],
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::Revisions,
            ascending: false,
        }),
        candidate_limit: None,
        pagination: PaginationSelector::default(),
        fields: FoundPageFields::default(),
    }
}

/// Runs `load` against a database without pages and returns the last query it sent.
async fn last_page_query(
    load: impl AsyncFnOnce(&ServiceContext<'_>) -> Result<PageQueryResultEnvelope>,
) -> String {
    let database = MockDatabase::new(DatabaseBackend::Postgres)
        .append_query_results([Vec::<page::Model>::new(), Vec::<page::Model>::new()])
        .append_exec_results(vec![MockExecResult::default(); 8])
        .into_connection();
    let state = state_with_database(database.clone()).await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    let found = load(&ctx).await.unwrap();
    assert!(found.pages.pages.is_empty());
    drop(ctx);
    transaction.commit().await.unwrap();
    database
        .into_transaction_log()
        .iter()
        .flat_map(|transaction| transaction.statements())
        .map(|statement| statement.sql.clone())
        .rfind(|sql| sql.starts_with("SELECT"))
        .expect("a page query should run")
}

#[tokio::test]
async fn revision_order_keeps_the_correlated_count_while_nested_loops_are_off() {
    let any_score = [ScoreSelector {
        score: ScoreValue::Integer(-999),
        comparison: ComparisonOperation::GreaterThan,
    }];

    let candidates = last_page_query(async |ctx| {
        let query = revision_ordered_query(PageParentSelector::All, &[]);
        PageQueryService::find_with_metadata(ctx, query).await
    })
    .await;
    assert!(
        candidates.contains("\"page_query_candidate\""),
        "{candidates}"
    );
    assert!(!candidates.contains("revision_seed"), "{candidates}");

    let correlated = last_page_query(async |ctx| {
        let query = revision_ordered_query(PageParentSelector::NoParent, &any_score);
        PageQueryService::find_with_metadata(ctx, query).await
    })
    .await;
    assert!(correlated.contains("revision_seed"), "{correlated}");
    assert!(
        !correlated.contains("\"page_query_candidate\""),
        "{correlated}"
    );
    assert!(correlated.contains("ORDER BY"), "{correlated}");
}

#[tokio::test]
async fn unordered_scans_count_no_revisions() {
    let unordered = last_page_query(async |ctx| {
        let query = revision_ordered_query(PageParentSelector::All, &[]);
        PageQueryService::find_with_metadata_unordered_cached_for_render(
            ctx, query, None, None,
        )
        .await
    })
    .await;
    assert!(!unordered.contains("ORDER BY"), "{unordered}");
    assert!(!unordered.contains("\"page_revision\""), "{unordered}");
    assert!(!unordered.contains("revision_seed"), "{unordered}");
}

#[test]
fn candidate_revision_order_follows_the_requested_direction() {
    for (ascending, direction) in [(false, "DESC"), (true, "ASC")] {
        let sql = order_by_candidate_revision_count(page::Entity::find(), ascending)
            .build(DatabaseBackend::Postgres)
            .sql;
        assert!(
            sql.ends_with(&format!(
                "ORDER BY \"page_query_revision_count\".\"effective_revision_count\" {direction}, \"page_query_revision_count\".\"ordering_identity\" {direction}, \"page\".\"page_id\" {direction}"
            )),
            "{sql}",
        );
    }
}

#[test]
fn excluded_tags_emit_one_overlap_predicate_at_k1024() {
    let tags = (0..1024)
        .map(|i| Cow::Owned(format!("zzqf{i:04}")))
        .collect::<Vec<_>>();
    let statement = page::Entity::find()
        .filter(excluded_tags_condition(&tags))
        .build(DatabaseBackend::Postgres);
    assert!(!statement.sql.contains("@>"), "{}", statement.sql);
    assert_eq!(statement.sql.matches("&&").count(), 1, "{}", statement.sql);
    assert_eq!(statement.sql.matches("$1").count(), 1, "{}", statement.sql);
    let values = statement.values.expect("one bound value");
    assert_eq!(values.0.len(), 1);
    let Value::Array(_, Some(array)) = &values.0[0] else {
        panic!("excluded tags should bind as one array");
    };
    assert_eq!(array.len(), 1024);
}

#[test]
fn excluded_tags_dedup_keeps_one_overlap_binding() {
    let tags = [
        Cow::Borrowed("excluded"),
        Cow::Borrowed("excluded"),
        Cow::Borrowed("other"),
        Cow::Borrowed("other"),
    ];
    let statement = page::Entity::find()
        .filter(excluded_tags_condition(&tags))
        .build(DatabaseBackend::Postgres);
    assert_eq!(statement.sql.matches("&&").count(), 1, "{}", statement.sql);
    let values = statement.values.expect("one bound value");
    let Value::Array(_, Some(array)) = &values.0[0] else {
        panic!("excluded tags should bind as one array");
    };
    assert_eq!(array.len(), 2);
}

#[test]
fn nestloop_guard_scoped_to_no_parent_with_score() {
    let eq_zero = ScoreSelector {
        score: ScoreValue::Integer(0),
        comparison: ComparisonOperation::Equal,
    };
    let gt = ScoreSelector {
        score: ScoreValue::Integer(-999),
        comparison: ComparisonOperation::GreaterThan,
    };
    // The measured flip composition: parent="-" plus any score selector.
    assert!(nestloop_guard_applies(
        &PageParentSelector::NoParent,
        &[eq_zero]
    ));
    assert!(nestloop_guard_applies(&PageParentSelector::NoParent, &[gt]));
    // Everything else keeps the planner's default join strategies.
    assert!(!nestloop_guard_applies(&PageParentSelector::NoParent, &[]));
    assert!(!nestloop_guard_applies(
        &PageParentSelector::All,
        &[eq_zero]
    ));
    assert!(!nestloop_guard_applies(
        &PageParentSelector::SameParents,
        &[eq_zero]
    ));
    assert!(!nestloop_guard_applies(&PageParentSelector::All, &[]));
}

#[test]
fn seeded_vote_prefix_uses_the_same_direction_and_tie_breaker_as_the_outer_order() {
    for ascending in [true, false] {
        let order = OrderBySelector {
            property: OrderProperty::SeededRandom(Cow::Borrowed("test-seed")),
            ascending,
        };
        let (prefix, limit) = super::seeded_vote_prefix(&order, 45, 0, Some(12)).unwrap();
        assert_eq!(limit, 12);
        let sql =
            apply_sql_ordering(page::Entity::find().filter(prefix), &order, false, 45)
                .build(DatabaseBackend::Postgres)
                .to_string()
                .replace('"', "");
        let direction = if ascending { "ASC" } else { "DESC" };
        assert!(sql.contains("site_id = 45 AND deleted_at IS NULL"), "{sql}");
        assert_eq!(sql.matches(&format!(
            "md5('test-seed' || ':' || page.page_id::text) {direction}, page.page_id ASC"
        )).count(), 2, "{sql}");
        for (offset, limit) in [(0, None), (0, Some(0)), (1, Some(1)), (0, Some(251))] {
            assert!(super::seeded_vote_prefix(&order, 45, offset, limit).is_none());
        }
    }
    assert!(
        super::seeded_vote_prefix(&OrderBySelector::default(), 45, 0, Some(1)).is_none()
    );
}
