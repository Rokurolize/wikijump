/*
 * tests/page/page_query.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::*;

#[tokio::test]
async fn listpages_created_at_order_renders_results() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let html = render_listpages_test_fixture_with_targets(
        &mut runner,
        site.site.site_id,
        "fixture-listpages-created-at",
        "verification-list-created-at",
        r#"tags="+verification-list-created-at" limit="3" order="created_at""#,
        "* %%title%% :: %%name%%",
        &[
            (
                "target-z",
                "Fixture ListPages Created Zulu",
                "Fixture ListPages Created Zulu marker.",
            ),
            (
                "target-a",
                "Fixture ListPages Created Alpha",
                "Fixture ListPages Created Alpha marker.",
            ),
            (
                "target-m",
                "Fixture ListPages Created Middle",
                "Fixture ListPages Created Middle marker.",
            ),
        ],
    )
    .await;

    for expected in [
        "Fixture ListPages Created Zulu",
        "Fixture ListPages Created Alpha",
        "Fixture ListPages Created Middle",
        "fixture-listpages-created-at-target-z",
        "fixture-listpages-created-at-target-a",
        "fixture-listpages-created-at-target-m",
    ] {
        assert!(
            html.contains(expected),
            "created_at ListPages fixture should contain {expected:?}:\n{html}",
        );
    }

    assert!(
        !html.contains("[[module ListPages") && !html.contains("%%title%%"),
        "created_at ListPages fixture should render instead of remaining raw:\n{html}",
    );

    let positions = [
        "fixture-listpages-created-at-target-z",
        "fixture-listpages-created-at-target-a",
        "fixture-listpages-created-at-target-m",
    ]
    .map(|slug| {
        html.find(slug).unwrap_or_else(|| {
            panic!("created_at ListPages fixture should contain {slug:?}")
        })
    });
    assert!(
        positions[0] < positions[1] && positions[1] < positions[2],
        "created_at ListPages fixture should render in creation order, not lexical slug/title order:\n{html}"
    );
}

#[tokio::test]
async fn page_query_orders_by_page_slug_without_category_prefix() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-slug-order";

    for (slug, title) in [
        ("zcategory:alpha", "Page slug order alpha"),
        ("acategory:beta", "Page slug order beta"),
        ("mcategory:gamma", "Page slug order gamma"),
    ] {
        let revision = create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            title,
            "Page slug order marker.",
        )
        .await;
        set_listpages_test_tags(&mut runner, site_id, slug, revision, &[tag]).await;
    }

    let all_tags = [Cow::Borrowed(tag)];
    let pages = PageQueryService::find(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &all_tags,
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::NoParent,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: Some(OrderBySelector {
                property: OrderProperty::PageSlug,
                ascending: true,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(10),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("page slug order query should not fail");

    let slugs = pages
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();

    assert_eq!(
        slugs,
        ["zcategory:alpha", "acategory:beta", "mcategory:gamma"],
        "PageSlug order should sort by page slug, not by full category-qualified slug",
    );
}

#[tokio::test]
async fn tag_page_queries_plan_with_their_values_and_leave_the_render_on_cached_plans() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-tag-custom-plan";
    let slug = "verification-tag-custom-plan-page";
    let revision = create_listpages_test_page(
        &mut runner,
        site_id,
        slug,
        "Tag custom plan",
        "Tag custom plan marker.",
    )
    .await;
    set_listpages_test_tags(&mut runner, site_id, slug, revision, &[tag]).await;

    let any_tags = [Cow::Borrowed(tag)];
    let pages = PageQueryService::find(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &any_tags,
                all_present: &[],
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: None,
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(10),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("tag page query should not fail");
    let slugs = pages
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();
    assert_eq!(slugs, [slug]);

    // The custom plan is for the tag query only; the rest of the render
    // transaction keeps PostgreSQL's cached plans.
    let txn = runner.context().transaction();
    let setting = txn
        .query_one_raw(Statement::from_string(
            txn.get_database_backend(),
            "SELECT current_setting('plan_cache_mode') AS mode",
        ))
        .await
        .expect("plan_cache_mode should be readable")
        .expect("current_setting returns a row")
        .try_get::<String>("", "mode")
        .expect("plan_cache_mode is text");
    assert_eq!(setting, "auto");
}

#[tokio::test]
async fn page_query_revision_order_keeps_unrequested_count_out_of_results() {
    const LOW_SLUG: &str = "page-query-revision-order-low";
    const HIGH_SLUG: &str = "page-query-revision-order-high";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;

    create_listpages_test_page(
        &mut runner,
        site_id,
        LOW_SLUG,
        "PageQuery revision-order low",
        "one revision",
    )
    .await;
    let high_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        HIGH_SLUG,
        "PageQuery revision-order high",
        "first revision",
    )
    .await;
    set_mutation_request_context(
        &mut runner,
        ADMIN_USER_ID,
        site_id,
        Reference::Slug(Cow::Borrowed(HIGH_SLUG)),
    );
    let edit_lease_22 = common::acquire_page_edit_lease(
        &runner,
        site_id,
        &serde_json::json!(HIGH_SLUG),
        ADMIN_USER_ID,
    )
    .await;
    run_endpoint!(
        runner,
        page_edit,
        json!({
            "lease": edit_lease_22,
            "site_id": site_id,
            "page": HIGH_SLUG,
            "last_revision_id": high_revision,
            "revision_comments": "add second PageQuery revision-order revision",
            "user_id": ADMIN_USER_ID,
            "wikitext": "second revision",
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .expect("revision-order high fixture edit should create a revision");

    let fixture_slugs = [Cow::Borrowed(LOW_SLUG), Cow::Borrowed(HIGH_SLUG)];
    let mut query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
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
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &fixture_slugs,
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::Revisions,
            ascending: false,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(10),
            ..Default::default()
        },
        fields: FoundPageFields {
            slug: true,
            revision_count: false,
            ..Default::default()
        },
    };

    let ordered = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("ordering-only revision query should succeed");
    assert_eq!(
        ordered
            .pages
            .iter()
            .map(|row| row.slug.as_deref())
            .collect::<Vec<_>>(),
        [Some(HIGH_SLUG), Some(LOW_SLUG)],
        "the internally projected count must still control revision ordering",
    );
    assert!(
        ordered.pages.iter().all(|row| row.revision_count.is_none()),
        "revision ordering must not expose an unrequested public result field",
    );

    query.fields.revision_count = true;
    let requested = PageQueryService::find(runner.context(), query)
        .await
        .expect("revision query with requested count should succeed");
    assert_eq!(
        requested
            .pages
            .iter()
            .map(|row| (row.slug.as_deref(), row.revision_count))
            .collect::<Vec<_>>(),
        [(Some(HIGH_SLUG), Some(2)), (Some(LOW_SLUG), Some(1))],
    );
}

#[tokio::test]
async fn page_query_revision_order_combines_snapshot_and_native_revisions() {
    const IMPORT_RUN_ID: i64 = 7_130_612;
    const NATIVE: &str = "revision-aggregate-native";
    const IMPORTED_OLDER: &str = "revision-aggregate-imported-older";
    const IMPORTED_NEWER: &str = "revision-aggregate-imported-newer";
    const IMPORTED_EDITED: &str = "revision-aggregate-imported-edited";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    for slug in [NATIVE, IMPORTED_OLDER, IMPORTED_NEWER, IMPORTED_EDITED] {
        create_listpages_test_page(&mut runner, site_id, slug, slug, "Revision count.")
            .await;
    }
    create_listpages_test_import_run(&runner, site_id, IMPORT_RUN_ID, 3).await;

    for (slug, entity, source_page_id, source_revisions, first_revision_imported) in [
        (IMPORTED_NEWER, 612_u64, 900_i64, 4_i32, true),
        (IMPORTED_OLDER, 613, 800, 4, true),
        (IMPORTED_EDITED, 614, 700, 4, false),
    ] {
        let page_id = listpages_test_page_id(&runner, site_id, slug).await;
        mark_imported_page_with_author_snapshot(
            &runner,
            site_id,
            IMPORT_RUN_ID,
            (page_id, slug, entity, "Revision Count Author"),
        )
        .await;
        let transaction = runner.context().transaction();
        transaction
            .execute_raw(Statement::from_sql_and_values(
                transaction.get_database_backend(),
                "UPDATE wikidot_page_snapshot \
                 SET meta_json = jsonb_build_object('page_id', $1::text), \
                     source_revision_count = $2 \
                 WHERE page_id = $3",
                [
                    Value::from(source_page_id),
                    Value::from(source_revisions),
                    Value::from(page_id),
                ],
            ))
            .await
            .expect("the snapshot should take source counts");
        transaction
            .execute_raw(Statement::from_sql_and_values(
                transaction.get_database_backend(),
                "UPDATE page_revision SET from_wikidot = $1 WHERE page_id = $2",
                [Value::from(first_revision_imported), Value::from(page_id)],
            ))
            .await
            .expect("the revision origin should be set");
    }

    let slugs = [NATIVE, IMPORTED_OLDER, IMPORTED_NEWER, IMPORTED_EDITED]
        .map(Cow::Borrowed)
        .to_vec();
    let absent = [Cow::Borrowed("revision-aggregate-absent")];
    let any_score = [ScoreSelector {
        score: ScoreValue::Integer(-999),
        comparison: ComparisonOperation::GreaterThan,
    }];
    let query = |slugs, page_parent, score, ascending, offset, limit| PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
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
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score,
        votes: &[],
        offset,
        name: None,
        slug: None,
        slugs,
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::Revisions,
            ascending,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit,
            ..Default::default()
        },
        fields: FoundPageFields {
            slug: true,
            revision_count: true,
            ..Default::default()
        },
    };
    let descending = [
        (IMPORTED_EDITED, 5),
        (IMPORTED_NEWER, 4),
        (IMPORTED_OLDER, 4),
        (NATIVE, 1),
    ];

    // NoParent with a score selector turns nested loops off, which keeps the
    // correlated count; both forms have to agree.
    for guarded in [false, true] {
        for ascending in [false, true] {
            let mut expected = descending.to_vec();
            if ascending {
                expected.reverse();
            }
            for (offset, limit) in [(0, None), (1, Some(2))] {
                let (page_parent, score): (_, &[ScoreSelector]) = if guarded {
                    (PageParentSelector::NoParent, &any_score)
                } else {
                    (PageParentSelector::All, &[])
                };
                let found = PageQueryService::find_with_metadata(
                    runner.context(),
                    query(&slugs, page_parent, score, ascending, offset, limit),
                )
                .await
                .expect("revision-count ordering should succeed");
                assert_eq!(found.metadata.candidate_count, Some(expected.len()));
                assert_eq!(
                    found
                        .pages
                        .pages
                        .iter()
                        .map(|row| {
                            (
                                row.slug.as_deref().expect("slug was requested"),
                                row.revision_count.expect("count was requested"),
                            )
                        })
                        .collect::<Vec<_>>(),
                    expected
                        .iter()
                        .copied()
                        .skip(offset as usize)
                        .take(limit.unwrap_or(4) as usize)
                        .collect::<Vec<_>>(),
                    "guarded={guarded} ascending={ascending} offset={offset}",
                );
            }
        }
    }

    let empty = PageQueryService::find(
        runner.context(),
        query(&absent, PageParentSelector::All, &[], false, 0, Some(10)),
    )
    .await
    .expect("an empty candidate set should succeed");
    assert!(empty.pages.is_empty());
}

#[tokio::test]
async fn page_query_page_slug_ties_follow_wikidot_source_identity() {
    const IMPORT_RUN_ID: i64 = 7_130_562;
    const B_OLDER: &str = "bcategory:alpha";
    const C_MIDDLE: &str = "ccategory:alpha";
    const A_NEWER: &str = "acategory:alpha";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;

    for (slug, title) in [
        (B_OLDER, "Page name tie older"),
        (A_NEWER, "Page name tie newer"),
        (C_MIDDLE, "Page name tie middle"),
    ] {
        create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            title,
            "Page name tie marker.",
        )
        .await;
    }

    let b_older_id = listpages_test_page_id(&runner, site_id, B_OLDER).await;
    let a_newer_id = listpages_test_page_id(&runner, site_id, A_NEWER).await;
    let c_middle_id = listpages_test_page_id(&runner, site_id, C_MIDDLE).await;
    create_listpages_test_import_run(&runner, site_id, IMPORT_RUN_ID, 3).await;
    for fixture in [
        (b_older_id, B_OLDER, 601, "Page Name Tie Author"),
        (a_newer_id, A_NEWER, 602, "Page Name Tie Author"),
        (c_middle_id, C_MIDDLE, 603, "Page Name Tie Author"),
    ] {
        mark_imported_page_with_author_snapshot(&runner, site_id, IMPORT_RUN_ID, fixture)
            .await;
    }
    let transaction = runner.context().transaction();
    for (page_id, source_page_id) in [
        (b_older_id, 100_i64),
        (c_middle_id, 200_i64),
        (a_newer_id, 300_i64),
    ] {
        transaction
            .execute_raw(Statement::from_sql_and_values(
                transaction.get_database_backend(),
                "UPDATE wikidot_page_snapshot \
                 SET meta_json = jsonb_build_object('page_id', $1::text) \
                 WHERE page_id = $2",
                [Value::from(source_page_id), Value::from(page_id)],
            ))
            .await
            .expect("page-name tie fixture should receive a source page ID");
    }

    let fixture_slugs = [
        Cow::Borrowed(B_OLDER),
        Cow::Borrowed(C_MIDDLE),
        Cow::Borrowed(A_NEWER),
    ];
    let mut query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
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
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &fixture_slugs,
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::PageSlug,
            ascending: true,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(10),
            ..Default::default()
        },
        fields: FoundPageFields {
            slug: true,
            ..Default::default()
        },
    };

    let ordered_slugs = |pages: deepwell::services::page_query::FoundPages| {
        pages
            .pages
            .into_iter()
            .map(|row| row.slug.expect("slug field should be requested"))
            .collect::<Vec<_>>()
    };
    let ascending = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("ascending page-name tie query should succeed");
    assert_eq!(
        ordered_slugs(ascending),
        [B_OLDER, C_MIDDLE, A_NEWER],
        "equal category-local page names should follow Wikidot source identity",
    );

    query.order = Some(OrderBySelector {
        property: OrderProperty::PageSlug,
        ascending: false,
    });
    let descending = PageQueryService::find(runner.context(), query)
        .await
        .expect("descending page-name tie query should succeed");
    assert_eq!(
        ordered_slugs(descending),
        [A_NEWER, C_MIDDLE, B_OLDER],
        "descending name order should reverse the source-identity tie-break",
    );
}

#[tokio::test]
async fn page_query_equal_sort_values_follow_wikidot_source_identity() {
    const IMPORT_RUN_ID: i64 = 7_130_563;
    const SOURCE_OLDER: &str = "bcategory:created-at-tie";
    const SOURCE_MIDDLE: &str = "ccategory:created-at-tie";
    const SOURCE_NEWER: &str = "acategory:created-at-tie";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tied_created_at = OffsetDateTime::from_unix_timestamp(1_700_000_000)
        .expect("fixture timestamp is valid");

    for (slug, title) in [
        (SOURCE_OLDER, "Created-at tie older source"),
        (SOURCE_NEWER, "Created-at tie newer source"),
        (SOURCE_MIDDLE, "Created-at tie middle source"),
    ] {
        create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            title,
            "Created-at tie marker.",
        )
        .await;
        set_listpages_test_created_at(&runner, site_id, slug, tied_created_at).await;
    }

    let source_older_id = listpages_test_page_id(&runner, site_id, SOURCE_OLDER).await;
    let source_newer_id = listpages_test_page_id(&runner, site_id, SOURCE_NEWER).await;
    let source_middle_id = listpages_test_page_id(&runner, site_id, SOURCE_MIDDLE).await;
    create_listpages_test_import_run(&runner, site_id, IMPORT_RUN_ID, 3).await;
    for fixture in [
        (source_older_id, SOURCE_OLDER, 611, "Created At Tie Author"),
        (source_newer_id, SOURCE_NEWER, 612, "Created At Tie Author"),
        (
            source_middle_id,
            SOURCE_MIDDLE,
            613,
            "Created At Tie Author",
        ),
    ] {
        mark_imported_page_with_author_snapshot(&runner, site_id, IMPORT_RUN_ID, fixture)
            .await;
    }
    let transaction = runner.context().transaction();
    for (page_id, source_page_id) in [
        (source_older_id, 100_i64),
        (source_middle_id, 200_i64),
        (source_newer_id, 300_i64),
    ] {
        transaction
            .execute_raw(Statement::from_sql_and_values(
                transaction.get_database_backend(),
                "UPDATE wikidot_page_snapshot \
                 SET meta_json = jsonb_build_object('page_id', $1::text) \
                 WHERE page_id = $2",
                [Value::from(source_page_id), Value::from(page_id)],
            ))
            .await
            .expect("created-at tie fixture should receive a source page ID");
    }

    let fixture_slugs = [
        Cow::Borrowed(SOURCE_OLDER),
        Cow::Borrowed(SOURCE_MIDDLE),
        Cow::Borrowed(SOURCE_NEWER),
    ];
    let mut query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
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
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &fixture_slugs,
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::CreatedAt,
            ascending: true,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(10),
            ..Default::default()
        },
        fields: FoundPageFields {
            slug: true,
            ..Default::default()
        },
    };

    let ordered_slugs = |pages: deepwell::services::page_query::FoundPages| {
        pages
            .pages
            .into_iter()
            .map(|row| row.slug.expect("slug field should be requested"))
            .collect::<Vec<_>>()
    };
    let ascending = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("ascending created-at tie query should succeed");
    assert_eq!(
        ordered_slugs(ascending),
        [SOURCE_OLDER, SOURCE_MIDDLE, SOURCE_NEWER],
        "equal creation timestamps should follow Wikidot source identity",
    );

    query.order = Some(OrderBySelector {
        property: OrderProperty::CreatedAt,
        ascending: false,
    });
    let descending = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("descending created-at tie query should succeed");
    assert_eq!(
        ordered_slugs(descending),
        [SOURCE_NEWER, SOURCE_MIDDLE, SOURCE_OLDER],
        "descending creation order should reverse the source-identity tie-break",
    );

    for slug in [SOURCE_OLDER, SOURCE_MIDDLE, SOURCE_NEWER] {
        set_listpages_test_updated_at(&runner, site_id, slug, tied_created_at).await;
    }
    query.order = Some(OrderBySelector {
        property: OrderProperty::UpdatedAt,
        ascending: true,
    });
    let ascending = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("ascending updated-at tie query should succeed");
    assert_eq!(
        ordered_slugs(ascending),
        [SOURCE_OLDER, SOURCE_MIDDLE, SOURCE_NEWER],
        "equal update timestamps should follow Wikidot source identity",
    );

    query.order = Some(OrderBySelector {
        property: OrderProperty::UpdatedAt,
        ascending: false,
    });
    let descending = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("descending updated-at tie query should succeed");
    assert_eq!(
        ordered_slugs(descending),
        [SOURCE_NEWER, SOURCE_MIDDLE, SOURCE_OLDER],
        "descending update order should reverse the source-identity tie-break",
    );

    query.order = Some(OrderBySelector {
        property: OrderProperty::Size,
        ascending: true,
    });
    let ascending = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("ascending size tie query should succeed");
    assert_eq!(
        ordered_slugs(ascending),
        [SOURCE_OLDER, SOURCE_MIDDLE, SOURCE_NEWER],
        "equal page sizes should follow Wikidot source identity",
    );

    query.order = Some(OrderBySelector {
        property: OrderProperty::Size,
        ascending: false,
    });
    let descending = PageQueryService::find(runner.context(), query)
        .await
        .expect("descending size tie query should succeed");
    assert_eq!(
        ordered_slugs(descending),
        [SOURCE_NEWER, SOURCE_MIDDLE, SOURCE_OLDER],
        "descending size order should reverse the source-identity tie-break",
    );
}

#[tokio::test]
async fn page_query_created_by_uses_earliest_available_revision() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-query-created-by-earliest";
    let slug = "fixture-page-query-created-by-earliest";

    let revision_id = create_listpages_test_page(
        &mut runner,
        site_id,
        slug,
        "Fixture PageQuery CreatedBy Earliest",
        "Fixture PageQuery CreatedBy Earliest marker.",
    )
    .await;
    set_listpages_test_revision_number(&runner, revision_id, 42).await;
    set_listpages_test_tags(&mut runner, site_id, slug, revision_id, &[tag]).await;

    let all_tags = [Cow::Borrowed(tag)];
    let pages = PageQueryService::find(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &all_tags,
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: Some(OrderBySelector {
                property: OrderProperty::PageSlug,
                ascending: true,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(10),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                created_by: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("created_by query should not fail");

    let page = pages
        .pages
        .iter()
        .find(|page| page.slug.as_deref() == Some(slug))
        .expect("created_by query should include the fixture page");
    assert_eq!(
        page.created_by,
        Some(ADMIN_USER_ID),
        "created_by should come from the earliest available revision, even when it is not revision 0",
    );

    let author_filter = [ADMIN_USER_ID];
    let filtered_pages = PageQueryService::find(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &all_tags,
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::Any {
                user_ids: &author_filter,
                wikidot_snapshot_names: &[],
            },
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: Some(OrderBySelector {
                property: OrderProperty::PageSlug,
                ascending: true,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(10),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                created_by: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("author-filtered query should not fail");
    assert!(
        filtered_pages
            .pages
            .iter()
            .any(|page| page.slug.as_deref() == Some(slug)),
        "author filter should use the same earliest-available revision semantics as created_by",
    );
}

#[tokio::test]
async fn page_query_score_order_returns_results() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-score-order";

    for (slug, title, vote) in [
        ("fixture-score-order-high", "Score Order High", 5),
        ("fixture-score-order-low", "Score Order Low", -2),
        ("fixture-score-order-zero", "Score Order Zero", 0),
    ] {
        set_mutation_request_context(
            &mut runner,
            ADMIN_USER_ID,
            site_id,
            Reference::Slug(Cow::Borrowed(slug)),
        );
        let output = run_endpoint!(
            runner,
            page_create,
            json!({
                "site_id": site_id,
                "wikitext": "Score order marker.",
                "title": title,
                "alt_title": null,
                "slug": slug,
                "layout": "wikidot",
                "revision_comments": "create score order test page",
                "user_id": ADMIN_USER_ID,
                "ip_address": common::IP_ADDRESS,
            }),
        );
        set_listpages_test_tags(&mut runner, site_id, slug, output.revision_id, &[tag])
            .await;
        if vote != 0 {
            set_stored_point_vote(&runner, output.page_id, vote).await;
        }
    }

    let all_tags = [Cow::Borrowed(tag)];
    let base_query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
        page_type: PageTypeSelector::All,
        categories: CategoriesSelector {
            included_categories: IncludedCategories::All,
            excluded_categories: &[],
        },
        tags: TagCondition {
            any_present: &[],
            all_present: &all_tags,
            none_present: &[],
            untagged: false,
        },
        page_parent: PageParentSelector::NoParent,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &[],
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::Score,
            ascending: true,
        }),
        candidate_limit: None,
        pagination: PaginationSelector::default(),
        fields: FoundPageFields {
            slug: true,
            score: true,
            ..Default::default()
        },
    };

    let pages = PageQueryService::find(runner.context(), base_query.clone())
        .await
        .expect("score ordering should not fail");

    let error = PageQueryService::find_with_hard_candidate_limit(
        runner.context(),
        base_query.clone(),
        2,
    )
    .await
    .expect_err("a hard candidate cap must fail closed before score aggregation");
    assert_contains_error!(error, ErrorType::PageQuery);

    let ordered = pages
        .pages
        .into_iter()
        .map(|row| {
            (
                row.slug.expect("slug field should be requested"),
                row.score.expect("score field should be requested"),
            )
        })
        .collect::<Vec<_>>();

    assert_eq!(
        ordered,
        [
            ("fixture-score-order-low".to_owned(), -2.0),
            ("fixture-score-order-zero".to_owned(), 0.0),
            ("fixture-score-order-high".to_owned(), 5.0),
        ],
        "score order query should return pages sorted by computed score",
    );

    let mut limited_query = base_query.clone();
    limited_query.pagination.limit = Some(2);
    let limited_pages = PageQueryService::find(runner.context(), limited_query)
        .await
        .expect("limited score ordering should not fail");

    let limited_ordered = limited_pages
        .pages
        .into_iter()
        .map(|row| {
            (
                row.slug.expect("slug field should be requested"),
                row.score.expect("score field should be requested"),
            )
        })
        .collect::<Vec<_>>();

    assert_eq!(
        limited_ordered,
        [
            ("fixture-score-order-low".to_owned(), -2.0),
            ("fixture-score-order-zero".to_owned(), 0.0),
        ],
        "limited score order should truncate after computed-score sorting",
    );

    let mut offset_query = base_query;
    offset_query.offset = 1;
    offset_query.pagination.limit = Some(1);
    let offset_pages = PageQueryService::find(runner.context(), offset_query)
        .await
        .expect("offset score ordering should not fail");
    let offset_ordered = offset_pages
        .pages
        .into_iter()
        .map(|row| {
            (
                row.slug.expect("slug field should be requested"),
                row.score.expect("score field should be requested"),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        offset_ordered,
        [("fixture-score-order-zero".to_owned(), 0.0)],
        "score order should apply offset after computed-score sorting",
    );
}

#[tokio::test]
async fn page_query_vote_filter_and_order_use_imported_snapshot_vote_counts() {
    const IMPORT_RUN_ID: i64 = 7_130_559;
    const ZERO: &str = "fixture-vote-filter-zero";
    const LOCAL_TWO: &str = "fixture-vote-filter-local-two";
    const IMPORTED: &str = "fixture-vote-filter-imported";
    const LEGACY_IMPORTED: &str = "fixture-vote-filter-legacy-imported";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;

    for (slug, title) in [
        (ZERO, "Vote Filter Zero"),
        (LOCAL_TWO, "Vote Filter Local Two"),
        (IMPORTED, "Vote Filter Imported"),
        (LEGACY_IMPORTED, "Vote Filter Legacy Imported"),
    ] {
        create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            title,
            "Vote filter fixture.",
        )
        .await;
    }

    let zero_id = listpages_test_page_id(&runner, site_id, ZERO).await;
    let local_two_id = listpages_test_page_id(&runner, site_id, LOCAL_TWO).await;
    let imported_id = listpages_test_page_id(&runner, site_id, IMPORTED).await;
    let legacy_imported_id =
        listpages_test_page_id(&runner, site_id, LEGACY_IMPORTED).await;

    let transaction = runner.context().transaction();
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page_vote (from_wikidot, page_id, user_id, value) VALUES \
             (false, $1, $2, 1), \
             (false, $1, $3, -1), \
             (false, $4, $2, 1), \
             (true, $4, $3, 1), \
             (true, $5, $2, 1)",
            [
                Value::from(local_two_id),
                Value::from(ADMIN_USER_ID),
                Value::from(SAMPLE_USER_ID),
                Value::from(imported_id),
                Value::from(legacy_imported_id),
            ],
        ))
        .await
        .expect("vote-count fixtures should be inserted");
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page_vote (from_wikidot, page_id, user_id, value, deleted_at, disabled_at, disabled_by) VALUES \
             (false, $1, $2, 1, NOW(), NULL, NULL), \
             (false, $1, $3, 1, NULL, NOW(), $4)",
            [
                Value::from(imported_id),
                Value::from(UNKNOWN_USER_ID),
                Value::from(SYSTEM_USER_ID),
                Value::from(ADMIN_USER_ID),
            ],
        ))
        .await
        .expect("inactive vote-count fixtures should be inserted");

    create_listpages_test_import_run(&runner, site_id, IMPORT_RUN_ID, 1).await;
    mark_imported_page_with_author_snapshot(
        &runner,
        site_id,
        IMPORT_RUN_ID,
        (imported_id, IMPORTED, 560, "Imported Vote Author"),
    )
    .await;
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "UPDATE wikidot_page_snapshot SET meta_json = jsonb_build_object('votes_count', '7') WHERE page_id = $1",
            [Value::from(imported_id)],
        ))
        .await
        .expect("imported vote-count fixture should receive snapshot votes");

    assert_eq!(
        PageQueryService::effective_vote_count(runner.context(), zero_id)
            .await
            .expect("zero vote count should load"),
        0,
    );
    assert_eq!(
        PageQueryService::effective_vote_count(runner.context(), imported_id)
            .await
            .expect("imported vote count should load"),
        8,
        "snapshot votes_count should combine with active local non-Wikidot votes only",
    );

    let fixture_slugs = [
        Cow::Borrowed(ZERO),
        Cow::Borrowed(LOCAL_TWO),
        Cow::Borrowed(IMPORTED),
        Cow::Borrowed(LEGACY_IMPORTED),
    ];
    let base_query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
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
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &fixture_slugs,
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::PageSlug,
            ascending: true,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(20),
            ..Default::default()
        },
        fields: FoundPageFields {
            slug: true,
            ..Default::default()
        },
    };

    let selector = [ScoreSelector {
        score: QueryScoreValue::Integer(1),
        comparison: ComparisonOperation::GreaterThan,
    }];
    let mut filtered_query = base_query.clone();
    filtered_query.votes = &selector;
    let filtered = PageQueryService::find(runner.context(), filtered_query)
        .await
        .expect("vote-count filter should not fail")
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();
    assert_eq!(filtered, [IMPORTED.to_owned(), LOCAL_TWO.to_owned()]);

    let mut ordered_query = base_query;
    ordered_query.order = Some(OrderBySelector {
        property: OrderProperty::Votes,
        ascending: false,
    });
    let ordered = PageQueryService::find(runner.context(), ordered_query)
        .await
        .expect("vote-count order should not fail")
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();
    assert_eq!(
        ordered,
        [
            IMPORTED.to_owned(),
            LOCAL_TWO.to_owned(),
            LEGACY_IMPORTED.to_owned(),
            ZERO.to_owned(),
        ],
    );
}

#[tokio::test]
async fn page_query_vote_count_falls_back_to_imported_roster_without_snapshot_votes_count()
 {
    const IMPORT_RUN_ID: i64 = 7_130_778;
    const ROSTER: &str = "fixture-vote-fallback-roster";
    const MIXED: &str = "fixture-vote-fallback-mixed";
    const KEYED: &str = "fixture-vote-fallback-keyed";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;

    for (slug, title) in [
        (ROSTER, "Vote Fallback Roster"),
        (MIXED, "Vote Fallback Mixed"),
        (KEYED, "Vote Fallback Keyed"),
    ] {
        create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            title,
            "Vote count fallback fixture.",
        )
        .await;
    }

    let roster_id = listpages_test_page_id(&runner, site_id, ROSTER).await;
    let mixed_id = listpages_test_page_id(&runner, site_id, MIXED).await;
    let keyed_id = listpages_test_page_id(&runner, site_id, KEYED).await;

    // Roster page: four active imported votes (+1, +1, +1, -1; sum +2, the
    // imported baseline). Mixed page: two imported votes (+1, +1; the
    // baseline) plus two local votes (+1, -1). Keyed page: two imported
    // votes and one local vote, with a snapshot votes_count figure of 7.
    let transaction = runner.context().transaction();
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page_vote (from_wikidot, page_id, user_id, value) VALUES \
             (true, $1, $4, 1), \
             (true, $1, $5, 1), \
             (true, $1, $6, 1), \
             (true, $1, $7, -1), \
             (true, $2, $4, 1), \
             (true, $2, $5, 1), \
             (false, $2, $6, 1), \
             (false, $2, $7, -1), \
             (true, $3, $4, 1), \
             (true, $3, $5, 1), \
             (false, $3, $6, 1)",
            [
                Value::from(roster_id),
                Value::from(mixed_id),
                Value::from(keyed_id),
                Value::from(ADMIN_USER_ID),
                Value::from(SAMPLE_USER_ID),
                Value::from(SYSTEM_USER_ID),
                Value::from(UNKNOWN_USER_ID),
            ],
        ))
        .await
        .expect("vote-count fallback fixtures should be inserted");

    create_listpages_test_import_run(&runner, site_id, IMPORT_RUN_ID, 1).await;
    for (page_id, slug, suffix) in [
        (roster_id, ROSTER, 7_130_901),
        (mixed_id, MIXED, 7_130_902),
        (keyed_id, KEYED, 7_130_903),
    ] {
        mark_imported_page_with_author_snapshot(
            &runner,
            site_id,
            IMPORT_RUN_ID,
            (page_id, slug, suffix, "Imported Vote Author"),
        )
        .await;
    }
    // Every snapshot's imported baseline is the imported roster sum (+2).
    // Only the keyed page's snapshot carries a votes_count meta figure;
    // the other two keep the helper's empty meta, the shape the corpus
    // import actually writes.
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "UPDATE wikidot_page_snapshot SET imported_rating = 2 WHERE page_id IN ($1, $2, $3)",
            [
                Value::from(roster_id),
                Value::from(mixed_id),
                Value::from(keyed_id),
            ],
        ))
        .await
        .expect("vote-count fallback baselines should be set");
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "UPDATE wikidot_page_snapshot SET meta_json = jsonb_build_object('votes_count', '7') WHERE page_id = $1",
            [Value::from(keyed_id)],
        ))
        .await
        .expect("keyed vote-count fixture should receive snapshot votes");

    assert_eq!(
        PageQueryService::effective_vote_count(runner.context(), roster_id)
            .await
            .expect("roster vote count should load"),
        4,
        "a snapshot without votes_count must fall back to the imported vote roster",
    );
    assert_eq!(
        PageQueryService::effective_vote_count(runner.context(), mixed_id)
            .await
            .expect("mixed vote count should load"),
        4,
        "the roster fallback must combine imported rows with local votes",
    );
    assert_eq!(
        PageQueryService::effective_vote_count(runner.context(), keyed_id)
            .await
            .expect("keyed vote count should load"),
        8,
        "a present votes_count figure must keep combining with local votes only",
    );
}

#[tokio::test]
async fn page_query_data_form_field_ordering_uses_static_form_values() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-query-data-form-order";

    for (slug, mainword, albums) in [
        ("fixture-data-form-order-beta", "beta", "2"),
        ("fixture-data-form-order-alpha", "alpha", "10"),
        ("fixture-data-form-order-gamma", "gamma", "1"),
    ] {
        let revision = create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            slug,
            &format!(
                "mainword: {mainword}\nalbums: {albums}\n\nData form order fixture.",
            ),
        )
        .await;
        set_listpages_test_tags(&mut runner, site_id, slug, revision, &[tag]).await;
    }

    let all_tags = [Cow::Borrowed(tag)];
    let base_query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
        page_type: PageTypeSelector::All,
        categories: CategoriesSelector {
            included_categories: IncludedCategories::All,
            excluded_categories: &[],
        },
        tags: TagCondition {
            any_present: &[],
            all_present: &all_tags,
            none_present: &[],
            untagged: false,
        },
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &[],
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::DataFormFieldName {
                field: Cow::Borrowed("mainword"),
                numeric: false,
            },
            ascending: true,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(20),
            ..Default::default()
        },
        fields: FoundPageFields {
            slug: true,
            ..Default::default()
        },
    };

    let ordered = PageQueryService::find(runner.context(), base_query.clone())
        .await
        .expect("data-form string ordering should not fail")
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();
    assert_eq!(
        ordered,
        [
            "fixture-data-form-order-alpha",
            "fixture-data-form-order-beta",
            "fixture-data-form-order-gamma",
        ],
    );

    let mut integer_order_query = base_query;
    integer_order_query.order = Some(OrderBySelector {
        property: OrderProperty::DataFormFieldName {
            field: Cow::Borrowed("albums"),
            numeric: true,
        },
        ascending: false,
    });
    let ordered = PageQueryService::find(runner.context(), integer_order_query)
        .await
        .expect("data-form integer ordering should not fail")
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();
    assert_eq!(
        ordered,
        [
            "fixture-data-form-order-alpha",
            "fixture-data-form-order-beta",
            "fixture-data-form-order-gamma",
        ],
    );
}

#[tokio::test]
async fn page_query_score_filter_plans_preserve_imported_and_local_vote_semantics() {
    const IMPORT_RUN_ID: i64 = 7_130_558;
    const PREFIX: &str = "fixture-score-filter-plan";
    const HIGH: &str = "fixture-score-filter-plan-high";
    const ZERO: &str = "fixture-score-filter-plan-zero";
    const LOW: &str = "fixture-score-filter-plan-low";
    const IMPORTED: &str = "fixture-score-filter-plan-imported";
    const LARGE_INTEGER: &str = "fixture-score-filter-plan-large-integer";
    const INACTIVE_VOTES: &str = "fixture-score-filter-plan-inactive-votes";
    const LEGACY_IMPORTED_VOTE: &str = "fixture-score-filter-plan-legacy-imported-vote";
    const DELETED_PAGE: &str = "fixture-score-filter-plan-soft-deleted";
    const DUMMY_PREFIX: &str = "fixture-score-filter-plan-dummy-";
    const LARGE_INTEGER_SCORE: i64 = 9_007_199_254_740_993;

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;

    for (slug, title) in [
        (HIGH, "Score Filter Plan High"),
        (ZERO, "Score Filter Plan Zero"),
        (LOW, "Score Filter Plan Low"),
        (IMPORTED, "Score Filter Plan Imported"),
        (LARGE_INTEGER, "Score Filter Plan Large Integer"),
        (INACTIVE_VOTES, "Score Filter Plan Inactive Votes"),
        (LEGACY_IMPORTED_VOTE, "Score Filter Plan Legacy Vote"),
        (DELETED_PAGE, "Score Filter Plan Soft Deleted"),
    ] {
        create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            title,
            "Score filter plan fixture.",
        )
        .await;
    }

    let high_id = listpages_test_page_id(&runner, site_id, HIGH).await;
    let low_id = listpages_test_page_id(&runner, site_id, LOW).await;
    let imported_id = listpages_test_page_id(&runner, site_id, IMPORTED).await;
    let large_integer_id = listpages_test_page_id(&runner, site_id, LARGE_INTEGER).await;
    let inactive_votes_id =
        listpages_test_page_id(&runner, site_id, INACTIVE_VOTES).await;
    let legacy_imported_vote_id =
        listpages_test_page_id(&runner, site_id, LEGACY_IMPORTED_VOTE).await;
    let deleted_page_id = listpages_test_page_id(&runner, site_id, DELETED_PAGE).await;

    for (page_id, value) in [
        (high_id, 5),
        (low_id, -2),
        (imported_id, 2),
        (inactive_votes_id, 9),
        (deleted_page_id, 20),
    ] {
        set_stored_point_vote(&runner, page_id, value).await;
    }

    create_listpages_test_import_run(&runner, site_id, IMPORT_RUN_ID, 2).await;
    mark_imported_page_with_author_snapshot(
        &runner,
        site_id,
        IMPORT_RUN_ID,
        (imported_id, IMPORTED, 558, "Imported Score Author"),
    )
    .await;
    mark_imported_page_with_author_snapshot(
        &runner,
        site_id,
        IMPORT_RUN_ID,
        (
            large_integer_id,
            LARGE_INTEGER,
            559,
            "Large Integer Score Author",
        ),
    )
    .await;

    let transaction = runner.context().transaction();
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "UPDATE wikidot_page_snapshot SET imported_rating = 7 WHERE page_id = $1",
            [Value::from(imported_id)],
        ))
        .await
        .expect("imported score fixture should receive its snapshot rating");
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "UPDATE wikidot_page_snapshot SET imported_rating = $1 WHERE page_id = $2",
            [
                Value::from(LARGE_INTEGER_SCORE),
                Value::from(large_integer_id),
            ],
        ))
        .await
        .expect("large integer score fixture should receive its snapshot rating");
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page_vote (from_wikidot, page_id, user_id, value) VALUES (true, $1, $2, -5), (true, $3, $2, 3)",
            [
                Value::from(imported_id),
                Value::from(SAMPLE_USER_ID),
                Value::from(legacy_imported_vote_id),
            ],
        ))
        .await
        .expect("Wikidot vote fixtures should be inserted");
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page_vote (page_id, user_id, value, deleted_at, disabled_at, disabled_by) VALUES ($1, $2, -20, NOW(), NULL, NULL), ($1, $3, -20, NULL, NOW(), $4)",
            [
                Value::from(inactive_votes_id),
                Value::from(SAMPLE_USER_ID),
                Value::from(SYSTEM_USER_ID),
                Value::from(ADMIN_USER_ID),
            ],
        ))
        .await
        .expect("inactive score fixtures should be inserted");

    let deleted_page = PageTable::find_by_id(deleted_page_id)
        .one(transaction)
        .await
        .expect("soft-deleted score fixture lookup should succeed")
        .expect("soft-deleted score fixture should exist");
    let mut deleted_page = deleted_page.into_active_model();
    deleted_page.deleted_at = Set(Some(OffsetDateTime::now_utc()));
    deleted_page
        .update(transaction)
        .await
        .expect("score fixture page should be soft-deleted");

    let category_id = PageTable::find_by_id(high_id)
        .one(transaction)
        .await
        .expect("score fixture category lookup should succeed")
        .expect("score fixture page should exist")
        .page_category_id;
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page (site_id, page_category_id, slug) SELECT $1, $2, $3 || '-' || value FROM generate_series(1, 513) AS value",
            [
                Value::from(site_id),
                Value::from(category_id),
                Value::from(format!("{PREFIX}-dummy")),
            ],
        ))
        .await
        .expect("broad score-plan probe fixtures should be inserted");

    let base_query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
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
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &[],
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::PageSlug,
            ascending: true,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(1_000),
            ..PaginationSelector::default()
        },
        fields: FoundPageFields {
            slug: true,
            ..FoundPageFields::default()
        },
    };
    let fixture_slugs = [
        Cow::Borrowed(HIGH),
        Cow::Borrowed(ZERO),
        Cow::Borrowed(LOW),
        Cow::Borrowed(IMPORTED),
        Cow::Borrowed(LARGE_INTEGER),
        Cow::Borrowed(INACTIVE_VOTES),
        Cow::Borrowed(LEGACY_IMPORTED_VOTE),
        Cow::Borrowed(DELETED_PAGE),
    ];

    fn selected_slugs(pages: deepwell::services::page_query::FoundPages) -> Vec<String> {
        pages
            .pages
            .into_iter()
            .map(|page| page.slug.expect("score filter query requested slugs"))
            .collect()
    }

    for (threshold, comparison, expected) in [
        (
            0,
            ComparisonOperation::GreaterThan,
            vec![
                HIGH.to_owned(),
                IMPORTED.to_owned(),
                INACTIVE_VOTES.to_owned(),
                LARGE_INTEGER.to_owned(),
                LEGACY_IMPORTED_VOTE.to_owned(),
            ],
        ),
        (0, ComparisonOperation::LessThan, vec![LOW.to_owned()]),
        (
            8,
            ComparisonOperation::GreaterThan,
            vec![
                IMPORTED.to_owned(),
                INACTIVE_VOTES.to_owned(),
                LARGE_INTEGER.to_owned(),
            ],
        ),
        (0, ComparisonOperation::Equal, vec![ZERO.to_owned()]),
    ] {
        let score = [ScoreSelector {
            score: QueryScoreValue::Integer(threshold),
            comparison,
        }];

        let mut correlated_query = base_query.clone();
        correlated_query.score = &score;
        correlated_query.slugs = &fixture_slugs;
        let correlated = PageQueryService::find(runner.context(), correlated_query)
            .await
            .expect("candidate-correlated score filter should succeed");

        let mut site_wide_query = base_query.clone();
        site_wide_query.score = &score;
        site_wide_query.name = Some(Cow::Owned(format!("{PREFIX}-*")));
        let site_wide = PageQueryService::find(runner.context(), site_wide_query)
            .await
            .expect("site-wide score filter should succeed");

        assert_eq!(selected_slugs(correlated), expected);
        assert_eq!(
            selected_slugs(site_wide)
                .into_iter()
                .filter(|slug| !slug.starts_with(DUMMY_PREFIX))
                .collect::<Vec<_>>(),
            expected,
        );
    }

    let bounded_score = [
        ScoreSelector {
            score: QueryScoreValue::Integer(0),
            comparison: ComparisonOperation::GreaterOrEqualThan,
        },
        ScoreSelector {
            score: QueryScoreValue::Integer(5),
            comparison: ComparisonOperation::LessOrEqualThan,
        },
    ];
    let expected_bounded = vec![
        HIGH.to_owned(),
        LEGACY_IMPORTED_VOTE.to_owned(),
        ZERO.to_owned(),
    ];

    let mut correlated_query = base_query.clone();
    correlated_query.score = &bounded_score;
    correlated_query.slugs = &fixture_slugs;
    let correlated = PageQueryService::find(runner.context(), correlated_query)
        .await
        .expect("candidate-correlated repeated score filters should succeed");

    let mut site_wide_query = base_query.clone();
    site_wide_query.score = &bounded_score;
    site_wide_query.name = Some(Cow::Owned(format!("{PREFIX}-*")));
    let site_wide = PageQueryService::find(runner.context(), site_wide_query)
        .await
        .expect("site-wide repeated score filters should succeed");

    assert_eq!(selected_slugs(correlated), expected_bounded);
    assert_eq!(
        selected_slugs(site_wide)
            .into_iter()
            .filter(|slug| !slug.starts_with(DUMMY_PREFIX))
            .collect::<Vec<_>>(),
        expected_bounded,
    );

    for (threshold, expected) in [
        (LARGE_INTEGER_SCORE - 1, Vec::new()),
        (LARGE_INTEGER_SCORE, vec![LARGE_INTEGER.to_owned()]),
    ] {
        let score = [ScoreSelector {
            score: QueryScoreValue::Integer(threshold),
            comparison: ComparisonOperation::Equal,
        }];

        let mut correlated_query = base_query.clone();
        correlated_query.score = &score;
        correlated_query.slugs = &fixture_slugs;
        let correlated = PageQueryService::find(runner.context(), correlated_query)
            .await
            .expect("large integer candidate-correlated score filter should succeed");

        let mut site_wide_query = base_query.clone();
        site_wide_query.score = &score;
        site_wide_query.name = Some(Cow::Owned(format!("{PREFIX}-*")));
        let site_wide = PageQueryService::find(runner.context(), site_wide_query)
            .await
            .expect("large integer site-wide score filter should succeed");

        assert_eq!(selected_slugs(correlated), expected);
        assert_eq!(
            selected_slugs(site_wide)
                .into_iter()
                .filter(|slug| !slug.starts_with(DUMMY_PREFIX))
                .collect::<Vec<_>>(),
            expected,
        );
    }
}

#[tokio::test]
async fn page_query_find_with_metadata_marks_sql_limited_results() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-query-metadata-sql";

    for slug in [
        "fixture-page-query-metadata-sql-a",
        "fixture-page-query-metadata-sql-b",
    ] {
        let revision = create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            "Fixture PageQuery Metadata SQL",
            "Fixture PageQuery Metadata SQL marker.",
        )
        .await;
        set_listpages_test_tags(&mut runner, site_id, slug, revision, &[tag]).await;
    }

    let all_tags = [Cow::Borrowed(tag)];
    let result = PageQueryService::find_with_metadata(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &all_tags,
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: Some(OrderBySelector {
                property: OrderProperty::PageSlug,
                ascending: true,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(1),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("metadata query should not fail");

    assert_eq!(result.pages.total(), 1);
    assert_eq!(result.metadata.candidate_count, Some(2));
    assert!(result.metadata.sql_limit_offset_applied);
    assert!(!result.metadata.filtering_deferred_to_rust);
    assert!(!result.metadata.ordering_deferred_to_rust);
    assert!(!result.metadata.cap_exceeded);
    assert!(result.metadata.exact_count_safe);
}

#[tokio::test]
async fn page_query_find_with_metadata_marks_deferred_score_ordering() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-query-metadata-score";

    for slug in [
        "fixture-page-query-metadata-score-a",
        "fixture-page-query-metadata-score-b",
    ] {
        let revision = create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            "Fixture PageQuery Metadata Score",
            "Fixture PageQuery Metadata Score marker.",
        )
        .await;
        set_listpages_test_tags(&mut runner, site_id, slug, revision, &[tag]).await;
    }

    let all_tags = [Cow::Borrowed(tag)];
    let result = PageQueryService::find_with_metadata(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &all_tags,
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: Some(OrderBySelector {
                property: OrderProperty::Score,
                ascending: true,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(1),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                score: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("metadata query should not fail");

    assert_eq!(result.pages.total(), 1);
    assert_eq!(result.metadata.candidate_count, Some(2));
    assert!(result.metadata.sql_limit_offset_applied);
    assert!(!result.metadata.filtering_deferred_to_rust);
    assert!(!result.metadata.ordering_deferred_to_rust);
    assert!(!result.metadata.cap_exceeded);
    assert!(result.metadata.exact_count_safe);
}

#[tokio::test]
async fn page_query_data_form_candidate_cap_marks_partial_result_incomplete() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-query-data-form-cap";

    for suffix in ["a", "b"] {
        let slug = format!("fixture-page-query-data-form-cap-{suffix}");
        let revision = create_listpages_test_page(
            &mut runner,
            site_id,
            &slug,
            "Fixture PageQuery data form cap",
            "status: wanted\n\nFixture PageQuery data form cap marker.",
        )
        .await;
        set_listpages_test_tags(&mut runner, site_id, &slug, revision, &[tag]).await;
    }

    let all_tags = [Cow::Borrowed(tag)];
    let data_form_fields = [DataFormSelector {
        field: Cow::Borrowed("status"),
        value: Cow::Borrowed("wanted"),
        negated: false,
    }];
    let result = PageQueryService::find_with_metadata(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &all_tags,
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &data_form_fields,
            order: Some(OrderBySelector {
                property: OrderProperty::PageSlug,
                ascending: true,
            }),
            candidate_limit: Some(1),
            pagination: PaginationSelector {
                limit: Some(20),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("capped data form query should return an explicitly incomplete result");

    assert_eq!(result.pages.total(), 1);
    assert_eq!(result.metadata.candidate_count, Some(1));
    assert!(result.metadata.cap_exceeded);
    assert!(result.metadata.filtering_deferred_to_rust);
    assert!(!result.metadata.exact_count_safe);
}

#[tokio::test]
async fn listpages_deferred_forms_remain_unsupported() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");

    // `created_by="-="` used to belong here. It is now supported and evidenced,
    // and `created_by_exclusion_omits_the_containing_pages_author` in
    // tests/list_pages.rs asserts the rendered exclusion instead.
    for (slug_suffix, module_head, body, raw_indicator) in [(
        "unknown-variable",
        r#"tags="+verification-list-negative-unknown-variable" limit="10" order="name""#,
        "* %%unsupported_variable%%",
        "%%unsupported_variable%%",
    )] {
        let slug_prefix = format!("fixture-listpages-negative-{slug_suffix}");
        let tag = format!("verification-list-negative-{slug_suffix}");
        let html = render_listpages_test_fixture(
            &mut runner,
            site.site.site_id,
            &slug_prefix,
            &tag,
            module_head,
            body,
        )
        .await;

        assert!(
            html.contains(raw_indicator)
                || html.contains("[[module ListPages")
                || html.contains("module ListPages"),
            "unsupported ListPages case {slug_suffix} should remain raw/degraded rather than silently accepted:\n{html}"
        );
        assert!(
            !html.contains(&format!(
                "Fixture ListPages Target Alpha :: {slug_prefix}-target-a"
            )),
            "unsupported ListPages case {slug_suffix} must not silently render accepted title/slug rows:\n{html}"
        );
    }
}

#[tokio::test]
async fn excessive_score_selectors_preserve_listpages_and_countpages_modules() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let excessive_selectors = r#" score=">=0""#.repeat(65);
    let forged_marker = "WIKIJUMPWIKIDOTCOMPATTEXTffffffffffffffffffffffffffffffffI0X";
    let target_slug = "fixture-score-selector-cap-target";
    let target_tag = "verification-score-selector-cap";
    let target_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        target_slug,
        "Fixture Score Selector Cap Target",
        "Fixture score selector cap target marker.",
    )
    .await;
    set_listpages_test_tags(
        &mut runner,
        site_id,
        target_slug,
        target_revision,
        &[target_tag],
    )
    .await;

    let list_head = format!(r#"tags="+{target_tag}" limit="20"{excessive_selectors}"#);
    let count_head = format!(r#"tags="+{target_tag}" limit="20"{excessive_selectors}"#);
    let index_slug = "fixture-score-selector-cap-index";
    let index_source = format!(
        "[[module ListPages {list_head}]]\nSCORE_SELECTOR_CAP_LIST=%%name%% <script>&\"' {forged_marker}\n[[/module]]\n\n[[module CountPages {count_head}]]\nSCORE_SELECTOR_CAP_COUNT=%%total%% <script>&\"' {forged_marker}\n[[/module]]\n\nRAW_MARKER_LITERAL={forged_marker}",
    );
    create_listpages_test_page(
        &mut runner,
        site_id,
        index_slug,
        "Fixture Score Selector Cap Index",
        &index_source,
    )
    .await;
    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": index_slug,
            "details": {
                "compiled": true
            },
        }),
    )
    .expect("score selector cap index should exist");
    let html = page
        .compiled_body_html
        .expect("score selector cap index should include compiled HTML");

    assert!(
        html.contains("SCORE_SELECTOR_CAP_LIST=%%name%%"),
        "ListPages must preserve an excessive score-selector module instead of running a truncated query:\n{html}",
    );
    assert!(
        html.contains("SCORE_SELECTOR_CAP_COUNT=%%total%%"),
        "CountPages must preserve an excessive score-selector module instead of returning a partial count:\n{html}",
    );
    assert!(
        !html.contains(target_slug),
        "capped modules must not query rows:\n{html}"
    );
    assert_eq!(
        html.matches("&lt;script&gt;&amp;&quot;&#39;").count(),
        2,
        "both preserved modules must restore dangerous text only after HTML escaping:\n{html}",
    );
    assert!(
        !html.contains("<script>"),
        "preserved syntax must stay inert:\n{html}"
    );
    assert_eq!(
        html.matches(forged_marker).count(),
        3,
        "authored marker-shaped text must not resolve through the shared registry:\n{html}",
    );
}

#[tokio::test]
async fn countpages_does_not_execute_modules_owned_by_ftml_text_constructs() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-countpages-ftml-text-owner";
    let target_slug = "fixture-countpages-ftml-text-owner-target";
    let target_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        target_slug,
        "Fixture CountPages FTML Text Owner Target",
        "Fixture CountPages FTML text owner target marker.",
    )
    .await;
    set_listpages_test_tags(&mut runner, site_id, target_slug, target_revision, &[tag])
        .await;

    let hidden_module = |marker: &str| {
        format!(r#"[[module CountPages tags="+{tag}"]]{marker}=%%total%%[[/module]]"#,)
    };
    let owned_markers = [
        "ownedlabelsingle",
        "ownedlabeltriple",
        "ownedlabelanchor",
        "ownedquotedhead",
        "ownedtargetsingle",
        "ownedtargetanchor",
        "ownedtargettriple",
    ];
    let count_only =
        format!(r#"[[module CountPages tags="+{tag}"]]%%total%%[[/module]]"#,);
    let source = format!(
        "[https://e.test/ {} label]\n\n\
         [[[target|{} label]]]\n\n\
         [#toc {} label]\n\n\
         [[span title='{} label']]body[[/span]]\n\n\
         [https://e.test/{} label]\n\n\
         [#toc{} label]\n\n\
         [[[target {} suffix]]]\n\n\
         ##rgb(1,2,{count_only})|owned color body##\n\n\
         [[module CountPages tags=\"+{tag}\"]]ownedlive=%%total%%[[/module]]",
        hidden_module(owned_markers[0]),
        hidden_module(owned_markers[1]),
        hidden_module(owned_markers[2]),
        hidden_module(owned_markers[3]),
        hidden_module(owned_markers[4]),
        hidden_module(owned_markers[5]),
        hidden_module(owned_markers[6]),
    );
    let index_slug = "fixture-countpages-ftml-text-owner-index";
    create_listpages_test_page(
        &mut runner,
        site_id,
        index_slug,
        "Fixture CountPages FTML Text Owner Index",
        &source,
    )
    .await;
    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": index_slug,
            "details": {
                "compiled": true
            },
        }),
    )
    .expect("CountPages FTML text owner index should exist");
    let html = page
        .compiled_body_html
        .expect("CountPages FTML text owner index should include compiled HTML");

    assert!(
        html.contains("ownedlive=1"),
        "a CountPages module outside FTML-owned text must still execute:\n{html}",
    );
    for marker in owned_markers {
        assert!(
            html.contains(marker),
            "FTML-owned CountPages source should remain represented in rendered output for {marker}:\n{html}",
        );
        assert!(
            !html.contains(&format!("{marker}=1")),
            "CountPages must not execute inside an FTML-owned text construct for {marker}:\n{html}",
        );
    }
    assert!(
        html.contains("owned color body"),
        "the pinned-valid color construct should render its body:\n{html}",
    );
    assert!(
        !html.contains("rgb(1,2,1)"),
        "CountPages must not execute while FTML owns the color descriptor:\n{html}",
    );
}

#[tokio::test]
async fn countpages_preserves_runtime_unsafe_outer_heads_without_executing_inner_modules()
{
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-countpages-runtime-unsafe-head";
    let target_slug = "fixture-countpages-runtime-unsafe-head-target";
    let target_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        target_slug,
        "Fixture CountPages Runtime Unsafe Head Target",
        "Fixture CountPages runtime unsafe head target marker.",
    )
    .await;
    set_listpages_test_tags(&mut runner, site_id, target_slug, target_revision, &[tag])
        .await;

    let nested_module = |head: &str, marker: &str| {
        format!(
            "[[module CountPages {head}]]\n\
             {marker}outer=%%total%% <script>&\"'\n\
             [[module CountPages tags=\"+{tag}\"]]{marker}inner=%%total%%[[/module]]\n\
             [[/module]]",
        )
    };
    let cases = [
        (
            "ownedquote",
            nested_module(r#"name = "secret@site.example" wrapper=no"#, "ownedquote"),
        ),
        (
            "embeddedquote",
            nested_module(r#"name = "secret"wrapper="no""#, "embeddedquote"),
        ),
        (
            "escapedquote",
            nested_module(r#"name = "secret\" wrapper=no"#, "escapedquote"),
        ),
        (
            "unicodeseparator",
            nested_module("limit\\\n\u{00a0}=\"1\"", "unicodeseparator"),
        ),
    ];
    let source = format!(
        "{}\n\n{}\n\n{}\n\n{}\n\n\
         [[module CountPages tags=\"+{tag}\"]]nestedlive=%%total%%[[/module]]",
        cases[0].1, cases[1].1, cases[2].1, cases[3].1,
    );
    let index_slug = "fixture-countpages-runtime-unsafe-head-index";
    create_listpages_test_page(
        &mut runner,
        site_id,
        index_slug,
        "Fixture CountPages Runtime Unsafe Head Index",
        &source,
    )
    .await;
    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": index_slug,
            "details": {
                "compiled": true
            },
        }),
    )
    .expect("CountPages runtime unsafe head index should exist");
    let html = page
        .compiled_body_html
        .expect("CountPages runtime unsafe head index should include compiled HTML");

    assert!(
        html.contains("nestedlive=1"),
        "an outside CountPages module must still execute:\n{html}",
    );
    for (marker, _) in cases {
        for suffix in ["outer", "inner"] {
            assert!(
                html.contains(&format!("{marker}{suffix}=%%total%%")),
                "the original {marker} {suffix} module text must remain preserved:\n{html}",
            );
            assert!(
                !html.contains(&format!("{marker}{suffix}=1")),
                "neither the runtime-unsafe outer module nor its valid inner module may execute for {marker}:\n{html}",
            );
        }
    }
    assert_eq!(
        html.matches("&lt;script&gt;&amp;&quot;&#39;").count(),
        4,
        "every preserved unsafe outer module must restore authored text only after escaping:\n{html}",
    );
    assert!(
        !html.contains("<script>"),
        "preserved runtime-unsafe module syntax must stay inert:\n{html}",
    );
}

#[tokio::test]
async fn score_selectors_at_limit_render_listpages_normally() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let selectors_at_limit = r#" score=">=0""#.repeat(64);
    let list_tag = "verification-list-score-selector-limit";
    let list_head = format!(r#"tags="+{list_tag}" limit="20"{selectors_at_limit}"#);
    let target_slug = "fixture-list-score-selector-limit-target";
    let target_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        target_slug,
        "Fixture ListPages Score Selector Limit Target",
        "Fixture ListPages score selector limit marker.",
    )
    .await;
    set_listpages_test_tags(
        &mut runner,
        site_id,
        target_slug,
        target_revision,
        &[list_tag],
    )
    .await;
    let index_slug = "fixture-list-score-selector-limit-index";
    create_listpages_test_page(
        &mut runner,
        site_id,
        index_slug,
        "Fixture ListPages Score Selector Limit Index",
        &format!(
            "[[module ListPages {list_head}]]\nSCORE_SELECTOR_LIMIT_LIST=%%name%%\n[[/module]]"
        ),
    )
    .await;
    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": index_slug,
            "details": {
                "compiled": true
            },
        }),
    )
    .expect("ListPages score selector limit index should exist");
    let list_html = page
        .compiled_body_html
        .expect("ListPages score selector limit index should include compiled HTML");
    assert!(
        list_html.contains(&format!("SCORE_SELECTOR_LIMIT_LIST={target_slug}")),
        "ListPages selectors at the limit must still execute normally:\n{list_html}",
    );
}

#[tokio::test]
async fn score_selectors_at_limit_render_countpages_normally() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let selectors_at_limit = r#" score=">=0""#.repeat(64);
    let count_tag = "verification-count-score-selector-limit";
    let count_head = format!(r#"tags="+{count_tag}" limit="20"{selectors_at_limit}"#);
    let target_slug = "fixture-count-score-selector-limit-target";
    let target_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        target_slug,
        "Fixture CountPages Score Selector Limit Target",
        "Fixture CountPages score selector limit marker.",
    )
    .await;
    set_listpages_test_tags(
        &mut runner,
        site_id,
        target_slug,
        target_revision,
        &[count_tag],
    )
    .await;
    let index_slug = "fixture-count-score-selector-limit-index";
    create_listpages_test_page(
        &mut runner,
        site_id,
        index_slug,
        "Fixture CountPages Score Selector Limit Index",
        &format!(
            "[[module CountPages {count_head}]]\nSCORE_SELECTOR_LIMIT_COUNT=%%total%%\n[[/module]]"
        ),
    )
    .await;
    let page = run_endpoint!(
        runner,
        page_get,
        json!({
            "site_id": site_id,
            "page": index_slug,
            "details": {
                "compiled": true
            },
        }),
    )
    .expect("CountPages score selector limit index should exist");
    let count_html = page
        .compiled_body_html
        .expect("CountPages score selector limit index should include compiled HTML");
    assert!(
        count_html.contains("SCORE_SELECTOR_LIMIT_COUNT=1"),
        "CountPages selectors at the limit must still execute normally:\n{count_html}",
    );
}

#[tokio::test]
async fn page_query_parent_negative_antijoin_matches_exact_set() {
    const ROOT: &str = "fixture-parent-antijoin-root";
    const CHILD: &str = "fixture-parent-antijoin-child";
    const SECOND_CHILD: &str = "fixture-parent-antijoin-second-child";
    const UNPARENTED: &str = "fixture-parent-antijoin-unparented";
    const TAG: &str = "verification-parent-antijoin";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;

    for slug in [ROOT, CHILD, SECOND_CHILD, UNPARENTED] {
        let revision = create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            slug,
            "parent anti-join fixture",
        )
        .await;
        set_listpages_test_tags(&mut runner, site_id, slug, revision, &[TAG]).await;
    }
    for (child, parent) in [(CHILD, ROOT), (SECOND_CHILD, ROOT)] {
        set_listpages_test_parent(&mut runner, site_id, child, parent).await;
    }

    let all_tags = [Cow::Borrowed(TAG)];
    let parents = [Reference::Slug(Cow::Borrowed(ROOT))];
    macro_rules! page_query {
        ($page_parent:expr) => {
            PageQuery {
                current_page_id: 0,
                current_site_id: site_id,
                queried_site_id: Some(site_id),
                page_type: PageTypeSelector::All,
                categories: CategoriesSelector {
                    included_categories: IncludedCategories::All,
                    excluded_categories: &[],
                },
                tags: TagCondition {
                    any_present: &[],
                    all_present: &all_tags,
                    none_present: &[],
                    untagged: false,
                },
                page_parent: $page_parent,
                contains_outgoing_links: &[],
                creation_date: DateSelector::FromPresent {
                    start: OffsetDateTime::UNIX_EPOCH,
                },
                update_date: DateSelector::FromPresent {
                    start: OffsetDateTime::UNIX_EPOCH,
                },
                author: AuthorSelector::All,
                score: &[],
                votes: &[],
                offset: 0,
                name: None,
                slug: None,
                slugs: &[],
                data_form_fields: &[],
                order: None,
                candidate_limit: None,
                pagination: PaginationSelector::default(),
                fields: FoundPageFields {
                    slug: true,
                    ..Default::default()
                },
            }
        };
    }

    macro_rules! matched_slugs {
        ($selector:expr) => {{
            let pages = PageQueryService::find(runner.context(), page_query!($selector))
                .await
                .expect("parent selector query should succeed");
            let mut slugs = pages
                .pages
                .into_iter()
                .map(|row| row.slug.expect("slug field should be requested"))
                .collect::<Vec<_>>();
            slugs.sort();
            slugs
        }};
    }

    assert_eq!(
        matched_slugs!(PageParentSelector::NoParent),
        [ROOT.to_owned(), UNPARENTED.to_owned()],
        "parent=\"-\" must match exactly the pages with no live parent",
    );
    assert_eq!(
        matched_slugs!(PageParentSelector::HasParents(parents.to_vec())),
        [CHILD.to_owned(), SECOND_CHILD.to_owned()],
        "positive parent selector must match exactly the parented pages",
    );
    assert_eq!(
        matched_slugs!(PageParentSelector::All),
        [
            CHILD.to_owned(),
            ROOT.to_owned(),
            SECOND_CHILD.to_owned(),
            UNPARENTED.to_owned(),
        ],
        "no-selector control must match every fixture page",
    );
}

async fn create_author_scope_site(runner: &TestRunner, kind: &str, tag: &str) -> i64 {
    SiteService::create(
        runner.context(),
        deepwell::services::site::CreateSite {
            slug: format!("author-scope-{kind}-{tag}"),
            name: format!("Author scope {kind}"),
            tagline: String::new(),
            description: format!("Author scope {kind}"),
            default_page: None,
            layout: None,
            license: License::CcBySa40,
            locale: String::from("en"),
            ip_address: common::IP_ADDRESS,
            access_policy: Default::default(),
        },
        None,
    )
    .await
    .expect("author scope site should be created")
    .site_id
}

async fn create_author_scope_page(
    runner: &TestRunner,
    site_id: i64,
    slug: &str,
    user_id: i64,
) {
    PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: String::from("author scope fixture"),
            title: format!("Author scope {slug}"),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug: slug.to_owned(),
            layout: None,
            revision_comments: String::from("create author scope fixture"),
            user_id,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("author scope page should be created");
}

async fn authored_slugs(
    runner: &TestRunner,
    site_id: i64,
    user_ids: &[i64],
) -> Vec<String> {
    let pages = PageQueryService::find(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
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
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::Any {
                user_ids,
                wikidot_snapshot_names: &[],
            },
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: Some(OrderBySelector {
                property: OrderProperty::PageSlug,
                ascending: true,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(100),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("author query should succeed");

    let mut slugs = pages
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();
    slugs.sort();
    slugs
}

#[tokio::test]
async fn created_by_author_query_scopes_first_revision_authors_to_the_queried_site() {
    let runner = TestRunner::setup().await;
    let tag = uuid::Uuid::new_v4().simple().to_string();
    let queried_site_id = create_author_scope_site(&runner, "queried", &tag).await;
    let other_site_id = create_author_scope_site(&runner, "other", &tag).await;

    let queried_slugs = [
        format!("author-scope-queried-a-{tag}"),
        format!("author-scope-queried-b-{tag}"),
    ];
    for slug in &queried_slugs {
        create_author_scope_page(&runner, queried_site_id, slug, SAMPLE_USER_ID).await;
    }

    let other_slugs = [
        format!("author-scope-other-a-{tag}"),
        format!("author-scope-other-b-{tag}"),
        format!("author-scope-other-c-{tag}"),
    ];
    for slug in &other_slugs {
        create_author_scope_page(&runner, other_site_id, slug, ADMIN_USER_ID).await;
    }

    let mut expected_queried = queried_slugs.to_vec();
    expected_queried.sort();
    let mut expected_other = other_slugs.to_vec();
    expected_other.sort();

    assert_eq!(
        authored_slugs(&runner, queried_site_id, &[ADMIN_USER_ID]).await,
        Vec::<String>::new(),
        "a user with pages only on another site must not match on the queried site",
    );
    assert_eq!(
        authored_slugs(&runner, other_site_id, &[ADMIN_USER_ID]).await,
        expected_other,
        "a user with pages on the queried site must match exactly those pages",
    );
    assert_eq!(
        authored_slugs(&runner, queried_site_id, &[SAMPLE_USER_ID]).await,
        expected_queried,
        "site-local authorship must still match exactly the local pages",
    );
}

async fn authored_slugs_with_tags(
    runner: &TestRunner,
    site_id: i64,
    all_present: &[Cow<'_, str>],
    untagged: bool,
) -> Vec<String> {
    let found = PageQueryService::find(
        runner.context(),
        PageQuery {
            current_page_id: 0,
            current_site_id: site_id,
            queried_site_id: Some(site_id),
            page_type: PageTypeSelector::All,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present,
                none_present: &[],
                untagged,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::Any {
                user_ids: &[SAMPLE_USER_ID],
                wikidot_snapshot_names: &[],
            },
            score: &[],
            votes: &[],
            offset: 0,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: Some(OrderBySelector {
                property: OrderProperty::PageSlug,
                ascending: true,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: Some(100),
                ..Default::default()
            },
            fields: FoundPageFields {
                slug: true,
                ..Default::default()
            },
        },
    )
    .await
    .expect("created_by query with companion tag should succeed");
    found
        .pages
        .into_iter()
        .map(|page| page.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>()
}

#[tokio::test]
async fn created_by_with_no_match_companion_selector_returns_no_pages() {
    let runner = TestRunner::setup().await;
    let tag = uuid::Uuid::new_v4().simple().to_string();
    let site_id = create_author_scope_site(&runner, "cb-nomatch", &tag).await;
    let slug = format!("author-scope-cb-nomatch-{tag}");
    create_author_scope_page(&runner, site_id, &slug, SAMPLE_USER_ID).await;

    let no_match: [Cow<'static, str>; 1] =
        [Cow::Borrowed("zz-no-match-createdby-wave10")];
    assert_eq!(
        authored_slugs_with_tags(&runner, site_id, &no_match, false).await,
        Vec::<String>::new(),
        "a no-match companion selector must still return no pages under created_by",
    );
    assert_eq!(
        authored_slugs_with_tags(&runner, site_id, &[], true).await,
        vec![slug],
        "the same created_by selector must still return its authored page when a companion selector matches",
    );
}

async fn excluded_tag_query_results(
    runner: &TestRunner,
    site_id: i64,
    marker: &'static [Cow<'static, str>],
    none_present: &[Cow<'_, str>],
) -> (Vec<String>, Option<usize>) {
    let query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
        page_type: PageTypeSelector::All,
        categories: CategoriesSelector {
            included_categories: IncludedCategories::All,
            excluded_categories: &[],
        },
        tags: TagCondition {
            any_present: &[],
            all_present: marker,
            none_present,
            untagged: false,
        },
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: None,
        slug: None,
        slugs: &[],
        data_form_fields: &[],
        order: None,
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(100),
            ..Default::default()
        },
        fields: FoundPageFields {
            slug: true,
            ..Default::default()
        },
    };
    let found = PageQueryService::find(runner.context(), query.clone())
        .await
        .expect("excluded-tag query should succeed");
    let mut slugs = found
        .pages
        .into_iter()
        .map(|row| row.slug.expect("slug field should be requested"))
        .collect::<Vec<_>>();
    slugs.sort();
    let counted = PageQueryService::count_with_metadata(runner.context(), query)
        .await
        .expect("excluded-tag count should succeed");
    (slugs, counted.metadata.candidate_count)
}

#[tokio::test]
async fn excluded_tag_queries_keep_identical_rows_and_totals_at_k1024() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    const MARKER: &[Cow<'static, str>] =
        &[Cow::Borrowed("verification-excluded-tags-marker")];
    const HIT: &str = "verification-excluded-tags-hit";

    let keep_a = "verification-excluded-tags-keep-a";
    let drop_slug = "verification-excluded-tags-drop";
    let keep_b = "verification-excluded-tags-keep-b";
    for (slug, tags) in [
        (keep_a, vec![MARKER[0].as_ref()]),
        (drop_slug, vec![MARKER[0].as_ref(), HIT]),
        (keep_b, vec![MARKER[0].as_ref()]),
    ] {
        let revision =
            create_listpages_test_page(&mut runner, site_id, slug, slug, "marker body")
                .await;
        set_listpages_test_tags(&mut runner, site_id, slug, revision, &tags).await;
    }

    let mut expected_all =
        vec![keep_a.to_owned(), drop_slug.to_owned(), keep_b.to_owned()];
    expected_all.sort();
    let mut expected_keep = vec![keep_a.to_owned(), keep_b.to_owned()];
    expected_keep.sort();

    let none: Vec<Cow<'static, str>> = Vec::new();
    let one_miss: Vec<Cow<'static, str>> = vec![Cow::Borrowed("zzqf0000")];
    let one_hit: Vec<Cow<'static, str>> = vec![Cow::Borrowed(HIT)];
    let k1024_miss = (0..1024)
        .map(|i| Cow::Owned(format!("zzqf{i:04}")))
        .collect::<Vec<Cow<'static, str>>>();
    let mut k1024_hit = k1024_miss.clone();
    k1024_hit[512] = Cow::Owned(HIT.to_owned());
    k1024_hit[900] = Cow::Owned(HIT.to_owned());

    assert_eq!(
        excluded_tag_query_results(&runner, site_id, MARKER, &none).await,
        (expected_all.clone(), Some(3)),
        "K=0 baseline should return all three tagged pages",
    );
    assert_eq!(
        excluded_tag_query_results(&runner, site_id, MARKER, &one_miss).await,
        (expected_all.clone(), Some(3)),
        "K=1 non-matching token should match the K=0 baseline",
    );
    assert_eq!(
        excluded_tag_query_results(&runner, site_id, MARKER, &one_hit).await,
        (expected_keep.clone(), Some(2)),
        "K=1 matching token should exclude only the tagged page",
    );
    assert_eq!(
        excluded_tag_query_results(&runner, site_id, MARKER, &k1024_miss).await,
        (expected_all, Some(3)),
        "K=1024 non-matching tokens should match the K=0 baseline",
    );
    assert_eq!(
        excluded_tag_query_results(&runner, site_id, MARKER, &k1024_hit).await,
        (expected_keep.clone(), Some(2)),
        "K=1024 with a matching token should match the K=1 baseline",
    );
}
#[tokio::test]
async fn page_query_two_scalar_predicates_preserve_rows_and_totals() {
    const PREFIX: &str = "fixture-two-scalar-predicates";
    const A: &str = "fixture-two-scalar-predicates-a";
    const B: &str = "fixture-two-scalar-predicates-b";
    const C: &str = "fixture-two-scalar-predicates-c";

    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;

    for (slug, title) in [
        (A, "Two Scalar Predicates A"),
        (B, "Two Scalar Predicates B"),
        (C, "Two Scalar Predicates C"),
    ] {
        create_listpages_test_page(
            &mut runner,
            site_id,
            slug,
            title,
            "Two scalar predicate fixture.",
        )
        .await;
    }

    let a_id = listpages_test_page_id(&runner, site_id, A).await;
    let b_id = listpages_test_page_id(&runner, site_id, B).await;
    let c_id = listpages_test_page_id(&runner, site_id, C).await;
    set_stored_point_vote(&runner, a_id, 5).await;
    set_stored_point_vote(&runner, b_id, 5).await;
    set_stored_point_vote(&runner, c_id, -5).await;

    let transaction = runner.context().transaction();
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page_vote (from_wikidot, page_id, user_id, value) VALUES (false, $1, $2, 3)",
            [Value::from(b_id), Value::from(SAMPLE_USER_ID)],
        ))
        .await
        .expect("second stored point vote fixture should be inserted");
    let category_id = PageTable::find_by_id(a_id)
        .one(transaction)
        .await
        .expect("two scalar fixture category lookup should succeed")
        .expect("two scalar fixture page should exist")
        .page_category_id;
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            "INSERT INTO page (site_id, page_category_id, slug) SELECT $1, $2, $3 || '-' || value FROM generate_series(1, 513) AS value",
            [Value::from(site_id), Value::from(category_id), Value::from(PREFIX.to_owned())],
        ))
        .await
        .expect("site-wide two scalar probe fixtures should be inserted");

    let base_query = PageQuery {
        current_page_id: 0,
        current_site_id: site_id,
        queried_site_id: Some(site_id),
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
        page_parent: PageParentSelector::All,
        contains_outgoing_links: &[],
        creation_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        update_date: DateSelector::FromPresent {
            start: OffsetDateTime::UNIX_EPOCH,
        },
        author: AuthorSelector::All,
        score: &[],
        votes: &[],
        offset: 0,
        name: Some(Cow::Owned(format!("{PREFIX}-*"))),
        slug: None,
        slugs: &[],
        data_form_fields: &[],
        order: Some(OrderBySelector {
            property: OrderProperty::PageSlug,
            ascending: true,
        }),
        candidate_limit: None,
        pagination: PaginationSelector {
            limit: Some(1_000),
            ..PaginationSelector::default()
        },
        fields: FoundPageFields {
            slug: true,
            ..FoundPageFields::default()
        },
    };

    let positive_score = [ScoreSelector {
        score: QueryScoreValue::Integer(0),
        comparison: ComparisonOperation::GreaterThan,
    }];
    let more_than_one_vote = [ScoreSelector {
        score: QueryScoreValue::Integer(1),
        comparison: ComparisonOperation::GreaterThan,
    }];
    let any_vote = [ScoreSelector {
        score: QueryScoreValue::Integer(0),
        comparison: ComparisonOperation::GreaterThan,
    }];
    let admin_authors = [ADMIN_USER_ID];

    async fn assert_result(
        runner: &TestRunner,
        base: &PageQuery<'_>,
        score: &[ScoreSelector],
        votes: &[ScoreSelector],
        author: AuthorSelector<'_>,
        expected: &[&str],
    ) {
        let mut query = base.clone();
        query.score = score;
        query.votes = votes;
        query.author = author;
        let result = PageQueryService::find(runner.context(), query)
            .await
            .expect("two scalar predicate query should succeed");
        let slugs = result
            .pages
            .iter()
            .map(|page| page.slug.clone().expect("slug field should be requested"))
            .collect::<Vec<_>>();
        assert_eq!(slugs, expected, "combined predicate rows changed");
        assert_eq!(
            result.total(),
            expected.len(),
            "combined predicate total changed",
        );
    }

    assert_result(
        &runner,
        &base_query,
        &positive_score,
        &any_vote,
        AuthorSelector::All,
        &[A, B],
    )
    .await;
    assert_result(
        &runner,
        &base_query,
        &positive_score,
        &more_than_one_vote,
        AuthorSelector::All,
        &[B],
    )
    .await;
    assert_result(
        &runner,
        &base_query,
        &positive_score,
        &[],
        AuthorSelector::Any {
            user_ids: &admin_authors,
            wikidot_snapshot_names: &[],
        },
        &[A, B],
    )
    .await;
    assert_result(
        &runner,
        &base_query,
        &positive_score,
        &more_than_one_vote,
        AuthorSelector::Any {
            user_ids: &admin_authors,
            wikidot_snapshot_names: &[],
        },
        &[B],
    )
    .await;
}

#[tokio::test]
async fn page_query_rpc_round_trips_versioned_dto_subset_and_excludes_hidden_pages() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded SCP Wiki site should exist");
    let site_id = site.site.site_id;
    let tag = "verification-page-query-rpc-subset";

    let hidden_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        "_fixture-page-query-rpc-hidden",
        "Hidden RPC query target",
        "Hidden RPC query marker.",
    )
    .await;
    set_listpages_test_tags(
        &mut runner,
        site_id,
        "_fixture-page-query-rpc-hidden",
        hidden_revision,
        &[tag],
    )
    .await;

    let normal_revision = create_listpages_test_page(
        &mut runner,
        site_id,
        "fixture-page-query-rpc-normal",
        "Normal RPC query target",
        "Normal RPC query marker.",
    )
    .await;
    set_listpages_test_tags(
        &mut runner,
        site_id,
        "fixture-page-query-rpc-normal",
        normal_revision,
        &[tag],
    )
    .await;

    let payload = json!({
        "version": 1,
        "site_id": site_id,
        "category": { "included": ["_default"], "excluded": [] },
        "tags": { "any_present": [], "all_present": [tag], "none_present": [], "untagged": false },
        "order": { "property": "created_at", "ascending": false },
        "pagination": { "offset": 0, "limit": 10, "per_page": 10, "reversed": false }
    });
    let raw: &'static str = Box::leak(
        serde_json::to_string(&payload)
            .expect("request should serialize")
            .into_boxed_str(),
    );
    let find = deepwell::endpoints::page_query::page_query_find(
        runner.context(),
        jsonrpsee::types::Params::new(Some(raw)),
    )
    .await
    .expect("page_query_find should succeed");
    let find_value = serde_json::to_value(&find).expect("find response should serialize");
    assert_eq!(find_value["version"], 1);
    let pages = find_value["pages"]
        .as_array()
        .expect("pages should be an array");
    assert_eq!(
        pages.len(),
        1,
        "hidden page must be excluded by default: {find_value}"
    );
    assert_eq!(pages[0]["slug"], "fixture-page-query-rpc-normal");
    assert_eq!(pages[0]["title"], "Normal RPC query target");
    assert_eq!(pages[0]["site_id"], site_id);
    assert!(pages[0]["page_id"].is_i64());
    assert!(pages[0].get("score").is_none());
    assert!(pages[0].get("tags").is_none());

    let count_raw: &'static str = Box::leak(
        serde_json::to_string(&payload)
            .expect("request should serialize")
            .into_boxed_str(),
    );
    let count = deepwell::endpoints::page_query::page_query_count(
        runner.context(),
        jsonrpsee::types::Params::new(Some(count_raw)),
    )
    .await
    .expect("page_query_count should succeed");
    let count_value =
        serde_json::to_value(&count).expect("count response should serialize");
    assert_eq!(count_value["version"], 1);
    let metadata = count_value["metadata"]
        .as_object()
        .expect("metadata should be object");
    assert!(metadata.get("sql_limit_offset_applied").is_none());
    assert!(metadata.get("filtering_deferred_to_rust").is_none());
    assert!(metadata.get("ordering_deferred_to_rust").is_none());
    assert!(metadata.get("candidate_count").is_some());
    assert!(metadata.get("cap_exceeded").is_some());
    assert!(metadata.get("exact_count_safe").is_some());
}
