/*
 * services/page_pull_request/service/review_tests.rs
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
use crate::error::{exn_any_db_error, exn_any_error};
use crate::models::{page, page_category, page_revision, platform_setting, relation};
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    inserted_id_row, sample_category, sample_page, sample_revision, sample_site,
    sample_text,
};
use crate::services::page_revision::PageRevisionDiffLineKind;
use crate::services::relation::{PageAttributionKind, PageAttributionMetadata};
use crate::types::{RelationObjectType, RelationType, Resource};
use sea_orm::Value;
use std::fmt::Debug;
use std::net::Ipv4Addr;
use time::OffsetDateTime;

const SITE_ID: i64 = 1;
const PAGE_ID: i64 = 10;
const PROPOSER: i64 = 3;
const PAGE_AUTHOR: i64 = 7;
const STAFF: i64 = 8;
const PULL_REQUEST: &str = "FROM \"page_pull_request\"";
const UPDATE: &str = "UPDATE \"page_pull_request\"";
const INSERT: &str = "INSERT INTO \"page_pull_request\"";
const SITE: &str = "FROM \"site\" WHERE \"site\".";
const PAGE: [&str; 2] = ["FROM \"page\"", "\"page_id\" = 10"];
const MEMBER: [&str; 2] = ["FROM \"relation\"", "'member'"];
const CATEGORY: &str = "FROM \"page_category\"";
const REVISION: &str = "FROM \"page_revision\"";

fn pull_request() -> PagePullRequestModel {
    PagePullRequestModel {
        page_pull_request_id: 30,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        resolved_at: None,
        site_id: SITE_ID,
        page_id: PAGE_ID,
        author_user_id: PROPOSER,
        base_revision_id: 20,
        title: "Fix the typo".to_owned(),
        description: "It was wrong".to_owned(),
        proposed_title: "Better title".to_owned(),
        proposed_wikitext: "fixed source".to_owned(),
        proposed_comments: String::new(),
        status: PagePullRequestStatus::Open,
        reviewer_user_id: None,
        review_note: None,
        merged_revision_id: None,
        discussion_thread_id: None,
    }
}

fn relation_row(
    relation_type: RelationType,
    dest: (RelationObjectType, i64),
    from_id: i64,
    metadata: serde_json::Value,
) -> relation::Model {
    relation::Model {
        relation_id: 1,
        relation_type,
        dest_type: dest.0,
        dest_id: dest.1,
        from_type: RelationObjectType::User,
        from_id,
        metadata,
        created_by: from_id,
        created_at: OffsetDateTime::UNIX_EPOCH,
        overwritten_by: None,
        overwritten_at: None,
        deleted_by: None,
        deleted_at: None,
    }
}

fn failed_with<T: Debug>(result: Result<T>, error_type: ErrorType) -> bool {
    exn_any_error(&result.unwrap_err(), |error| error.error_type == error_type)
}

fn proposal() -> CreatePagePullRequest {
    CreatePagePullRequest {
        site_id: SITE_ID,
        page_id: PAGE_ID,
        author_user_id: PROPOSER,
        title: "  Fix the typo ".to_owned(),
        description: "It was wrong".to_owned(),
        proposed_title: "Better title".to_owned(),
        proposed_wikitext: "fixed source".to_owned(),
        proposed_comments: String::new(),
        discussion_thread_id: Some(50),
    }
}

async fn start_proposing(rules: TestDatabase) -> TestRuntime {
    let member = relation_row(
        RelationType::SiteMember,
        (RelationObjectType::Site, SITE_ID),
        PROPOSER,
        serde_json::Value::Null,
    );
    rules
        .rows(MEMBER, [member])
        .rows(PAGE, [sample_page()])
        .rows(
            CATEGORY,
            [page_category::Model {
                pull_requests_enabled: true,
                ..sample_category("_default")
            }],
        )
        .rows(REVISION, [sample_revision()])
        .rows("FROM \"text\"", [sample_text("source")])
        .rows(INSERT, [pull_request()])
        .start()
        .await
}

#[tokio::test]
async fn a_proposal_is_stored_open_with_a_trimmed_title_and_a_diff() {
    let runtime = start_proposing(TestDatabase::new()).await;
    let detail = PagePullRequestService::create(&runtime.ctx(), proposal())
        .await
        .unwrap();
    assert_eq!(detail.summary, PagePullRequestSummary::from(pull_request()));
    assert_eq!(detail.proposed_title, "Better title");
    assert_eq!(detail.proposed_wikitext, "fixed source");
    assert_eq!(
        detail
            .diff
            .iter()
            .map(|line| (line.kind, line.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (PageRevisionDiffLineKind::Removed, "source"),
            (PageRevisionDiffLineKind::Added, "fixed source"),
        ]
    );
    assert_eq!(
        runtime.count([INSERT, "'Fix the typo'", "'It was wrong'", "'open'"]),
        1
    );
    assert_eq!(
        runtime
            .assert_every_failure_is_reported(async |ctx| {
                PagePullRequestService::create(ctx, proposal()).await
            })
            .await,
        6
    );
}

#[tokio::test]
async fn proposals_that_may_not_be_made_are_not_stored() {
    let database = TestDatabase::new;
    let blank = CreatePagePullRequest {
        title: " \t".to_owned(),
        ..proposal()
    };
    let cases = [
        (database(), blank, ErrorType::BadRequest),
        (
            database().rows::<relation::Model>(MEMBER, []),
            proposal(),
            ErrorType::PermissionDenied,
        ),
        (
            database().rows(CATEGORY, [sample_category("_default")]),
            proposal(),
            ErrorType::PagePullRequestsDisabled,
        ),
        (
            database().rows(
                PAGE,
                [page::Model {
                    source_restricted: true,
                    ..sample_page()
                }],
            ),
            proposal(),
            ErrorType::PermissionDenied,
        ),
        (
            database().rows(
                PAGE,
                [page::Model {
                    latest_revision_id: None,
                    ..sample_page()
                }],
            ),
            proposal(),
            ErrorType::PageRevisionNotFound,
        ),
        (
            database().rows::<page_revision::Model>(REVISION, []),
            proposal(),
            ErrorType::PageRevisionNotFound,
        ),
    ];
    for (rules, proposal, error_type) in cases {
        let runtime = start_proposing(rules).await;
        let result = PagePullRequestService::create(&runtime.ctx(), proposal).await;
        assert!(failed_with(result, error_type));
        assert_eq!(runtime.count(INSERT), 0);
    }
}

fn lookup() -> GetPagePullRequest {
    GetPagePullRequest {
        site_id: SITE_ID,
        page_pull_request_id: 30,
    }
}

#[tokio::test]
async fn a_pull_request_is_shown_against_its_base_revision_if_that_still_exists() {
    let stored = || TestDatabase::new().rows(PULL_REQUEST, [pull_request()]);
    for (rules, expected) in [
        (stored(), vec!["source", "fixed source"]),
        (
            stored().rows::<page_revision::Model>(REVISION, []),
            vec!["fixed source"],
        ),
    ] {
        let runtime = start_proposing(rules).await;
        let detail = PagePullRequestService::get(&runtime.ctx(), lookup())
            .await
            .unwrap();
        assert_eq!(detail.summary, PagePullRequestSummary::from(pull_request()));
        assert_eq!(
            detail
                .diff
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            runtime.count([
                PULL_REQUEST,
                "\"site_id\" = 1",
                "\"page_pull_request_id\" = 30",
            ]),
            1
        );
    }

    let failed = start_proposing(stored())
        .await
        .assert_every_failure_is_reported(async |ctx| {
            PagePullRequestService::get(ctx, lookup()).await
        })
        .await;
    assert_eq!(failed, 3);
}

#[tokio::test]
async fn an_unknown_pull_request_is_not_found() {
    let runtime = start_proposing(TestDatabase::new()).await;
    assert!(failed_with(
        PagePullRequestService::get(&runtime.ctx(), lookup()).await,
        ErrorType::PagePullRequestNotFound,
    ));
}

#[tokio::test]
async fn listing_applies_the_given_filters_and_bounds_the_page_size() {
    let everything = ListPagePullRequests {
        site_id: SITE_ID,
        page_id: None,
        author_user_id: None,
        status: None,
        limit: None,
        offset: None,
    };
    let filtered = ListPagePullRequests {
        page_id: Some(PAGE_ID),
        author_user_id: Some(PROPOSER),
        status: Some(PagePullRequestStatus::Open),
        limit: Some(1000),
        offset: Some(40),
        ..everything.clone()
    };
    let empty_page = ListPagePullRequests {
        limit: Some(0),
        ..everything.clone()
    };
    let filters = [
        "\"page_id\" = 10",
        "\"author_user_id\" = 3",
        "\"status\" = 'open'",
    ];
    for (input, filter_count, bounds) in [
        (everything, 0, "LIMIT 50 OFFSET 0"),
        (filtered, 1, "LIMIT 200 OFFSET 40"),
        (empty_page, 0, "LIMIT 1 OFFSET 0"),
    ] {
        let runtime = TestDatabase::new()
            .rows(PULL_REQUEST, [pull_request()])
            .start()
            .await;
        let list = async |ctx: &ServiceContext<'_>| {
            PagePullRequestService::list(ctx, input.clone()).await
        };
        assert_eq!(
            list(&runtime.ctx()).await.unwrap(),
            [PagePullRequestSummary::from(pull_request())]
        );
        assert_eq!(runtime.count([PULL_REQUEST, bounds]), 1);
        for filter in filters {
            assert_eq!(runtime.count([PULL_REQUEST, filter]), filter_count);
        }
        assert_eq!(runtime.assert_every_failure_is_reported(list).await, 1);
    }
}

async fn start_reviewing(rules: TestDatabase) -> TestRuntime {
    let metadata = PageAttributionMetadata {
        attribution_type: PageAttributionKind::Author,
        attribution_date: OffsetDateTime::UNIX_EPOCH.date(),
    };
    let attribution = relation_row(
        RelationType::PageAttribution,
        (RelationObjectType::Page, PAGE_ID),
        PAGE_AUTHOR,
        serde_json::to_value(metadata).unwrap(),
    );
    rules
        .rows(UPDATE, [pull_request()])
        .rows(PULL_REQUEST, [pull_request()])
        .rows(PAGE, [sample_page()])
        .rows(["FROM \"relation\"", "'page-attribution'"], [attribution])
        .rows(SITE, [sample_site()])
        .start()
        .await
}

fn rejection(reviewer_user_id: i64) -> RejectPagePullRequest {
    RejectPagePullRequest {
        site_id: SITE_ID,
        page_pull_request_id: 30,
        reviewer_user_id,
        review_note: Some("Not needed".to_owned()),
    }
}

fn closing(actor_user_id: i64) -> ClosePagePullRequest {
    ClosePagePullRequest {
        site_id: SITE_ID,
        page_pull_request_id: 30,
        actor_user_id,
    }
}

fn merging() -> MergePagePullRequest {
    MergePagePullRequest {
        site_id: SITE_ID,
        page_pull_request_id: 30,
        reviewer_user_id: PAGE_AUTHOR,
        review_note: Some("Looks good".to_owned()),
        ip_address: Ipv4Addr::LOCALHOST.into(),
    }
}

#[tokio::test]
async fn the_page_author_and_staff_may_reject_a_pull_request() {
    for (rules, reviewer, condition) in [
        (TestDatabase::new(), PAGE_AUTHOR, "\"reviewer_user_id\" = 7"),
        (
            TestDatabase::new().grants([(Resource::Page, Action::BypassLock)]),
            STAFF,
            "\"reviewer_user_id\" = 8",
        ),
    ] {
        let runtime = start_reviewing(rules).await;
        let summary = PagePullRequestService::reject(&runtime.ctx(), rejection(reviewer))
            .await
            .unwrap();
        assert_eq!(summary.page_pull_request_id, 30);
        assert_eq!(
            runtime.count([
                UPDATE,
                "\"status\" = 'rejected'",
                "\"review_note\" = 'Not needed'",
                condition,
            ]),
            1
        );
        assert_eq!(runtime.count([UPDATE, "\"resolved_at\" = NULL"]), 0);
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                PagePullRequestService::reject(ctx, rejection(reviewer)).await
            })
            .await;
        assert!(failed >= 5, "{failed}");
    }
}

#[tokio::test]
async fn a_pull_request_is_closed_by_its_own_author_or_a_reviewer() {
    for (actor, page_lookups) in [(PROPOSER, false), (PAGE_AUTHOR, true)] {
        let runtime = start_reviewing(TestDatabase::new()).await;
        PagePullRequestService::close(&runtime.ctx(), closing(actor))
            .await
            .unwrap();
        assert_eq!(runtime.count([UPDATE, "\"status\" = 'closed'"]), 1);
        assert_eq!(runtime.count(PAGE) > 0, page_lookups);
    }

    let failed = start_reviewing(TestDatabase::new())
        .await
        .assert_every_failure_is_reported(async |ctx| {
            PagePullRequestService::close(ctx, closing(PAGE_AUTHOR)).await
        })
        .await;
    assert!(failed >= 5, "{failed}");
}

#[tokio::test]
async fn strangers_may_not_review_a_pull_request() {
    let runtime = start_reviewing(TestDatabase::new()).await;
    let ctx = runtime.ctx();
    let merging = MergePagePullRequest {
        reviewer_user_id: STAFF,
        ..merging()
    };
    for result in [
        PagePullRequestService::merge(&ctx, merging).await,
        PagePullRequestService::reject(&ctx, rejection(PROPOSER)).await,
        PagePullRequestService::close(&ctx, closing(STAFF)).await,
    ] {
        assert!(failed_with(result, ErrorType::PermissionDenied));
    }
    assert_eq!(runtime.count(UPDATE), 0);
}

#[tokio::test]
async fn a_resolved_pull_request_stays_as_it_is() {
    let runtime = start_reviewing(TestDatabase::new().rows(
        PULL_REQUEST,
        [PagePullRequestModel {
            status: PagePullRequestStatus::Merged,
            ..pull_request()
        }],
    ))
    .await;
    let ctx = runtime.ctx();
    for result in [
        PagePullRequestService::merge(&ctx, merging()).await,
        PagePullRequestService::reject(&ctx, rejection(PAGE_AUTHOR)).await,
        PagePullRequestService::close(&ctx, closing(PROPOSER)).await,
    ] {
        assert!(failed_with(result, ErrorType::PagePullRequestNotOpen));
    }
    assert_eq!(runtime.count(UPDATE), 0);
}

async fn start_merging(rules: TestDatabase) -> TestRuntime {
    let nothing_changed = || Value::from(false);
    start_reviewing(
        rules
            .rows(
                "INSERT INTO \"page_revision\"",
                [page_revision::Model {
                    revision_id: 21,
                    revision_number: 1,
                    ..sample_revision()
                }],
            )
            .rows("UPDATE \"page_revision\"", [sample_revision()])
            .rows("UPDATE \"page\"", [sample_page()])
            .rows(
                "INSERT INTO \"audit_log\"",
                [inserted_id_row("event_id", 1)],
            )
            .affects("INSERT INTO \"text\"", 1)
            .rows("\"text\".\"contents\" FROM", [sample_text("source")])
            .rows(REVISION, [sample_revision()])
            .rows::<page_category::Model>([CATEGORY, "\"top_bar_page\" ="], [])
            .rows(CATEGORY, [sample_category("_default")])
            .rows(
                "FROM \"page_vote\"",
                [row([("sum", Value::from(None::<i64>))])],
            )
            .rows(
                "AS external",
                [row([
                    ("present", nothing_changed()),
                    ("missing", nothing_changed()),
                    ("external", nothing_changed()),
                ])],
            )
            .rows("AS unchanged", [row([("unchanged", Value::from(true))])])
            .rows(
                ["FROM \"platform_setting\"", "'vandalism_scoring'"],
                [platform_setting::Model {
                    key: "vandalism_scoring".to_owned(),
                    value: serde_json::json!({ "enabled": false }),
                    updated_at: OffsetDateTime::UNIX_EPOCH,
                    updated_by: None,
                }],
            ),
    )
    .await
}

#[tokio::test]
async fn merging_edits_the_page_and_records_the_new_revision() {
    for (proposed_comments, comment) in [
        (" ", "'Merged proposed revision #30: Fix the typo'"),
        ("Typo", "'Typo'"),
    ] {
        let runtime = start_merging(TestDatabase::new().rows(
            PULL_REQUEST,
            [PagePullRequestModel {
                proposed_comments: proposed_comments.to_owned(),
                ..pull_request()
            }],
        ))
        .await;
        PagePullRequestService::merge(&runtime.ctx(), merging())
            .await
            .unwrap();
        assert_eq!(
            runtime.count(["INSERT INTO \"page_revision\"", comment, "'Better title'"]),
            1
        );
        assert_eq!(runtime.count(["INSERT INTO \"text\"", "'fixed source'"]), 1);
        assert_eq!(
            runtime.count([
                UPDATE,
                "\"status\" = 'merged'",
                "\"reviewer_user_id\" = 7",
                "\"review_note\" = 'Looks good'",
                "\"merged_revision_id\" = 21",
            ]),
            1
        );
    }
}

#[tokio::test]
async fn merging_a_proposal_that_changes_nothing_keeps_the_latest_revision() {
    let runtime = start_merging(TestDatabase::new().rows(
        PULL_REQUEST,
        [PagePullRequestModel {
            proposed_title: sample_revision().title,
            proposed_wikitext: "source".to_owned(),
            ..pull_request()
        }],
    ))
    .await;
    PagePullRequestService::merge(&runtime.ctx(), merging())
        .await
        .unwrap();
    assert_eq!(runtime.count("INSERT INTO \"page_revision\""), 0);
    assert_eq!(
        runtime.count([
            UPDATE,
            "\"status\" = 'merged'",
            "\"merged_revision_id\" = 20",
        ]),
        1
    );
}

#[tokio::test]
async fn a_failed_merge_is_reported() {
    for (broken, updates) in [("FROM \"page_lock\"", 0), (UPDATE, 1)] {
        let runtime = start_merging(TestDatabase::new().fails(broken)).await;
        let error = PagePullRequestService::merge(&runtime.ctx(), merging())
            .await
            .unwrap_err();
        assert!(exn_any_db_error(&error, |_| true));
        assert!(exn_any_error(&error, |error| {
            error.message == "failed to merge page pull request"
        }));
        assert_eq!(runtime.count(UPDATE), updates);
    }
}

#[tokio::test]
async fn a_page_without_revisions_cannot_receive_a_merge() {
    let runtime = start_merging(TestDatabase::new().rows(
        PAGE,
        [page::Model {
            latest_revision_id: None,
            ..sample_page()
        }],
    ))
    .await;
    assert!(failed_with(
        PagePullRequestService::merge(&runtime.ctx(), merging()).await,
        ErrorType::PageRevisionNotFound,
    ));
    assert_eq!(runtime.count(UPDATE), 0);
}
