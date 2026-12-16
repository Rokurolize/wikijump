/*
 * tests/integration_a/cycle3_f3_attribution.rs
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

// Regression tests for C3W2L2-1: page attributions feed the page-author
// virtual role (all five page actions), so writing them must require the
// Delete + Rename standing they grant, scoped to the page's category.

use crate::common;

use crate::common::TestRunner;
use cuid2::cuid;
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::services::RequestContext;
use deepwell::services::page::CreatePage;
use deepwell::services::relation::{
    CreateSiteMember, PageAttributionEntry, PageAttributionKind, PageAttributionMetadata,
    RelationService, SetPageAttributions, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::{PageService, ServiceContext};
use deepwell::types::{Reference, UserType};
use serde_json::json;
use str_macro::str;

async fn create_member(runner: &TestRunner, site_id: i64, tag: &str) -> i64 {
    let n = cuid();
    let user_id = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Attribution Test {tag} {n}"),
            email: format!("attribution-test-{tag}-{n}@email.com"),
            locales: vec![str!("en")],
            password: String::from("password-fixture"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("failed to create test user")
    .user_id;

    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::SelfJoined,
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("failed to make test user a member");

    user_id
}

async fn create_page(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    slug: String,
    user_id: i64,
) -> i64 {
    PageService::create(
        ctx,
        CreatePage {
            site_id,
            wikitext: String::from("Attribution gate fixture."),
            title: String::from("Attribution Gate Fixture"),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug,
            layout: None,
            revision_comments: String::from("create attribution gate fixture"),
            user_id,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("failed to create fixture page")
    .page_id
}

fn attribution_params(
    site_id: i64,
    page_id: i64,
    updated_by: i64,
    user_id: i64,
) -> serde_json::Value {
    json!({
        "site_id": site_id,
        "page": page_id,
        "updated_by": updated_by,
        "attributions": [{
            "user_id": user_id,
            "metadata": {
                "attribution_type": "author",
                "attribution_date": "2026-08-13",
            },
        }],
    })
}

#[tokio::test]
async fn member_cannot_self_attribute_on_editable_page() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site;
    let member_id = create_member(&runner, site.site_id, "self").await;
    let page_id = create_page(
        runner.context(),
        site.site_id,
        format!("attribution-gate-{}", cuid()),
        ADMIN_USER_ID,
    )
    .await;

    runner.set_request_context(RequestContext {
        user_id: Some(member_id),
        site_id: Some(site.site_id),
        ..Default::default()
    });
    let error = run_endpoint_err!(
        runner,
        page_attribution_update,
        attribution_params(site.site_id, page_id, member_id, member_id),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
}

#[tokio::test]
async fn admin_can_update_page_attributions() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site;
    let member_id = create_member(&runner, site.site_id, "admin").await;
    let page_id = create_page(
        runner.context(),
        site.site_id,
        format!("attribution-gate-{}", cuid()),
        ADMIN_USER_ID,
    )
    .await;

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site.site_id),
        ..Default::default()
    });
    let attributions = run_endpoint!(
        runner,
        page_attribution_update,
        attribution_params(site.site_id, page_id, ADMIN_USER_ID, member_id),
    );
    assert_eq!(attributions.len(), 1);
    assert_eq!(attributions[0].user_id, member_id);
}

#[tokio::test]
async fn page_author_cannot_rewrite_attributions() {
    // The gate must not count the page-author role itself: otherwise the
    // role sustains its own membership and any author mints new holders
    // of Delete + Rename.
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site;
    let author_id = create_member(&runner, site.site_id, "author").await;
    let other_id = create_member(&runner, site.site_id, "other").await;
    let page_id = create_page(
        runner.context(),
        site.site_id,
        format!("attribution-gate-{}", cuid()),
        ADMIN_USER_ID,
    )
    .await;

    RelationService::set_page_attributions(
        runner.context(),
        SetPageAttributions {
            site_id: site.site_id,
            page: Reference::Id(page_id),
            updated_by: SYSTEM_USER_ID,
            attributions: vec![PageAttributionEntry {
                user_id: author_id,
                metadata: PageAttributionMetadata {
                    attribution_type: PageAttributionKind::Author,
                    attribution_date: time::Date::from_calendar_date(
                        2026,
                        time::Month::August,
                        13,
                    )
                    .expect("fixture attribution date should be valid"),
                },
            }],
        },
    )
    .await
    .expect("fixture attribution should be set");

    // The seeded authorship must actually grant page powers, or the test
    // below would pass vacuously.
    let can_delete = deepwell::services::permission::PermissionService::check_user_can(
        runner.context(),
        &deepwell::services::permission::CheckPermissionContext {
            user_id: Some(author_id),
            site_id: site.site_id,
            page_reference: Some(Reference::Id(page_id)),
        },
        deepwell::types::Permission {
            resource_type: deepwell::types::Resource::Page,
            resource_category: None,
            action: deepwell::types::Action::Delete,
        },
    )
    .await
    .expect("permission check should run");
    assert!(
        can_delete,
        "seeded author should hold Delete via page-author"
    );

    runner.set_request_context(RequestContext {
        user_id: Some(author_id),
        site_id: Some(site.site_id),
        ..Default::default()
    });
    let error = run_endpoint_err!(
        runner,
        page_attribution_update,
        attribution_params(site.site_id, page_id, author_id, other_id),
    );
    assert_contains_error!(error, ErrorType::PermissionDenied);
}

struct DeletionFixture {
    runner: TestRunner,
    site_id: i64,
    page_id: i64,
    revision: i64,
    first: i64,
    second: i64,
}

impl DeletionFixture {
    async fn new() -> Self {
        let runner = TestRunner::setup().await;
        let site_id = run_endpoint!(runner, site_get, json!({"site": "test"}))
            .unwrap()
            .site
            .site_id;
        let first = create_member(&runner, site_id, "first").await;
        let second = create_member(&runner, site_id, "second").await;
        let page_id = create_page(
            runner.context(),
            site_id,
            format!("deletion-{}", cuid()),
            first,
        )
        .await;
        let revision = PageService::get(runner.context(), site_id, page_id.into())
            .await
            .unwrap()
            .latest_revision_id
            .unwrap();
        let mut fixture = Self {
            runner,
            site_id,
            page_id,
            revision,
            first,
            second,
        };
        fixture.attribute("rewrite").await;
        fixture
    }

    fn act_as(&mut self, user_id: i64) {
        self.runner.set_request_context(RequestContext {
            user_id: Some(user_id),
            site_id: Some(self.site_id),
            page_reference: Some(self.page_id.into()),
            ..Default::default()
        });
    }

    async fn attribute(&mut self, second_kind: &str) {
        self.act_as(ADMIN_USER_ID);
        let mut params =
            attribution_params(self.site_id, self.page_id, ADMIN_USER_ID, self.first);
        for (user_id, kind) in [(self.first, "rewrite"), (self.second, second_kind)] {
            params["attributions"].as_array_mut().unwrap().push(json!({
                "user_id": user_id, "metadata": { "attribution_type": kind, "attribution_date": "2026-08-13" }
            }));
        }
        run_endpoint!(self.runner, page_attribution_update, params);
    }

    fn delete_params(&self, user_id: i64) -> serde_json::Value {
        json!({
            "site_id": self.site_id, "page": self.page_id, "user_id": user_id,
            "last_revision_id": self.revision, "revision_comments": "confirmed",
            "ip_address": common::IP_ADDRESS,
        })
    }

    fn decision(&self, decision: &str) -> serde_json::Value {
        json!({"page_id": self.page_id, "last_revision_id": self.revision, "decision": decision})
    }

    async fn decide(
        &mut self,
        user_id: i64,
        decision: &str,
    ) -> deepwell::services::page::PageDeletePermissionOutput {
        self.act_as(user_id);
        run_endpoint!(self.runner, page_deletion_decide, self.decision(decision))
    }

    async fn assert_blocked(&mut self, user_id: i64) {
        self.act_as(user_id);
        let error =
            run_endpoint_err!(self.runner, page_delete, self.delete_params(user_id));
        assert_contains_error!(error, ErrorType::PermissionDenied);
        let current =
            PageService::get(self.runner.context(), self.site_id, self.page_id.into())
                .await
                .unwrap();
        assert_eq!(current.latest_revision_id, Some(self.revision));
    }

    async fn delete(&mut self, user_id: i64) {
        self.act_as(user_id);
        run_endpoint!(self.runner, page_delete, self.delete_params(user_id));
        assert!(
            PageService::get_optional(
                self.runner.context(),
                self.site_id,
                self.page_id.into()
            )
            .await
            .unwrap()
            .is_none()
        );
    }
}

#[tokio::test]
async fn deletion_single_author_with_other_credits() {
    let mut f = DeletionFixture::new().await;
    f.attribute("translator").await;
    f.act_as(f.first);
    let permission = run_endpoint!(f.runner, page_delete_permission);
    assert!(
        permission.can_delete
            && permission.consensus.is_none()
            && !permission.staff_override
    );
    f.delete(f.first).await;
}

#[tokio::test]
async fn deletion_requires_every_author_and_explicit_confirmation() {
    let mut f = DeletionFixture::new().await;
    f.assert_blocked(f.first).await;
    for _ in 0..2 {
        let result = f.decide(f.first, "approve").await;
        assert!(!result.can_delete);
        let status = result.consensus.unwrap();
        assert_eq!((status.approval_count, status.author_count), (1, 2));
        assert!(status.approved);
    }
    f.assert_blocked(f.second).await;
    let status = run_endpoint!(f.runner, page_delete_permission)
        .consensus
        .unwrap();
    assert!(!status.approved);
    assert_eq!(status.approval_count, 1);
    assert!(f.decide(f.second, "approve").await.can_delete);
    assert!(!f.decide(f.first, "withdraw").await.can_delete);
    f.assert_blocked(f.second).await;
    assert_eq!(
        f.decide(f.first, "reject")
            .await
            .consensus
            .unwrap()
            .approval_count,
        0
    );
    assert!(!f.decide(f.first, "approve").await.can_delete);
    assert!(f.decide(f.second, "approve").await.can_delete);
    f.delete(f.first).await;
}

#[tokio::test]
async fn deletion_approvals_expire_on_reattribution_or_edit() {
    let mut f = DeletionFixture::new().await;
    f.decide(f.first, "approve").await;
    f.attribute("author").await;
    assert!(!f.decide(f.second, "approve").await.can_delete);
    let mut edit = f.delete_params(f.second);
    edit["title"] = json!("Revised title");
    let updated = run_endpoint!(f.runner, page_edit, edit);
    let error = run_endpoint_err!(f.runner, page_deletion_decide, f.decision("approve"));
    assert_contains_error!(error, ErrorType::NotLatestRevisionId);
    f.revision = updated.unwrap().revision_id;
    assert!(!f.decide(f.first, "approve").await.can_delete);
    f.assert_blocked(f.first).await;
}

#[tokio::test]
async fn deletion_moderator_can_override_but_cannot_vote_for_authors() {
    use deepwell::services::role::{GrantUserRoleInput, RoleService};
    let mut f = DeletionFixture::new().await;
    let moderator = create_member(&f.runner, f.site_id, "moderator").await;
    f.assert_blocked(moderator).await;
    let role = RoleService::get(f.runner.context(), f.site_id, "moderator".into())
        .await
        .unwrap();
    RoleService::grant_role_to_user(
        f.runner.context(),
        GrantUserRoleInput {
            site_id: f.site_id,
            user_id: moderator,
            role_id: role.role_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .unwrap();
    let error = run_endpoint_err!(f.runner, page_deletion_decide, f.decision("approve"));
    assert_contains_error!(error, ErrorType::PermissionDenied);
    let status = run_endpoint!(f.runner, page_delete_permission);
    assert!(status.can_delete && status.staff_override);
    f.delete(moderator).await;
}

#[tokio::test]
async fn deletion_denies_mismatched_targets_and_allows_admin_override() {
    let mut f = DeletionFixture::new().await;
    f.act_as(f.first);
    let mut wrong_page = f.decision("approve");
    wrong_page["page_id"] = json!(f.page_id + 1);
    let error = run_endpoint_err!(f.runner, page_deletion_decide, wrong_page);
    assert_contains_error!(error, ErrorType::PermissionDenied);
    let error = run_endpoint_err!(f.runner, page_delete, f.delete_params(ADMIN_USER_ID));
    assert_contains_error!(error, ErrorType::PermissionDenied);
    f.decide(f.first, "approve").await;
    f.delete(ADMIN_USER_ID).await;
}

#[tokio::test]
async fn deletion_cannot_cascade_through_a_coauthored_fragment() {
    let mut f = DeletionFixture::new().await;
    f.attribute("maintainer").await;
    let parent_id = f.page_id;
    let fragment_id = create_page(
        f.runner.context(),
        f.site_id,
        format!("fragment:{}", cuid()),
        f.first,
    )
    .await;
    f.page_id = fragment_id;
    f.attribute("author").await;
    run_endpoint!(
        f.runner,
        parent_set,
        json!({
            "site_id": f.site_id, "parent": parent_id, "child": fragment_id
        })
    );
    f.page_id = parent_id;
    f.act_as(f.first);
    let mut params = f.delete_params(f.first);
    params["delete_fragments"] = json!(true);
    let error = run_endpoint_err!(f.runner, page_delete, params);
    assert_contains_error!(error, ErrorType::PermissionDenied);
    for id in [parent_id, fragment_id] {
        assert!(
            PageService::get(f.runner.context(), f.site_id, id.into())
                .await
                .is_ok()
        );
    }
}
