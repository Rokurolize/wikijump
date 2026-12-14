/*
 * tests/integration_b/message_block_override.rs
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
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::license::License;
use deepwell::models::message::{self, Entity as MessageTable};
use deepwell::models::message_draft::Model as MessageDraftModel;
use deepwell::models::message_recipient::{self, Entity as MessageRecipientTable};
use deepwell::models::message_record::{self, Entity as MessageRecordTable};
use deepwell::models::role;
use deepwell::services::relation::{
    CreateSiteMember, RelationObject, RelationService, SiteMemberAccepted,
    SiteMemberData, UserBlockData,
};
use deepwell::services::role::{
    GrantUserRoleInput, InternalCreateRoleInput, RoleService,
};
use deepwell::services::site::{BootstrapNewSite, CreateSite, SiteService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::{MessageService, RequestContext};
use deepwell::types::{Reference, RelationType, UserType};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, Set,
};
use serde_json::json;
use std::borrow::Cow;

async fn create_user(runner: &TestRunner, fixture: &str, label: &str) -> i64 {
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("DM Override {label} {fixture}"),
            email: format!("dm-override-{label}-{fixture}@example.invalid"),
            locales: vec!["en".to_owned()],
            password: "message-block-override-password".to_owned(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("message block override user should be created")
    .user_id
}

async fn create_site(runner: &TestRunner, fixture: &str, label: &str) -> i64 {
    let site_id = SiteService::create(
        runner.context(),
        CreateSite {
            slug: format!("dm-override-{label}-{fixture}"),
            name: format!("DM override {label} {fixture}"),
            tagline: String::new(),
            description: String::new(),
            default_page: None,
            layout: None,
            license: License::CcBySa40,
            locale: "en".to_owned(),
            ip_address: common::IP_ADDRESS,
            access_policy: Default::default(),
        },
        None,
    )
    .await
    .expect("message block override site should be created")
    .site_id;

    SiteService::bootstrap_site(
        runner.context(),
        BootstrapNewSite {
            site_id,
            creator_user_id: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("message block override site should be bootstrapped");

    site_id
}

async fn add_site_member(runner: &TestRunner, site_id: i64, user_id: i64) {
    RelationService::create_site_member(
        runner.context(),
        CreateSiteMember {
            site_id,
            user_id,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("message block override membership should be created");
}

async fn grant_site_role(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    role_name: &str,
) {
    let role = RoleService::get(
        runner.context(),
        site_id,
        Reference::Slug(Cow::Owned(role_name.to_owned())),
    )
    .await
    .expect("message block override role should exist");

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
    .expect("message block override role should be granted");
}

async fn create_user_block(
    runner: &TestRunner,
    blocked_user_id: i64,
    blocking_user_id: i64,
) {
    RelationService::create(
        runner.context(),
        RelationType::UserBlock,
        RelationObject::User(blocked_user_id),
        RelationObject::User(blocking_user_id),
        blocking_user_id,
        &UserBlockData {
            reason: "message block override test".to_owned(),
        },
    )
    .await
    .expect("message block override block should be created");
}

async fn create_draft(
    runner: &mut TestRunner,
    sender_user_id: i64,
    recipient_user_id: i64,
    label: &str,
) -> MessageDraftModel {
    runner.set_request_context(RequestContext {
        user_id: Some(sender_user_id),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": sender_user_id,
            "recipients": [recipient_user_id],
            "carbon_copy": [],
            "blind_carbon_copy": [],
            "locale": "en",
            "subject": format!("DM override {label}"),
            "wikitext": format!("DM override body {label}"),
            "reply_to": null,
            "forwarded_from": null,
        }),
    )
}

async fn table_counts(runner: &TestRunner, record_id: &str) -> (u64, u64, u64) {
    let txn = runner.context().transaction();
    let records = MessageRecordTable::find()
        .filter(message_record::Column::ExternalId.eq(record_id))
        .count(txn)
        .await
        .expect("message record count should load");
    let recipients = MessageRecipientTable::find()
        .filter(message_recipient::Column::RecordId.eq(record_id))
        .count(txn)
        .await
        .expect("message recipient count should load");
    let messages = MessageTable::find()
        .filter(message::Column::RecordId.eq(record_id))
        .count(txn)
        .await
        .expect("message mailbox count should load");
    (records, recipients, messages)
}

async fn assert_blocked_send(runner: &TestRunner, draft: &MessageDraftModel) {
    let error = run_endpoint_err!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );
    assert_contains_error!(error, ErrorType::UserBlockedUser);
    assert_eq!(
        table_counts(runner, &draft.external_id).await,
        (0, 0, 0),
        "a blocked message send must not produce partial rows",
    );
    assert!(
        MessageService::get_draft_optional(runner.context(), &draft.external_id)
            .await
            .expect("draft lookup should succeed")
            .is_some(),
        "a blocked send must not consume the draft",
    );
}

async fn assert_successful_send(
    runner: &TestRunner,
    draft: &MessageDraftModel,
    sender_user_id: i64,
    recipient_user_id: i64,
) {
    let record = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"}),
    );

    let recipient_message = MessageService::get_message(
        runner.context(),
        &record.external_id,
        recipient_user_id,
    )
    .await
    .expect("recipient mailbox row should exist");
    assert!(recipient_message.flag_inbox);
    assert!(!recipient_message.flag_outbox);

    let sender_message = MessageService::get_message(
        runner.context(),
        &record.external_id,
        sender_user_id,
    )
    .await
    .expect("sender mailbox row should exist");
    assert!(sender_message.flag_outbox);
    assert!(!sender_message.flag_inbox);
}

#[tokio::test]
async fn ordinary_blocks_deny_in_both_directions_and_no_block_allows() {
    let mut runner = TestRunner::setup().await;
    let fixture = cuid();

    let sender_blocked_by_recipient =
        create_user(&runner, &fixture, "forward-sender").await;
    let recipient_who_blocks = create_user(&runner, &fixture, "forward-recipient").await;
    create_user_block(&runner, sender_blocked_by_recipient, recipient_who_blocks).await;
    let draft = create_draft(
        &mut runner,
        sender_blocked_by_recipient,
        recipient_who_blocks,
        "forward-block",
    )
    .await;
    assert_blocked_send(&runner, &draft).await;

    let sender_who_blocks = create_user(&runner, &fixture, "reverse-sender").await;
    let recipient_blocked_by_sender =
        create_user(&runner, &fixture, "reverse-recipient").await;
    create_user_block(&runner, recipient_blocked_by_sender, sender_who_blocks).await;
    let draft = create_draft(
        &mut runner,
        sender_who_blocks,
        recipient_blocked_by_sender,
        "reverse-block",
    )
    .await;
    assert_blocked_send(&runner, &draft).await;

    let sender = create_user(&runner, &fixture, "open-sender").await;
    let recipient = create_user(&runner, &fixture, "open-recipient").await;
    let draft = create_draft(&mut runner, sender, recipient, "no-block").await;
    assert_successful_send(&runner, &draft, sender, recipient).await;
}

#[tokio::test]
async fn platform_staff_and_shared_site_admin_or_moderator_can_override_blocks() {
    let mut runner = TestRunner::setup().await;
    let fixture = cuid();

    let staff_recipient = create_user(&runner, &fixture, "staff-recipient").await;
    create_user_block(&runner, ADMIN_USER_ID, staff_recipient).await;
    let draft = create_draft(
        &mut runner,
        ADMIN_USER_ID,
        staff_recipient,
        "platform-staff-override",
    )
    .await;
    assert_successful_send(&runner, &draft, ADMIN_USER_ID, staff_recipient).await;

    let shared_site_id = create_site(&runner, &fixture, "shared").await;
    for (role_name, label) in
        [("admin", "shared-admin"), ("moderator", "shared-moderator")]
    {
        let sender = create_user(&runner, &fixture, &format!("{label}-sender")).await;
        let recipient =
            create_user(&runner, &fixture, &format!("{label}-recipient")).await;
        add_site_member(&runner, shared_site_id, sender).await;
        add_site_member(&runner, shared_site_id, recipient).await;
        grant_site_role(&runner, shared_site_id, sender, role_name).await;
        create_user_block(&runner, sender, recipient).await;

        let draft = create_draft(&mut runner, sender, recipient, label).await;
        assert_successful_send(&runner, &draft, sender, recipient).await;
    }
}

#[tokio::test]
async fn override_excludes_co_members_custom_virtual_unrelated_and_contact_shapes() {
    let mut runner = TestRunner::setup().await;
    let fixture = cuid();
    let shared_site_id = create_site(&runner, &fixture, "shared").await;
    let unrelated_site_id = create_site(&runner, &fixture, "unrelated").await;

    let ordinary_sender = create_user(&runner, &fixture, "ordinary-sender").await;
    let ordinary_recipient = create_user(&runner, &fixture, "ordinary-recipient").await;
    add_site_member(&runner, shared_site_id, ordinary_sender).await;
    add_site_member(&runner, shared_site_id, ordinary_recipient).await;
    create_user_block(&runner, ordinary_sender, ordinary_recipient).await;
    let draft = create_draft(
        &mut runner,
        ordinary_sender,
        ordinary_recipient,
        "ordinary-co-member",
    )
    .await;
    assert_blocked_send(&runner, &draft).await;

    let custom_sender = create_user(&runner, &fixture, "custom-sender").await;
    let custom_recipient = create_user(&runner, &fixture, "custom-recipient").await;
    add_site_member(&runner, shared_site_id, custom_sender).await;
    add_site_member(&runner, shared_site_id, custom_recipient).await;
    let custom_role = RoleService::create(
        runner.context(),
        InternalCreateRoleInput {
            site_id: shared_site_id,
            name: "Site Administrator".to_owned(),
            description: None,
            is_virtual: false,
            parent_role_id: None,
            creating_user_id: SYSTEM_USER_ID,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("custom admin-like role should be created");
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            user_id: custom_sender,
            role_id: custom_role.role_id,
            site_id: shared_site_id,
            assigning_user_id: SYSTEM_USER_ID,
            expires_at: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("custom admin-like role should be granted");
    create_user_block(&runner, custom_sender, custom_recipient).await;
    let draft = create_draft(
        &mut runner,
        custom_sender,
        custom_recipient,
        "custom-role-name",
    )
    .await;
    assert_blocked_send(&runner, &draft).await;

    let virtual_sender = create_user(&runner, &fixture, "virtual-sender").await;
    let virtual_recipient = create_user(&runner, &fixture, "virtual-recipient").await;
    add_site_member(&runner, shared_site_id, virtual_sender).await;
    add_site_member(&runner, shared_site_id, virtual_recipient).await;
    let moderator_role = RoleService::get(
        runner.context(),
        shared_site_id,
        Reference::Slug(Cow::Borrowed("moderator")),
    )
    .await
    .expect("shared moderator role should exist");
    role::ActiveModel {
        role_id: Set(moderator_role.role_id),
        is_virtual: Set(true),
        ..Default::default()
    }
    .update(runner.context().transaction())
    .await
    .expect("moderator role fixture should become virtual");
    grant_site_role(&runner, shared_site_id, virtual_sender, "moderator").await;
    create_user_block(&runner, virtual_sender, virtual_recipient).await;
    let draft = create_draft(
        &mut runner,
        virtual_sender,
        virtual_recipient,
        "virtual-role",
    )
    .await;
    assert_blocked_send(&runner, &draft).await;

    for (role_name, label) in [
        ("admin", "unrelated-admin"),
        ("moderator", "unrelated-moderator"),
    ] {
        let sender = create_user(&runner, &fixture, &format!("{label}-sender")).await;
        let recipient =
            create_user(&runner, &fixture, &format!("{label}-recipient")).await;
        add_site_member(&runner, shared_site_id, sender).await;
        add_site_member(&runner, shared_site_id, recipient).await;
        add_site_member(&runner, unrelated_site_id, sender).await;
        grant_site_role(&runner, unrelated_site_id, sender, role_name).await;
        create_user_block(&runner, sender, recipient).await;

        let draft = create_draft(&mut runner, sender, recipient, label).await;
        assert_blocked_send(&runner, &draft).await;
    }

    let contact_sender = create_user(&runner, &fixture, "contact-sender").await;
    let contact_recipient = create_user(&runner, &fixture, "contact-recipient").await;
    RelationService::create(
        runner.context(),
        RelationType::UserContact,
        RelationObject::User(contact_recipient),
        RelationObject::User(contact_sender),
        contact_sender,
        &(),
    )
    .await
    .expect("contact fixture should be created");
    create_user_block(&runner, contact_sender, contact_recipient).await;
    let draft = create_draft(
        &mut runner,
        contact_sender,
        contact_recipient,
        "contact-not-override",
    )
    .await;
    assert_blocked_send(&runner, &draft).await;
}

#[tokio::test]
async fn contact_request_block_behavior_is_not_changed_by_message_override() {
    let mut runner = TestRunner::setup().await;
    let fixture = cuid();
    let shared_site_id = create_site(&runner, &fixture, "shared").await;
    let sender = create_user(&runner, &fixture, "contact-admin-sender").await;
    let recipient = create_user(&runner, &fixture, "contact-admin-recipient").await;
    add_site_member(&runner, shared_site_id, sender).await;
    add_site_member(&runner, shared_site_id, recipient).await;
    grant_site_role(&runner, shared_site_id, sender, "admin").await;
    create_user_block(&runner, sender, recipient).await;

    let draft =
        create_draft(&mut runner, sender, recipient, "message-override-control").await;
    assert_successful_send(&runner, &draft, sender, recipient).await;

    let error = run_endpoint_err!(
        runner,
        contact_request_send,
        json!({ "user_id": recipient }),
    );
    assert_contains_error!(error, ErrorType::UserBlockedUser);
}
