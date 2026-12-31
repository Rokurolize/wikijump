/*
 * services/link/service/database_tests.rs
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

use super::*;
use crate::error::exn_any_error;
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::sample_page;
use crate::services::link::{BrokenLinkEntry, BrokenLinkReason, PageUsageWarningKind};
use time::OffsetDateTime;

const LINK_TYPES: [Option<&[ConnectionType]>; 2] = [
    None,
    Some(&[ConnectionType::Link, ConnectionType::Redirect]),
];

fn connection() -> page_connection::Model {
    page_connection::Model {
        from_page_id: 10,
        to_page_id: 11,
        connection_type: ConnectionType::Link,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        count: 1,
    }
}

fn missing_connection() -> page_connection_missing::Model {
    page_connection_missing::Model {
        from_page_id: 10,
        to_site_id: 1,
        to_page_slug: "wanted".to_owned(),
        connection_type: ConnectionType::Link,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        count: 2,
    }
}

fn external_link() -> PageLinkModel {
    PageLinkModel {
        page_id: 10,
        url: "https://example.org/".to_owned(),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        count: 3,
    }
}

fn missing_file() -> page_file_missing::Model {
    page_file_missing::Model {
        from_page_id: 10,
        to_site_id: 1,
        to_page_slug: "scp-173".to_owned(),
        file_name: "statue.jpg".to_owned(),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        count: 1,
    }
}

fn stored_links() -> TestDatabase {
    TestDatabase::new()
        .rows("FROM \"page_connection\"", [connection()])
        .rows("FROM \"page_connection_missing\"", [missing_connection()])
        .rows("FROM \"page_link\"", [external_link()])
}

fn changed_links(present: bool, missing: bool, external: bool) -> TestDatabase {
    TestDatabase::new().rows(
        "AS external",
        [row([
            ("present", Value::from(present)),
            ("missing", Value::from(missing)),
            ("external", Value::from(external)),
        ])],
    )
}

#[tokio::test]
async fn links_from_a_page_cover_present_absent_and_external_targets() {
    let runtime = stored_links().start().await;
    let links = LinkService::get_from(&runtime.ctx(), 10).await.unwrap();
    assert_eq!(links.present, [connection()]);
    assert_eq!(links.absent, [missing_connection()]);
    assert_eq!(links.external, [external_link()]);
    assert_eq!(runtime.count("\"from_page_id\" = 10"), 2);
    assert_eq!(runtime.count("\"page_link\".\"page_id\" = 10"), 1);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            LinkService::get_from(ctx, 10).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn connections_from_a_page_are_limited_to_the_requested_types() {
    for types in LINK_TYPES {
        let runtime = stored_links().start().await;
        let connections = LinkService::get_connections_from(&runtime.ctx(), 10, types)
            .await
            .unwrap();
        assert_eq!(connections.present, [connection()]);
        assert_eq!(connections.absent, [missing_connection()]);
        assert_eq!(runtime.count("\"from_page_id\" = 10"), 2);
        let limited = runtime.count(["\"connection_type\" IN (", "'link'", "'redirect'"]);
        assert_eq!(limited, 2 * usize::from(types.is_some()));

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                LinkService::get_connections_from(ctx, 10, types).await
            })
            .await;
        assert_eq!(failed, 2);
    }
}

#[tokio::test]
async fn links_to_a_page_are_limited_to_the_requested_types() {
    for types in LINK_TYPES {
        let runtime = stored_links().start().await;
        let links = LinkService::get_to(&runtime.ctx(), 11, types)
            .await
            .unwrap();
        assert_eq!(links.connections, [connection()]);
        assert_eq!(runtime.count("\"to_page_id\" = 11"), 1);
        let limited = runtime.count(["\"connection_type\" IN (", "'link'", "'redirect'"]);
        assert_eq!(limited, usize::from(types.is_some()));

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                LinkService::get_to(ctx, 11, types).await
            })
            .await;
        assert_eq!(failed, 1);
    }
}

#[tokio::test]
async fn links_to_a_missing_page_are_limited_to_the_requested_types() {
    for types in LINK_TYPES {
        let runtime = stored_links().start().await;
        let links = LinkService::get_to_missing(&runtime.ctx(), 1, "wanted", types)
            .await
            .unwrap();
        assert_eq!(links.connections, [missing_connection()]);
        assert_eq!(
            runtime.count(["\"to_site_id\" = 1", "\"to_page_slug\" = 'wanted'"]),
            1,
        );
        let limited = runtime.count(["\"connection_type\" IN (", "'link'", "'redirect'"]);
        assert_eq!(limited, usize::from(types.is_some()));

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                LinkService::get_to_missing(ctx, 1, "wanted", types).await
            })
            .await;
        assert_eq!(failed, 2);
    }
}

#[tokio::test]
async fn missing_links_to_a_page_that_exists_are_refused() {
    let runtime = stored_links()
        .rows("FROM \"page\"", [sample_page()])
        .start()
        .await;
    let error = LinkService::get_to_missing(&runtime.ctx(), 1, "sample", None)
        .await
        .unwrap_err();
    assert!(exn_any_error(&error, |error| {
        matches!(error.error_type, ErrorType::PageLink)
            && error.message.contains("'sample' that exists")
    }));
    assert_eq!(runtime.count("FROM \"page_connection_missing\""), 0);
}

#[tokio::test]
async fn external_links_from_a_page_are_listed() {
    let runtime = stored_links().start().await;
    let output = LinkService::get_external_from(&runtime.ctx(), 10)
        .await
        .unwrap();
    assert_eq!(output.links, [external_link()]);
    assert_eq!(runtime.count("\"page_link\".\"page_id\" = 10"), 1);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            LinkService::get_external_from(ctx, 10).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn pages_linking_to_an_external_url_are_listed_for_one_site() {
    let url = "https://example.org/";
    let runtime = stored_links().start().await;
    let output = LinkService::get_external_to(&runtime.ctx(), 1, url)
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(output).unwrap(),
        serde_json::json!({
            "links": [{
                "created_at": "1970-01-01T00:00:00Z",
                "updated_at": null,
                "page_id": 10,
                "count": 3,
            }],
        }),
    );
    let filter = [
        "\"page_link\".\"url\" = 'https://example.org/'",
        "\"page\".\"site_id\" = 1",
    ];
    assert_eq!(runtime.count(filter), 1);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            LinkService::get_external_to(ctx, 1, url).await
        })
        .await;
    assert_eq!(failed, 1);
}

#[tokio::test]
async fn usage_counts_from_the_database_decide_the_warnings() {
    let runtime = TestDatabase::new()
        .rows(
            "AS descendant_count",
            [row([
                ("inclusion_count", Value::from(30_i64)),
                ("component_usage_count", Value::from(-1_i64)),
                ("descendant_count", Value::from(50_i64)),
            ])],
        )
        .start()
        .await;
    let assess = async |ctx: &ServiceContext<'_>| {
        LinkService::get_page_usage_warnings(
            ctx,
            1,
            10,
            "component:box",
            PageUsageWarningThresholds::default(),
            Some(&[PageUsageAction::Edit]),
        )
        .await
    };
    let assessment = assess(&runtime.ctx()).await.unwrap();
    assert_eq!(
        assessment.metrics,
        PageUsageMetrics {
            inclusion_count: 30,
            component_usage_count: 0,
            descendant_count: 50,
            is_component_or_template: true,
        },
    );
    let kinds = assessment.warnings.iter().map(|warning| warning.kind);
    assert_eq!(
        kinds.collect::<Vec<_>>(),
        [
            PageUsageWarningKind::HighInclusionEdit,
            PageUsageWarningKind::HighComponentUsage,
            PageUsageWarningKind::HighDescendantCountAutoLock,
        ],
    );
    assert!(assessment.should_auto_lock);
    let scope = ["pp.parent_page_id = 10", "child_page.site_id = 1"];
    assert_eq!(runtime.count(scope), 1);

    assert_eq!(runtime.assert_every_failure_is_reported(assess).await, 1);
}

#[tokio::test]
async fn a_page_without_usage_counts_gets_no_warning() {
    let runtime = TestDatabase::new().start().await;
    let assessment = LinkService::get_page_usage_warnings(
        &runtime.ctx(),
        1,
        10,
        "sample",
        PageUsageWarningThresholds::default(),
        None,
    )
    .await
    .unwrap();
    assert_eq!(assessment.metrics, PageUsageMetrics::default());
    assert!(assessment.warnings.is_empty());
    assert!(!assessment.should_auto_lock);
}

#[tokio::test]
async fn changed_links_are_counted_and_replace_the_stored_ones() {
    let url = "https://wiki.example/sample";
    let backlinks = Backlinks {
        internal_links: vec![PageRef::page_only("sample")],
        external_links: vec![url.into(), url.into()],
        ..Default::default()
    };
    let runtime = changed_links(true, true, true)
        .rows(
            "FROM \"site_domain\"",
            [row([
                ("0", Value::from("wiki.example")),
                ("1", Value::from(1_i64)),
                ("2", Value::from(false)),
                ("3", Value::from("test-site")),
            ])],
        )
        .rows("FROM \"page\"", [sample_page()])
        .start()
        .await;
    let update = async |ctx: &ServiceContext<'_>| {
        LinkService::update(ctx, 1, 10, &backlinks, Some(PageRef::page_only("gone")))
            .await
    };
    update(&runtime.ctx()).await.unwrap();

    let present = "unnest(ARRAY [10]::BIGINT[], ARRAY ['link']::connection_type[], ARRAY [3]::INTEGER[])";
    let missing = "unnest(ARRAY [1]::BIGINT[], ARRAY ['gone']::TEXT[], ARRAY ['redirect']::connection_type[], ARRAY [1]::INTEGER[])";
    let external =
        "unnest(ARRAY ['https://wiki.example/sample']::TEXT[], ARRAY [2]::INTEGER[])";
    assert_eq!(
        runtime.count(["AS external", present, missing, external]),
        1
    );
    for (insert, delete, values) in [
        (
            "INSERT INTO page_connection (",
            "DELETE FROM page_connection AS",
            present,
        ),
        (
            "INSERT INTO page_connection_missing (",
            "DELETE FROM page_connection_missing AS",
            missing,
        ),
        (
            "INSERT INTO page_link (",
            "DELETE FROM page_link AS",
            external,
        ),
    ] {
        assert_eq!(runtime.count([insert, "SELECT 10, ", values]), 1);
        assert_eq!(runtime.count([delete, "_id = 10", values]), 1);
    }

    assert_eq!(runtime.assert_every_failure_is_reported(update).await, 9);
}

#[tokio::test]
async fn only_the_kind_of_link_that_changed_is_written() {
    for (present, missing, external, insert, delete) in [
        (
            true,
            false,
            false,
            "INSERT INTO page_connection (",
            "DELETE FROM page_connection AS",
        ),
        (
            false,
            true,
            false,
            "INSERT INTO page_connection_missing (",
            "DELETE FROM page_connection_missing AS",
        ),
        (
            false,
            false,
            true,
            "INSERT INTO page_link (",
            "DELETE FROM page_link AS",
        ),
    ] {
        let runtime = changed_links(present, missing, external).start().await;
        LinkService::update(&runtime.ctx(), 1, 10, &Backlinks::default(), None)
            .await
            .unwrap();
        assert_eq!(runtime.count([insert, "unnest('{}'::"]), 1);
        assert_eq!(runtime.count([delete, "unnest('{}'::"]), 1);
        assert_eq!(runtime.count("INSERT INTO"), 1);
        assert_eq!(runtime.count("DELETE FROM"), 1);
    }
}

#[tokio::test]
async fn unchanged_links_are_not_written() {
    let runtime = changed_links(false, false, false).start().await;
    LinkService::update(&runtime.ctx(), 1, 10, &Backlinks::default(), None)
        .await
        .unwrap();
    assert_eq!(runtime.count("AS external"), 1);
    assert_eq!(runtime.count("INSERT INTO"), 0);
    assert_eq!(runtime.count("DELETE FROM"), 0);
}

#[tokio::test]
async fn links_are_not_written_when_the_comparison_has_no_result() {
    let runtime = TestDatabase::new().start().await;
    let error = LinkService::update(&runtime.ctx(), 1, 10, &Backlinks::default(), None)
        .await
        .unwrap_err();
    assert!(exn_any_error(&error, |error| {
        error.message == "failed to compare outgoing links"
    }));
    assert_eq!(runtime.count("INSERT INTO"), 0);
}

#[tokio::test]
async fn files_missing_from_rendered_html_are_recorded() {
    let runtime = TestDatabase::new()
        .rows("AS unchanged", [row([("unchanged", Value::from(false))])])
        .start()
        .await;
    let update = async |ctx: &ServiceContext<'_>| {
        let html = r#"<img src="/local--files/scp-173/statue.jpg">"#;
        LinkService::update_missing_files(ctx, 1, 10, "test-site", html).await
    };
    update(&runtime.ctx()).await.unwrap();
    let values = "unnest(ARRAY [1]::BIGINT[], ARRAY ['scp-173']::TEXT[], ARRAY ['statue.jpg']::TEXT[], ARRAY [1]::INTEGER[])";
    assert_eq!(runtime.count(["INSERT INTO page_file_missing", values]), 1);
    assert_eq!(runtime.assert_every_failure_is_reported(update).await, 4);
}

#[tokio::test]
async fn a_file_that_now_exists_is_no_longer_missing() {
    let runtime = TestDatabase::new().start().await;
    let clear = async |ctx: &ServiceContext<'_>| {
        LinkService::clear_missing_file_target(ctx, 1, "SCP 173", "statue.jpg").await
    };
    clear(&runtime.ctx()).await.unwrap();
    let deleted = [
        "DELETE FROM \"page_file_missing\"",
        "\"to_site_id\" = 1",
        "\"to_page_slug\" = 'scp-173'",
        "\"file_name\" = 'statue.jpg'",
    ];
    assert_eq!(runtime.count(deleted), 1);
    assert_eq!(runtime.assert_every_failure_is_reported(clear).await, 1);
}

#[tokio::test]
async fn missing_files_are_found_by_source_target_and_site() {
    let runtime = TestDatabase::new()
        .rows("FROM \"page_file_missing\"", [missing_file()])
        .start()
        .await;
    let ctx = runtime.ctx();
    let from = LinkService::get_missing_files_from(&ctx, 10).await.unwrap();
    assert_eq!(from.files, [missing_file()]);
    assert_eq!(runtime.count("\"from_page_id\" = 10"), 1);

    let slug = "\"to_page_slug\" = 'scp-173'";
    for (name, named) in [(None, 0), (Some("statue.jpg"), 1)] {
        let to = LinkService::get_missing_files_to(&ctx, 1, "SCP 173", name)
            .await
            .unwrap();
        assert_eq!(to.files, [missing_file()]);
        assert_eq!(runtime.count([slug, "\"file_name\" = 'statue.jpg'"]), named);
    }
    assert_eq!(runtime.count(["\"to_site_id\" = 1", slug]), 2);

    let site = LinkService::get_missing_files_for_site(&ctx, 1)
        .await
        .unwrap();
    assert_eq!(site.files, [missing_file()]);
    assert_eq!(runtime.count("\"to_site_id\" = 1"), 3);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            LinkService::get_missing_files_from(ctx, 10).await?;
            LinkService::get_missing_files_to(ctx, 1, "scp-173", None).await?;
            LinkService::get_missing_files_for_site(ctx, 1).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn links_to_pages_that_never_existed_are_broken() {
    let runtime = stored_links()
        .rows(["FROM \"page\"", "\"deleted_at\" IS NULL"], [sample_page()])
        .rows(
            "FROM \"page_revision\"",
            [row([
                ("0", Value::from(10_i64)),
                ("1", Value::from("Sample title")),
            ])],
        )
        .start()
        .await;
    let detect = async |ctx: &ServiceContext<'_>| {
        let input = GetBrokenLinks {
            site_id: 1,
            page: None,
            connection_types: None,
            since: None,
            include_never_existed: true,
            limit: None,
            offset: None,
        };
        LinkService::get_broken_links(ctx, input).await
    };
    let output = detect(&runtime.ctx()).await.unwrap();
    assert_eq!(
        output,
        GetBrokenLinksOutput {
            broken_links: vec![BrokenLinkEntry {
                from_page_id: 10,
                from_page_slug: "sample".to_owned(),
                from_page_title: "Sample title".to_owned(),
                target_site_id: 1,
                target_slug: "wanted".to_owned(),
                connection_type: ConnectionType::Link,
                count: 2,
                reason: BrokenLinkReason::TargetMissing,
                broken_at: None,
            }],
            total: 1,
        },
    );
    assert_eq!(runtime.assert_every_failure_is_reported(detect).await, 7);
}

#[tokio::test]
async fn forum_thread_backlinks_are_replaced_with_the_threads_that_exist() {
    let backlinks = Backlinks {
        internal_links: vec![PageRef {
            site: None,
            page: "forum/t-43".to_owned(),
            extra: None,
        }],
        ..Default::default()
    };
    let runtime = TestDatabase::new()
        .affects("DELETE FROM \"forum_thread_backlink\"", 1)
        .rows(
            "INSERT INTO \"forum_thread_backlink\"",
            [forum_thread_backlink::Model {
                site_id: 1,
                page_id: 10,
                forum_thread_id: 42,
            }],
        )
        .rows(
            "FROM \"forum_thread_backlink\"",
            [row([("0", Value::from(1_i64)), ("1", Value::from(5_i64))])],
        )
        .rows("FROM \"forum_thread\"", [row([("0", Value::from(42_i64))])])
        .start()
        .await;
    let update = async |ctx: &ServiceContext<'_>| {
        let html = r#"<a href="/forum/t-42/title">thread</a>"#;
        LinkService::update_forum_thread_backlinks(ctx, 1, 10, html, &backlinks).await
    };
    update(&runtime.ctx()).await.unwrap();
    let looked_up = [
        "FROM \"forum_thread\"",
        "\"site_id\" = 1",
        "\"deleted_at\" IS NULL",
        "\"forum_thread_id\" IN (42, 43)",
    ];
    assert_eq!(runtime.count(looked_up), 1);
    let deleted = ["DELETE FROM \"forum_thread_backlink\"", "\"page_id\" = 10"];
    assert_eq!(runtime.count(deleted), 1);
    let inserted = [
        "INSERT INTO \"forum_thread_backlink\"",
        "VALUES (1, 10, 42)",
    ];
    assert_eq!(runtime.count(inserted), 1);

    assert_eq!(runtime.assert_every_failure_is_reported(update).await, 4);
}

#[tokio::test]
async fn forum_thread_backlinks_are_written_only_when_they_differ() {
    for (stored, html, deletes) in [
        (Some(42_i64), "", 1),
        (Some(42), r#"<a href="/forum/t-42">thread</a>"#, 0),
        (None, "", 0),
    ] {
        let stored =
            stored.map(|id| row([("0", Value::from(1_i64)), ("1", Value::from(id))]));
        let runtime = TestDatabase::new()
            .rows("SELECT \"forum_thread_backlink\"", stored)
            .rows("FROM \"forum_thread\"", [row([("0", Value::from(42_i64))])])
            .start()
            .await;
        LinkService::update_forum_thread_backlinks(
            &runtime.ctx(),
            1,
            10,
            html,
            &Backlinks::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            runtime.count("DELETE FROM \"forum_thread_backlink\""),
            deletes
        );
        assert_eq!(runtime.count("INSERT INTO"), 0);
    }
}

#[tokio::test]
async fn pages_linking_to_a_forum_thread_are_listed_by_slug() {
    let runtime = TestDatabase::new()
        .rows(
            "FROM \"forum_thread_backlink\"",
            [row([
                ("page_id", Value::from(10_i64)),
                ("slug", Value::from("sample")),
            ])],
        )
        .start()
        .await;
    let output = LinkService::get_forum_thread_backlinks(&runtime.ctx(), 1, 42)
        .await
        .unwrap();
    assert_eq!(
        output,
        GetForumThreadBacklinksOutput {
            forum_thread_id: 42,
            pages: vec![ForumThreadBacklinkEntry {
                page_id: 10,
                slug: "sample".to_owned(),
                title: "sample".to_owned(),
            }],
        },
    );
    let query = [
        "\"forum_thread_id\" = 42",
        "\"page\".\"deleted_at\" IS NULL",
        "ORDER BY \"page\".\"slug\" ASC",
    ];
    assert_eq!(runtime.count(query), 1);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            LinkService::get_forum_thread_backlinks(ctx, 1, 42).await
        })
        .await;
    assert_eq!(failed, 1);
}
