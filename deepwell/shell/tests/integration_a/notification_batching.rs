/*
 * tests/integration_a/notification_batching.rs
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
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::models::{notification, role_permission, user, user_role};
use deepwell::services::notification::{
    NotificationService, NotifyPageWatchers, PageWatchEventKind,
};
use deepwell::services::relation::{
    CreatePageWatch, RelationObject, RelationService, SiteBanData,
};
use deepwell::services::{RequestContext, ServiceContext};
use deepwell::types::{Action, RelationType, Resource};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder,
    Set, Statement, Value,
};
use serde_json::json;
use time::OffsetDateTime;

async fn execute(ctx: &ServiceContext<'_>, sql: &str, values: Vec<Value>) {
    let transaction = ctx.transaction();
    transaction
        .execute_raw(Statement::from_sql_and_values(
            transaction.get_database_backend(),
            sql,
            values,
        ))
        .await
        .expect("fixture statement should run");
}

async fn create_user(runner: &mut TestRunner, name: &str) -> i64 {
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    run_endpoint!(
        runner,
        user_create,
        json!({
            "user_type": "regular",
            "name": name,
            "email": format!("{}@example.invalid", name.to_lowercase().replace(' ', "-")),
            "locales": ["en"],
            "password": "password-fixture",
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .user_id
}

async fn create_site(runner: &mut TestRunner, slug: &str, access_policy: &str) -> i64 {
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let site_id = run_endpoint!(
        runner,
        site_create,
        json!({
            "slug": slug,
            "name": format!("Site {slug}"),
            "tagline": "",
            "description": "",
            "default_page": null,
            "layout": null,
            "license": "cc-by-sa-4.0",
            "locale": "en",
            "access_policy": access_policy,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .site_id;
    execute(
        runner.context(),
        "UPDATE site SET created_at = created_at - interval '2 days' WHERE site_id = $1",
        vec![site_id.into()],
    )
    .await;
    site_id
}

async fn apply(runner: &TestRunner, site_id: i64, user_id: i64, status: &str) {
    RelationService::create(
        runner.context(),
        RelationType::SiteApplication,
        RelationObject::Site(site_id),
        RelationObject::User(user_id),
        user_id,
        &json!({ "status": status, "comment": "fixture" }),
    )
    .await
    .expect("application fixture should insert");
}

async fn grant_role_management(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    expires_at: Option<OffsetDateTime>,
) {
    let transaction = runner.context().transaction();
    let role_id = role_permission::Entity::find()
        .filter(role_permission::Column::SiteId.eq(site_id))
        .filter(role_permission::Column::ResourceType.eq(Resource::Role))
        .filter(role_permission::Column::Action.eq(Action::Assign))
        .one(transaction)
        .await
        .expect("role permissions should be readable")
        .expect("a new site should have a role that assigns roles")
        .role_id;
    user_role::ActiveModel {
        user_id: Set(user_id),
        role_id: Set(role_id),
        site_id: Set(site_id),
        assigned_at: Set(OffsetDateTime::now_utc()),
        assigned_by: Set(SYSTEM_USER_ID),
        expires_at: Set(expires_at),
        deleted_at: Set(None),
    }
    .insert(transaction)
    .await
    .expect("role grant fixture should insert");
}

async fn pending(runner: &TestRunner, user_id: i64) -> Vec<(i64, String, u64)> {
    NotificationService::pending_application_summaries_for_user(runner.context(), user_id)
        .await
        .expect("pending application summaries should load")
        .into_iter()
        .map(|summary| (summary.site_id, summary.site_slug, summary.pending_count))
        .collect()
}

#[tokio::test]
async fn pending_summaries_cover_only_the_sites_a_user_may_manage() {
    let mut runner = TestRunner::setup().await;
    common::allow_registration_without_challenge(&mut runner).await;
    let manager = create_user(&mut runner, "Batch Manager").await;
    let applicants = [
        create_user(&mut runner, "Batch Applicant One").await,
        create_user(&mut runner, "Batch Applicant Two").await,
        create_user(&mut runner, "Batch Applicant Three").await,
    ];

    let mut sites = Vec::new();
    for (slug, access_policy) in [
        ("batch-managed-one", "open"),
        ("batch-managed-two", "closed"),
        ("batch-unrelated", "open"),
        ("batch-banned", "open"),
        ("batch-private", "private"),
        ("batch-expired", "open"),
        ("batch-deleted", "open"),
        ("batch-public-role", "open"),
        ("batch-settled", "open"),
    ] {
        let site_id = create_site(&mut runner, slug, access_policy).await;
        for applicant in applicants {
            let status = match slug {
                "batch-settled" => "accepted",
                "batch-managed-two" if applicant != applicants[0] => "declined",
                _ => "pending",
            };
            apply(&runner, site_id, applicant, status).await;
        }
        sites.push(site_id);
    }
    let [
        managed_one,
        managed_two,
        _,
        banned,
        private,
        expired,
        deleted,
        public_role,
        settled,
    ] = sites[..]
    else {
        panic!("nine sites should exist");
    };

    for site_id in [managed_one, managed_two, banned, private, deleted, settled] {
        grant_role_management(&runner, site_id, manager, None).await;
    }
    grant_role_management(
        &runner,
        expired,
        manager,
        Some(OffsetDateTime::now_utc() - time::Duration::days(1)),
    )
    .await;
    RelationService::create(
        runner.context(),
        RelationType::SiteBan,
        RelationObject::Site(banned),
        RelationObject::User(manager),
        SYSTEM_USER_ID,
        &SiteBanData {
            banned_until: None,
            public_reason: String::new(),
            private_reason: String::new(),
            age_requirement_ban: false,
        },
    )
    .await
    .expect("ban fixture should insert");
    execute(
        runner.context(),
        "UPDATE site SET deleted_at = now() WHERE site_id = $1",
        vec![deleted.into()],
    )
    .await;
    execute(
        runner.context(),
        "INSERT INTO role_permission (role_id, site_id, resource_type, action) \
         SELECT role_id, site_id, 'role', 'assign' FROM role \
         WHERE site_id = $1 AND is_virtual AND name = 'registered'",
        vec![public_role.into()],
    )
    .await;

    assert_eq!(
        pending(&runner, manager).await,
        [
            (managed_one, "batch-managed-one".to_owned(), 3),
            (managed_two, "batch-managed-two".to_owned(), 1),
            (public_role, "batch-public-role".to_owned(), 3),
        ]
    );
    assert_eq!(
        pending(&runner, applicants[0]).await,
        [(public_role, "batch-public-role".to_owned(), 3)]
    );
    runner.teardown().await;
}

#[tokio::test]
async fn page_watchers_each_receive_one_notification() {
    let mut runner = TestRunner::setup().await;
    common::allow_registration_without_challenge(&mut runner).await;
    let site_id = create_site(&mut runner, "batch-watchers", "open").await;
    let page_id = run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "watched",
            "title": "Watched",
            "alt_title": null,
            "slug": "watched",
            "layout": null,
            "revision_comments": "",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .page_id;

    let actor = create_user(&mut runner, "Batch Actor").await;
    let banned = create_user(&mut runner, "Batch Platform Banned").await;
    let mut recipients = Vec::new();
    for index in 0..12 {
        recipients
            .push(create_user(&mut runner, &format!("Batch Watcher {index}")).await);
    }
    for user_id in recipients.iter().copied().chain([actor, banned]) {
        RelationService::create_page_watch(
            runner.context(),
            CreatePageWatch {
                page_id,
                user_id,
                created_by: user_id,
            },
        )
        .await
        .expect("page watch fixture should insert");
    }
    user::ActiveModel {
        user_id: Set(banned),
        platform_banned_at: Set(Some(OffsetDateTime::now_utc())),
        platform_banned_by: Set(Some(ADMIN_USER_ID)),
        ..Default::default()
    }
    .update(runner.context().transaction())
    .await
    .expect("platform ban fixture should apply");

    let delivered = NotificationService::notify_page_watchers(
        runner.context(),
        NotifyPageWatchers {
            site_id,
            page_id,
            page_slug: "watched",
            page_title: "Watched",
            actor_user_id: actor,
            event: PageWatchEventKind::Edited,
        },
    )
    .await
    .expect("page watchers should be notified");
    assert_eq!(delivered, 12);

    let stored = notification::Entity::find()
        .filter(notification::Column::SiteId.eq(site_id))
        .order_by_asc(notification::Column::UserId)
        .all(runner.context().transaction())
        .await
        .expect("notifications should be readable");
    assert_eq!(
        stored.iter().map(|row| row.user_id).collect::<Vec<_>>(),
        recipients
    );
    for row in stored {
        assert_eq!(row.kind, "page_watch_edit");
        assert_eq!(row.title, "Watched page edited: Watched");
        assert_eq!(row.url.as_deref(), Some("/watched"));
        assert_eq!(row.actor_user_id, Some(actor));
        assert!(row.read_at.is_none() && row.deleted_at.is_none());
    }
    runner.teardown().await;
}
