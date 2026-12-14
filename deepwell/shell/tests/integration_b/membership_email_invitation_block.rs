/*
 * tests/integration_b/membership_email_invitation_block.rs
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

use crate::common;

use crate::common::TestRunner;
use cuid2::cuid;
use deepwell::constants::SYSTEM_USER_ID;
use deepwell::error::ErrorType;
use deepwell::services::RequestContext;
use deepwell::services::relation::{RelationObject, RelationService, UserBlockData};
use deepwell::services::role::{GrantUserRoleInput, RoleService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{Reference, RelationType, UserType};
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value as SqlValue};
use serde_json::json;
use std::borrow::Cow;

#[derive(Debug, FromQueryResult)]
struct InvitationCountRow {
    count: i64,
}

async fn create_user(runner: &TestRunner, label: &str) -> (i64, String) {
    let email = format!("invite-block-{label}-{}@example.invalid", cuid());
    let user = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Invite block {label} {}", cuid()),
            email: email.clone(),
            locales: vec!["en".to_owned()],
            password: "membership invitation block password".to_owned(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("invitation block fixture user should be created");

    (user.user_id, email)
}

async fn grant_admin_role(runner: &TestRunner, site_id: i64, user_id: i64) {
    let role = RoleService::get(
        runner.context(),
        site_id,
        Reference::Slug(Cow::Owned("admin".to_owned())),
    )
    .await
    .expect("seeded site should have an admin role");

    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            user_id,
            role_id: role.role_id,
            site_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("invitation sender should receive the admin role");
}

async fn create_user_block(
    runner: &TestRunner,
    blocked_user_id: i64,
    blocking_user_id: i64,
    reason: &str,
) {
    RelationService::create(
        runner.context(),
        RelationType::UserBlock,
        RelationObject::User(blocked_user_id),
        RelationObject::User(blocking_user_id),
        blocking_user_id,
        &UserBlockData {
            reason: reason.to_owned(),
        },
    )
    .await
    .expect("invitation block fixture relation should be created");
}

async fn invitation_count(runner: &TestRunner, email: &str) -> i64 {
    InvitationCountRow::find_by_statement(Statement::from_sql_and_values(
        runner.context().transaction().get_database_backend(),
        "SELECT COUNT(*) AS count FROM membership_email_invitation WHERE email = $1",
        [SqlValue::from(email.to_owned())],
    ))
    .one(runner.context().transaction())
    .await
    .expect("invitation count query should succeed")
    .expect("invitation count query should return one row")
    .count
}

fn invitation_request(site_id: i64, email: &str) -> serde_json::Value {
    json!({
        "site_id": site_id,
        "email": email,
        "recipient_name": "Blocked Recipient",
        "message": "invitation block fixture",
        "to_contacts": false,
        "page_slug": "invitation",
    })
}

#[tokio::test]
async fn membership_email_invitation_rejects_user_blocks_in_both_directions() {
    let mut runner = TestRunner::setup().await;
    let site = run_endpoint!(runner, site_get, json!({"site": "scpaiueouiuiuiui"}))
        .expect("seeded editable site should exist")
        .site;
    let site_id = site.site_id;

    // The sender holds the site admin role, so the rejection must not be
    // mistaken for the site authority check and there is no staff override.
    let (sender_id, _) = create_user(&runner, "sender").await;
    grant_admin_role(&runner, site_id, sender_id).await;

    let (blocked_sender_id, blocked_sender_email) =
        create_user(&runner, "recipient").await;
    let (sender_blocked_id, sender_blocked_email) =
        create_user(&runner, "blocking").await;
    create_user_block(
        &runner,
        sender_id,
        blocked_sender_id,
        "recipient blocks invitation sender",
    )
    .await;
    create_user_block(
        &runner,
        sender_blocked_id,
        sender_id,
        "invitation sender blocks recipient",
    )
    .await;

    runner.set_request_context(RequestContext {
        user_id: Some(sender_id),
        site_id: Some(site_id),
        ..Default::default()
    });
    let emails_before = runner
        .context()
        .email_mailer()
        .local_emails()
        .expect("invitation mailer should be local")
        .len();

    for email in [&blocked_sender_email, &sender_blocked_email] {
        let error = run_endpoint_err!(
            runner,
            membership_email_invitation_create,
            invitation_request(site_id, email),
        );
        assert_contains_error!(error, ErrorType::UserBlockedUser);
        assert_eq!(
            invitation_count(&runner, email).await,
            0,
            "a blocked invitation must not store a row for {email}",
        );
    }
    assert_eq!(
        runner
            .context()
            .email_mailer()
            .local_emails()
            .expect("invitation mailer should be local")
            .len(),
        emails_before,
        "a blocked invitation must not send an email",
    );

    let unknown_email = format!("invite-block-unknown-{}@example.invalid", cuid());
    let created = run_endpoint!(
        runner,
        membership_email_invitation_create,
        invitation_request(site_id, &unknown_email),
    );
    assert!(created.invitation_id > 0);
    assert_eq!(invitation_count(&runner, &unknown_email).await, 1);
    assert_eq!(
        runner
            .context()
            .email_mailer()
            .local_emails()
            .expect("invitation mailer should be local")
            .len(),
        emails_before + 1,
        "an invitation to an unknown email must keep sending normally",
    );
}
