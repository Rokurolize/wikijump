/*
 * services/page_draft/service/lifecycle_tests.rs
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
use crate::models::{page_category, page_pull_request, relation, site};
use crate::services::context::RequestContext;
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site, sample_text,
};
use crate::types::{PagePullRequestStatus, RelationObjectType, RelationType};
use sea_orm::MockRow;

const SITE_ID: i64 = 1;
const PAGE_ID: i64 = 10;
const USER_ID: i64 = 3;
const SITE: &str = "FROM \"site\" WHERE \"site\".";
const PAGE: [&str; 2] = ["FROM \"page\"", "\"page_id\" = 10"];
const DRAFT: &str = "FROM \"page_draft\"";
const INSERT_DRAFT: &str = "INSERT INTO \"page_draft\"";
const UPDATE_DRAFT: &str = "UPDATE \"page_draft\"";
const DELETE_DRAFT: &str = "DELETE FROM \"page_draft\"";
const INSERT_PULL_REQUEST: &str = "INSERT INTO \"page_pull_request\"";

fn draft(page_id: Option<i64>, slug: &str) -> PageDraftModel {
    PageDraftModel {
        page_draft_id: 40,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        site_id: SITE_ID,
        page_id,
        user_id: USER_ID,
        slug: slug.to_owned(),
        title: "Stored title".to_owned(),
        wikitext: "stored text".to_owned(),
        comments: "stored comment".to_owned(),
        author_note: "stored note".to_owned(),
        is_suggestion: true,
        expires_at: None,
    }
}

fn input(page_id: Option<i64>, slug: &str) -> SavePageDraft {
    SavePageDraft {
        site_id: SITE_ID,
        user_id: USER_ID,
        page_id,
        slug: slug.to_owned(),
        title: "New title".to_owned(),
        wikitext: "new text".to_owned(),
        comments: String::new(),
        author_note: String::new(),
        is_suggestion: false,
    }
}

fn identity(page_id: Option<i64>) -> PageDraftIdentity {
    PageDraftIdentity {
        site_id: SITE_ID,
        user_id: USER_ID,
        page_id,
        slug: "Sample".to_owned(),
    }
}

async fn start(rules: TestDatabase) -> TestRuntime {
    rules
        .rows(PAGE, [sample_page()])
        .rows(SITE, [sample_site()])
        .rows("FROM \"page_category\"", [sample_category("_default")])
        .rows(UPDATE_DRAFT, [draft(Some(PAGE_ID), "sample")])
        .rows(INSERT_DRAFT, [draft(None, "fresh-page")])
        .request(RequestContext {
            user_id: Some(USER_ID),
            site_id: Some(SITE_ID),
            ..Default::default()
        })
        .start()
        .await
}

fn editor() -> TestDatabase {
    TestDatabase::new().grants([(Resource::Page, Action::Edit)])
}

#[tokio::test]
async fn saving_again_replaces_the_stored_draft_and_renews_its_expiry() {
    let runtime = start(
        editor()
            .rows(
                SITE,
                [site::Model {
                    draft_expiry_days: Some(7),
                    ..sample_site()
                }],
            )
            .rows(DRAFT, [draft(Some(PAGE_ID), "sample")]),
    )
    .await;
    let saved = PageDraftService::save(&runtime.ctx(), input(Some(PAGE_ID), "Sample"))
        .await
        .unwrap();
    assert_eq!(saved.page_draft_id, 40);
    assert_eq!(
        runtime.count([
            UPDATE_DRAFT,
            "\"title\" = 'New title'",
            "\"wikitext\" = 'new text'",
            "\"page_draft_id\" = 40",
        ]),
        1
    );
    assert_eq!(runtime.count([UPDATE_DRAFT, "\"expires_at\" = NULL"]), 0);
    assert_eq!(runtime.count(INSERT_DRAFT), 0);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageDraftService::save(ctx, input(Some(PAGE_ID), "Sample")).await
        })
        .await;
    assert!(failed >= 6, "{failed}");
}

#[tokio::test]
async fn the_first_draft_of_a_new_page_is_stored_under_its_normalized_slug() {
    let runtime =
        start(TestDatabase::new().grants([(Resource::Page, Action::Create)])).await;
    let saved = PageDraftService::save(&runtime.ctx(), input(None, "Fresh Page"))
        .await
        .unwrap();
    assert_eq!(saved.slug, "fresh-page");
    assert_eq!(
        runtime.count([INSERT_DRAFT, "'fresh-page'", "'New title'"]),
        1
    );
    assert_eq!(runtime.count(UPDATE_DRAFT), 0);

    let failed = runtime
        .assert_every_failure_is_reported(async |ctx| {
            PageDraftService::save(ctx, input(None, "Fresh Page")).await
        })
        .await;
    assert!(failed >= 5, "{failed}");
}

#[tokio::test]
async fn a_site_admin_may_draft_the_reserved_admin_page() {
    let runtime = start(TestDatabase::new().grants([
        (Resource::Site, Action::Edit),
        (Resource::Page, Action::Create),
    ]))
    .await;
    PageDraftService::save(&runtime.ctx(), input(None, "_admin"))
        .await
        .unwrap();
    assert_eq!(runtime.count([INSERT_DRAFT, "'_admin'"]), 1);
}

#[tokio::test]
async fn refused_drafts_are_not_written() {
    let denied = "user does not have permission to save a page draft";
    let cases = [
        (
            editor().rows(
                SITE,
                [site::Model {
                    drafts_enabled: false,
                    ..sample_site()
                }],
            ),
            input(Some(PAGE_ID), "sample"),
            ErrorType::PageDraftDisabled,
            "page drafts are disabled on this site",
        ),
        (
            editor(),
            input(Some(PAGE_ID), " "),
            ErrorType::PageSlugEmpty,
            "cannot save a page draft with an empty slug",
        ),
        (
            editor(),
            input(None, "_admin"),
            ErrorType::PermissionDenied,
            denied,
        ),
        (
            editor(),
            input(Some(99), "sample"),
            ErrorType::PermissionDenied,
            "cannot save a draft for an unavailable page",
        ),
        (
            editor(),
            input(Some(PAGE_ID), "renamed"),
            ErrorType::PermissionDenied,
            "page draft identity does not match its target page",
        ),
        (
            TestDatabase::new(),
            input(Some(PAGE_ID), "sample"),
            ErrorType::PermissionDenied,
            denied,
        ),
        (
            editor().rows(["FROM \"page\"", "\"slug\" = 'sample'"], [sample_page()]),
            input(None, "sample"),
            ErrorType::PermissionDenied,
            "an existing page draft must carry its page identity",
        ),
        (
            editor(),
            input(None, "fresh-page"),
            ErrorType::PermissionDenied,
            denied,
        ),
        (
            editor().rows([DRAFT, "\"slug\" = 'sample'"], [draft(Some(11), "sample")]),
            input(Some(PAGE_ID), "sample"),
            ErrorType::PermissionDenied,
            "page draft slug is already owned by another draft identity",
        ),
        (
            editor().rows(
                [DRAFT, "\"page_id\" = 10"],
                [draft(Some(PAGE_ID), "old-name")],
            ),
            input(Some(PAGE_ID), "sample"),
            ErrorType::PermissionDenied,
            "page draft target has an unobserved renamed identity",
        ),
    ];
    for (rules, input, error_type, message) in cases {
        let runtime = start(rules).await;
        let error = PageDraftService::save(&runtime.ctx(), input)
            .await
            .unwrap_err();
        assert!(exn_any_error(&error, |error| {
            error.error_type == error_type && error.message == message
        }));
        assert_eq!(runtime.count(INSERT_DRAFT) + runtime.count(UPDATE_DRAFT), 0);
    }
}

#[tokio::test]
async fn drafts_of_another_user_or_site_are_refused_without_a_query() {
    let runtime = start(TestDatabase::new().rows(DRAFT, [draft(None, "sample")])).await;
    let ctx = runtime.ctx();
    for (identity, message) in [
        (
            PageDraftIdentity {
                site_id: 2,
                ..identity(None)
            },
            "page draft site does not match the request context",
        ),
        (
            PageDraftIdentity {
                user_id: 4,
                ..identity(None)
            },
            "page draft actor does not match the request context",
        ),
    ] {
        let listing = ListUserPageDrafts {
            site_id: identity.site_id,
            user_id: identity.user_id,
            include_expired: true,
        };
        for error in [
            PageDraftService::get(&ctx, identity.clone())
                .await
                .unwrap_err(),
            PageDraftService::exists(&ctx, identity.clone())
                .await
                .unwrap_err(),
            PageDraftService::remove(&ctx, identity).await.unwrap_err(),
            PageDraftService::list_for_user(&ctx, listing)
                .await
                .unwrap_err(),
        ] {
            assert!(exn_any_error(&error, |error| {
                error.error_type == ErrorType::PermissionDenied
                    && error.message == message
            }));
        }
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn expired_drafts_are_listed_only_on_request() {
    let runtime = start(TestDatabase::new().rows(
        DRAFT,
        [
            draft(None, "kept"),
            PageDraftModel {
                expires_at: Some(OffsetDateTime::UNIX_EPOCH),
                ..draft(None, "expired")
            },
        ],
    ))
    .await;
    let list = async |ctx: &ServiceContext<'_>, include_expired| {
        PageDraftService::list_for_user(
            ctx,
            ListUserPageDrafts {
                site_id: SITE_ID,
                user_id: USER_ID,
                include_expired,
            },
        )
        .await
    };
    for (include_expired, expected) in [
        (false, vec![("kept", false)]),
        (true, vec![("kept", false), ("expired", true)]),
    ] {
        let drafts = list(&runtime.ctx(), include_expired).await.unwrap();
        assert_eq!(
            drafts
                .iter()
                .map(|draft| (draft.slug.as_str(), draft.is_expired))
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(drafts[0].page_draft_id, 40);
        assert_eq!(drafts[0].author_note, "stored note");
    }
    assert_eq!(
        runtime
            .assert_every_failure_is_reported(async |ctx| list(ctx, true).await)
            .await,
        1
    );
}

#[tokio::test]
async fn a_draft_is_found_and_removed_by_its_exact_identity() {
    for (page_id, condition) in [
        (Some(PAGE_ID), "\"page_id\" = 10"),
        (None, "\"page_id\" IS NULL"),
    ] {
        let runtime = start(
            TestDatabase::new()
                .affects(DELETE_DRAFT, 1)
                .rows([DRAFT, condition], [draft(page_id, "sample")]),
        )
        .await;
        let ctx = runtime.ctx();
        let content = PageDraftService::get(&ctx, identity(page_id))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(content, PageDraftContent::from(draft(page_id, "sample")));
        assert_eq!(content.wikitext, "stored text");
        assert!(
            PageDraftService::exists(&ctx, identity(page_id))
                .await
                .unwrap()
        );
        assert!(
            PageDraftService::remove(&ctx, identity(page_id))
                .await
                .unwrap()
        );
        assert_eq!(runtime.count([DRAFT, condition, "\"slug\" = 'sample'"]), 3);
        assert_eq!(runtime.count([DELETE_DRAFT, "\"page_draft_id\" = 40"]), 1);

        assert_eq!(
            runtime
                .assert_every_failure_is_reported(async |ctx| {
                    PageDraftService::get(ctx, identity(page_id)).await?;
                    PageDraftService::exists(ctx, identity(page_id)).await?;
                    PageDraftService::remove(ctx, identity(page_id)).await
                })
                .await,
            4
        );
    }
}

#[tokio::test]
async fn a_missing_draft_is_neither_found_nor_removed() {
    let runtime = start(TestDatabase::new()).await;
    let ctx = runtime.ctx();
    assert_eq!(
        PageDraftService::get(&ctx, identity(None)).await.unwrap(),
        None
    );
    assert!(
        !PageDraftService::exists(&ctx, identity(None))
            .await
            .unwrap()
    );
    assert!(
        !PageDraftService::remove(&ctx, identity(None))
            .await
            .unwrap()
    );
    assert_eq!(runtime.count(DELETE_DRAFT), 0);
}

#[tokio::test]
async fn discarding_waits_for_the_confirmation_the_site_asks_for() {
    let runtime = start(
        TestDatabase::new()
            .affects(DELETE_DRAFT, 1)
            .rows(DRAFT, [draft(None, "sample")])
            .rows(
                SITE,
                [site::Model {
                    draft_require_discard_confirm: true,
                    ..sample_site()
                }],
            ),
    )
    .await;
    let discard = |confirm_discard| DiscardPageDraft {
        identity: identity(None),
        confirm_discard,
    };
    let error = PageDraftService::discard(&runtime.ctx(), discard(false))
        .await
        .unwrap_err();
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::PageDraftDiscardConfirmationRequired
    }));
    assert_eq!(runtime.count(DELETE_DRAFT), 0);

    assert!(
        PageDraftService::discard(&runtime.ctx(), discard(true))
            .await
            .unwrap()
    );
    assert_eq!(runtime.count(DELETE_DRAFT), 1);
}

fn conversion(description: &str, remove_draft: bool) -> ConvertDraftToPullRequest {
    ConvertDraftToPullRequest {
        identity: identity(Some(PAGE_ID)),
        title: "Fix the typo".to_owned(),
        description: description.to_owned(),
        discussion_thread_id: None,
        remove_draft,
    }
}

fn convertible() -> TestDatabase {
    TestDatabase::new()
        .affects(DELETE_DRAFT, 1)
        .rows(DRAFT, [draft(Some(PAGE_ID), "sample")])
        .rows(
            ["FROM \"relation\"", "'member'"],
            [relation::Model {
                relation_id: 1,
                relation_type: RelationType::SiteMember,
                dest_type: RelationObjectType::Site,
                dest_id: SITE_ID,
                from_type: RelationObjectType::User,
                from_id: USER_ID,
                metadata: serde_json::Value::Null,
                created_by: USER_ID,
                created_at: OffsetDateTime::UNIX_EPOCH,
                overwritten_by: None,
                overwritten_at: None,
                deleted_by: None,
                deleted_at: None,
            }],
        )
        .rows(
            "FROM \"page_category\"",
            [page_category::Model {
                pull_requests_enabled: true,
                ..sample_category("_default")
            }],
        )
        .rows("FROM \"page_revision\"", [sample_revision()])
        .rows("FROM \"text\"", [sample_text("source")])
        .rows(
            INSERT_PULL_REQUEST,
            [page_pull_request::Model {
                page_pull_request_id: 30,
                created_at: OffsetDateTime::UNIX_EPOCH,
                updated_at: None,
                resolved_at: None,
                site_id: SITE_ID,
                page_id: PAGE_ID,
                author_user_id: USER_ID,
                base_revision_id: 20,
                title: "Fix the typo".to_owned(),
                description: "stored note".to_owned(),
                proposed_title: "Stored title".to_owned(),
                proposed_wikitext: "stored text".to_owned(),
                proposed_comments: "stored comment".to_owned(),
                status: PagePullRequestStatus::Open,
                reviewer_user_id: None,
                review_note: None,
                merged_revision_id: None,
                discussion_thread_id: None,
            }],
        )
}

#[tokio::test]
async fn converting_a_draft_proposes_its_contents_and_removes_it_if_asked() {
    for (description, remove_draft, stored_description) in
        [("", true, "'stored note'"), ("Because", false, "'Because'")]
    {
        let runtime = start(convertible()).await;
        let detail = PageDraftService::convert_to_pull_request(
            &runtime.ctx(),
            conversion(description, remove_draft),
        )
        .await
        .unwrap();
        assert_eq!(detail.summary.page_pull_request_id, 30);
        assert_eq!(
            detail
                .diff
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["source", "stored text"]
        );
        assert_eq!(
            runtime.count([
                INSERT_PULL_REQUEST,
                stored_description,
                "'Stored title'",
                "'stored text'",
                "'stored comment'",
            ]),
            1
        );
        assert_eq!(runtime.count(DELETE_DRAFT), usize::from(remove_draft));
    }

    let failed = start(convertible())
        .await
        .assert_every_failure_is_reported(async |ctx| {
            PageDraftService::convert_to_pull_request(ctx, conversion("", true)).await
        })
        .await;
    assert_eq!(failed, 9);
}

#[tokio::test]
async fn only_a_stored_draft_of_an_existing_page_can_be_converted() {
    let new_page = ConvertDraftToPullRequest {
        identity: identity(None),
        ..conversion("", true)
    };
    for (conversion, error_type) in [
        (new_page, ErrorType::BadRequest),
        (conversion("", true), ErrorType::PageNotFound),
    ] {
        let runtime = start(TestDatabase::new()).await;
        let error = PageDraftService::convert_to_pull_request(&runtime.ctx(), conversion)
            .await
            .unwrap_err();
        assert!(exn_any_error(&error, |error| error.error_type == error_type));
        assert_eq!(runtime.count(INSERT_PULL_REQUEST), 0);
    }
}

fn absent_candidate(slug: &str) -> MockRow {
    row([
        ("slug", Value::from(slug)),
        ("title", Value::from("Draft")),
        ("draft_page_id", Value::from(None::<i64>)),
        ("active_page_id", Value::from(None::<i64>)),
        ("page_category_id", Value::from(None::<i64>)),
        ("active_revision_id", Value::from(None::<i64>)),
        ("hidden", Value::from(Vec::<String>::new())),
    ])
}

#[tokio::test]
async fn drafts_of_the_admin_page_are_listed_for_site_admins_only() {
    let viewer = TestDatabase::new().grants([(Resource::Page, Action::View)]);
    let admin = TestDatabase::new().grants([
        (Resource::Page, Action::View),
        (Resource::Site, Action::Edit),
    ]);
    for (rules, expected) in [(viewer, vec!["draft"]), (admin, vec!["_admin", "draft"])] {
        let runtime = start(
            rules
                .rows(
                    "FROM page_draft d",
                    [absent_candidate("_admin"), absent_candidate("draft")],
                )
                .rows(
                    ["FROM \"page_category\"", "\"slug\" IN"],
                    [row([
                        ("0", Value::from("_default")),
                        ("1", Value::from(5_i64)),
                    ])],
                ),
        )
        .await;
        let list = async |ctx: &ServiceContext<'_>| {
            PageDraftService::list(ctx, SITE_ID, PageDraftPageType::All).await
        };
        let drafts = list(&runtime.ctx()).await.unwrap();
        assert_eq!(
            drafts
                .iter()
                .map(|draft| draft.slug.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        let failed = runtime.assert_every_failure_is_reported(list).await;
        assert!(failed >= 4, "{failed}");
    }
}

#[tokio::test]
async fn listing_stops_at_a_foreign_site_and_at_the_scan_limit() {
    let runtime = start(TestDatabase::new().rows(
        "FROM page_draft d",
        (0..PAGE_DRAFT_SCAN_LIMIT).map(|_| absent_candidate("draft")),
    ))
    .await;
    let ctx = runtime.ctx();
    let error = PageDraftService::list(&ctx, 2, PageDraftPageType::All)
        .await
        .unwrap_err();
    assert!(exn_any_error(&error, |error| {
        error.error_type == ErrorType::PermissionDenied
    }));
    assert_eq!(runtime.statements(), ["BEGIN"]);

    let error = PageDraftService::list(&ctx, SITE_ID, PageDraftPageType::All)
        .await
        .unwrap_err();
    assert!(exn_any_error(&error, |error| {
        error.message == "page draft scan exceeded its public limit"
    }));
    assert_eq!(runtime.count("FROM \"role\""), 0);
}
