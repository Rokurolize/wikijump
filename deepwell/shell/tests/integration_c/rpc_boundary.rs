/*
 * tests/integration_c/rpc_boundary.rs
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

use data_encoding::BASE32_NOPAD;
use deepwell::api::{ServerState, build_server_at, build_server_state_without_workers};
use deepwell::config::{Config, Secrets};
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::ErrorType;
use deepwell::models::audit_log::{Column as AuditLogColumn, Entity as AuditLog};
use deepwell::models::known_user::Entity as KnownUser;
use deepwell::models::page::{Column as PageColumn, Entity as PageTable};
use deepwell::models::page_revision::{
    Column as PageRevisionColumn, Entity as PageRevisionTable,
};
use deepwell::models::session::Entity as SessionTable;
use deepwell::services::filter::{CreateFilter, FilterService};
use deepwell::services::forum::{CreateForumCategory, CreateForumGroup};
use deepwell::services::forum_post::CreateForumPost;
use deepwell::services::forum_thread::CreateForumThread;
use deepwell::services::page::{CreatePage, DeletePage, PageService, RestorePage};
use deepwell::services::session::CreateSession;
use deepwell::services::user::{UpdateUserBody, UserService};
use deepwell::services::{
    AuthenticationAttemptService, ForumPostService, ForumService, ForumThreadService,
    ServiceContext, SessionService,
};
use deepwell::types::{Maybe, Reference};
use rust_otp::{Algorithm as TotpAlgorithm, TOTP};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    Statement, TransactionTrait, Value as SqlValue,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::env;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::{SystemTime, UNIX_EPOCH};
use time::format_description::well_known::Rfc3339;

async fn rpc_request(method: &str, params: Value) -> Value {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");
    let (address, handle) =
        build_server_at(state, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .await
            .expect("Unable to start RPC server");

    let response = reqwest::Client::new()
        .post(format!("http://{address}"))
        .bearer_auth(
            env::var("DEEPWELL_RPC_TOKEN").expect("test RPC token must be configured"),
        )
        .header("X-Deepwell-Site-Id", "42")
        .header("X-Deepwell-Page", "category:page")
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        }))
        .send()
        .await
        .expect("RPC request should complete")
        .json()
        .await
        .expect("RPC response should be JSON");

    handle.stop().expect("RPC server should stop");
    handle.stopped().await;
    response
}

fn solve_registration_challenge(
    operation: &str,
    left_operand: i64,
    right_operand: i64,
) -> String {
    match operation {
        "add" => (left_operand + right_operand).to_string(),
        "subtract" => (left_operand - right_operand).to_string(),
        "multiply" => (left_operand * right_operand).to_string(),
        operation => panic!("unknown registration challenge operation: {operation}"),
    }
}

async fn create_user_with_registration_challenge(mut payload: Value) -> Value {
    let ip_address = payload["ip_address"]
        .as_str()
        .expect("user creation fixture must carry an ip_address")
        .to_owned();

    let issued = rpc_request(
        "registration_challenge_issue",
        json!({ "ip_address": ip_address }),
    )
    .await;
    let token = issued["result"]["token"]
        .as_str()
        .unwrap_or_else(|| {
            panic!("registration challenge issue should return a token: {issued}")
        })
        .to_owned();
    let operation = issued["result"]["operation"]
        .as_str()
        .expect("registration challenge should name its operation");
    let left_operand = issued["result"]["left_operand"]
        .as_i64()
        .expect("registration challenge should carry a left operand");
    let right_operand = issued["result"]["right_operand"]
        .as_i64()
        .expect("registration challenge should carry a right operand");
    let response = solve_registration_challenge(operation, left_operand, right_operand);

    let verified = rpc_request(
        "registration_challenge_verify",
        json!({
            "token": token,
            "response": response,
            "ip_address": ip_address,
        }),
    )
    .await;
    let proof_token = verified["result"]["proof_token"]
        .as_str()
        .unwrap_or_else(|| {
            panic!(
                "registration challenge verify should return a proof token: {verified}"
            )
        })
        .to_owned();

    payload["registration_proof"] = json!(proof_token);
    let created = rpc_request("user_create", payload).await;
    if let Some(user_id) = created["result"]["user_id"].as_i64() {
        verify_registered_fixture_user(user_id).await;
    }
    created
}

async fn verify_registered_fixture_user(user_id: i64) {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up fixture verification state");
    let txn = state
        .database
        .begin()
        .await
        .expect("fixture verification transaction should begin");
    let ctx = ServiceContext::new(&state, &txn);
    UserService::update(
        &ctx,
        Reference::Id(user_id),
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        UpdateUserBody {
            email_verified: Maybe::Set(true),
            ..Default::default()
        },
    )
    .await
    .expect("registered fixture user should be marked verified");
    txn.commit()
        .await
        .expect("fixture verification transaction should commit");
}

async fn authentication_bucket_attempts(
    database: &sea_orm::DatabaseConnection,
    bucket_key: &str,
) -> Option<i64> {
    let row = database
        .query_one_raw(Statement::from_sql_and_values(
            database.get_database_backend(),
            "SELECT attempts FROM authentication_attempt WHERE bucket_key = $1",
            [SqlValue::from(bucket_key.to_owned())],
        ))
        .await
        .expect("authentication attempt query should succeed");
    row.map(|row| {
        row.try_get("", "attempts")
            .expect("attempt count should be an integer")
    })
}

async fn local_authoring_request(
    client: &reqwest::Client,
    address: SocketAddr,
    site_id: i64,
    marker: bool,
    id: u64,
    params: Value,
) -> Value {
    let mut request = client
        .post(format!("http://{address}"))
        .bearer_auth(
            env::var("DEEPWELL_RPC_TOKEN").expect("test RPC token must be configured"),
        )
        .header("X-Deepwell-Site-Id", site_id.to_string());
    if marker {
        request = request.header("X-Deepwell-Local-Page-Mutation-Actor", "-1");
    }
    request
        .json(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "page_create",
            "params": params,
        }))
        .send()
        .await
        .expect("local-authoring RPC request should complete")
        .json()
        .await
        .expect("local-authoring RPC response should be JSON")
}

#[tokio::test]
async fn production_rpc_binds_local_page_actor_only_to_the_editable_site() {
    let mut config = Config::integration_testing();
    config.main_domain_no_dot = "wikijump.localhost".to_owned();
    let state = build_server_state_without_workers(config, Secrets::load_for_test())
        .await
        .expect("local-authoring RPC state should build");
    let (address, handle) =
        build_server_at(state, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .await
            .expect("local-authoring RPC server should start");
    let client = reqwest::Client::new();

    let local_site = rpc_request("site_get", json!({"site": "scpaiueouiuiuiui"})).await;
    let local_site_id = local_site["result"]["site_id"]
        .as_i64()
        .expect("seeded editable local site should exist");
    let mirror = rpc_request("site_get", json!({"site": "scp-wiki"})).await;
    let mirror_site_id = mirror["result"]["site_id"]
        .as_i64()
        .expect("seeded SCP-Wiki mirror should exist");
    let slug = format!(
        "local-actor-boundary-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos()
    );
    let page_params = |site_id| {
        json!({
            "site_id": site_id,
            "wikitext": "Local authoring actor RPC boundary fixture.",
            "title": "Local authoring actor RPC boundary fixture",
            "alt_title": null,
            "tags": [],
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "Exercise the local authoring RPC actor boundary",
            "user_id": -1,
            "ip_address": "127.0.0.1",
        })
    };

    let accepted = local_authoring_request(
        &client,
        address,
        local_site_id,
        true,
        1,
        page_params(local_site_id),
    )
    .await;
    assert!(
        accepted.get("result").is_some(),
        "the trusted local-site marker should bind the local actor: {accepted}"
    );

    let mirror_denied = local_authoring_request(
        &client,
        address,
        mirror_site_id,
        true,
        2,
        page_params(mirror_site_id),
    )
    .await;
    assert!(
        mirror_denied.get("error").is_some(),
        "the local actor must not bind to the mirror request site: {mirror_denied}"
    );

    let cross_site_denied = local_authoring_request(
        &client,
        address,
        mirror_site_id,
        true,
        3,
        page_params(local_site_id),
    )
    .await;
    assert!(
        cross_site_denied.get("error").is_some(),
        "a cross-site target must not bind the local actor: {cross_site_denied}"
    );

    let missing_marker_denied = local_authoring_request(
        &client,
        address,
        local_site_id,
        false,
        4,
        page_params(local_site_id),
    )
    .await;
    assert!(
        missing_marker_denied.get("error").is_some(),
        "ordinary anonymous requests must remain unauthenticated: {missing_marker_denied}"
    );

    handle
        .stop()
        .expect("local-authoring RPC server should stop");
    handle.stopped().await;
}

#[tokio::test]
async fn production_rpc_rejects_url_page_slugs_before_normalization() {
    let mut config = Config::integration_testing();
    config.main_domain_no_dot = "wikijump.localhost".to_owned();
    let state = build_server_state_without_workers(config, Secrets::load_for_test())
        .await
        .expect("URL slug RPC state should build");
    let (address, handle) =
        build_server_at(state, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .await
            .expect("URL slug RPC server should start");
    let client = reqwest::Client::new();

    let local_site = rpc_request("site_get", json!({"site": "scpaiueouiuiuiui"})).await;
    let site_id = local_site["result"]["site_id"]
        .as_i64()
        .expect("seeded editable local site should exist");
    let flattened_slug = "https-scp-wiki-wikidot-com-scp-001";

    let rejected = local_authoring_request(
        &client,
        address,
        site_id,
        true,
        1,
        json!({
            "site_id": site_id,
            "wikitext": "URL slug RPC boundary fixture.",
            "title": "URL slug RPC boundary fixture",
            "alt_title": null,
            "tags": [],
            "slug": "https://scp-wiki.wikidot.com/scp-001",
            "layout": "wikidot",
            "revision_comments": "Reject a URL page slug at the RPC boundary",
            "user_id": -1,
            "ip_address": "127.0.0.1",
        }),
    )
    .await;
    assert_eq!(
        rejected["error"]["code"],
        ErrorType::PageSlugIsUrl.code(),
        "a URL slug must fail with the typed error: {rejected}",
    );
    assert_eq!(
        rejected["error"]["message"],
        ErrorType::PageSlugIsUrl.summary(),
    );

    let absent = rpc_request(
        "page_get",
        json!({"site_id": site_id, "page": flattened_slug}),
    )
    .await;
    assert_eq!(
        absent["result"],
        Value::Null,
        "a rejected URL slug must not create the normalized page: {absent}",
    );

    handle.stop().expect("URL slug RPC server should stop");
    handle.stopped().await;
}

#[tokio::test]
async fn production_rpc_serializes_page_restrictions_and_requires_authentication() {
    let response = rpc_request(
        "page_set_restrictions",
        json!({
            "site_id": 42,
            "page_id": 1,
            "source_restricted": true,
            "history_restricted": false,
            "user_id": -1,
            "ip_address": "127.0.0.1",
        }),
    )
    .await;

    assert_eq!(
        response["error"]["code"],
        ErrorType::NotAuthenticated.code(),
        "page_set_restrictions must deserialize and reach its authentication gate: {response}",
    );
}

#[tokio::test]
async fn production_rpc_serializes_file_set_description_and_requires_authentication() {
    let response = rpc_request(
        "file_set_description",
        json!({
            "site_id": 42,
            "page_id": 1,
            "file_id": 7,
            "user_id": -1,
            "description": "Updated by moderator",
            "ip_address": "127.0.0.1",
        }),
    )
    .await;

    assert_eq!(
        response["error"]["code"],
        ErrorType::NotAuthenticated.code(),
        "file_set_description must deserialize and reach its authentication gate: {response}",
    );
}

#[tokio::test]
async fn production_rpc_stack_registers_member_admin_methods() {
    let member_list = rpc_request(
        "member_list",
        json!({"site_id": 42, "user_id": null, "offset": 0, "limit": 1}),
    )
    .await;
    assert_eq!(
        member_list["error"]["code"],
        ErrorType::NotAuthenticated.code(),
        "member_list should reach its authorization check rather than method-missing: {member_list}",
    );

    let grant = rpc_request(
        "user_role_grant",
        json!({
            "site_id": 42,
            "user_id": 42,
            "role_id": 42,
            "assigning_user_id": -1,
            "expires_at": null,
            "ip_address": "127.0.0.1",
        }),
    )
    .await;
    assert_eq!(
        grant["error"]["code"],
        ErrorType::NotAuthenticated.code(),
        "user_role_grant should reach its authorization check rather than method-missing: {grant}",
    );

    for (method, params) in [
        (
            "filter_list",
            json!({
                "site_id": 42,
                "filter_type": null,
                "deleted": null,
                "cursor": null,
                "limit": 10,
            }),
        ),
        ("filter_get", json!({"filter_id": 1})),
        (
            "filter_create",
            json!({
                "site_id": 42,
                "affects_user": false,
                "affects_email": false,
                "affects_page": true,
                "affects_file": false,
                "affects_forum": false,
                "case_sensitive": true,
                "regex": "needle",
                "description": "test filter",
                "ip_address": "127.0.0.1",
            }),
        ),
        (
            "filter_update",
            json!({
                "filter_id": 1,
                "regex": "needle",
                "ip_address": "127.0.0.1",
            }),
        ),
        (
            "filter_delete",
            json!({"filter_id": 1, "ip_address": "127.0.0.1"}),
        ),
        (
            "filter_restore",
            json!({"filter_id": 1, "ip_address": "127.0.0.1"}),
        ),
    ] {
        let response = rpc_request(method, params).await;
        assert_eq!(
            response["error"]["code"],
            ErrorType::NotAuthenticated.code(),
            "{method} should reach its authorization check rather than method-missing: {response}",
        );
    }

    let revoke = rpc_request(
        "user_role_revoke",
        json!({
            "site_id": 42,
            "user_id": 42,
            "role_id": 42,
            "revoking_user_id": -1,
            "ip_address": "127.0.0.1",
        }),
    )
    .await;
    assert_eq!(
        revoke["error"]["code"],
        ErrorType::NotAuthenticated.code(),
        "user_role_revoke should reach its authorization check rather than method-missing: {revoke}",
    );
}

#[tokio::test]
async fn contact_methods_are_registered_on_the_production_stack() {
    let list = rpc_request("contact_list", json!({})).await;
    assert_eq!(
        list["error"]["code"],
        ErrorType::NotAuthenticated.code(),
        "contact_list should reach its authorization check rather than method-missing: {list}",
    );

    for (method, params) in [
        ("contact_request_send", json!({"user_id": 42})),
        ("contact_request_accept", json!({"relation_id": 42})),
        ("contact_request_decline", json!({"relation_id": 42})),
        ("contact_request_cancel", json!({"relation_id": 42})),
        ("contact_remove", json!({"relation_id": 42})),
    ] {
        let response = rpc_request(method, params).await;
        assert_eq!(
            response["error"]["code"],
            ErrorType::NotAuthenticated.code(),
            "{method} should reach its authorization check rather than method-missing: {response}",
        );
    }
}

#[tokio::test]
async fn site_block_methods_are_registered_on_the_production_stack() {
    for (method, params) in [
        ("site_block_create", json!({"site": "test"})),
        ("site_block_remove", json!({"relation_id": 42})),
        ("site_block_list", json!({})),
    ] {
        let response = rpc_request(method, params).await;
        assert_eq!(
            response["error"]["code"],
            ErrorType::NotAuthenticated.code(),
            "{method} should reach its authorization check rather than method-missing: {response}",
        );
    }
}

#[tokio::test]
async fn production_rpc_stack_registers_message_read_methods() {
    for (method, params) in [
        ("message_inbox_list", json!({"offset": 0, "limit": 1})),
        ("message_sent_list", json!({"offset": 0, "limit": 1})),
        (
            "message_get",
            json!({"record_id": "c00000000000000000000000"}),
        ),
        (
            "message_mark_read",
            json!({"record_id": "c00000000000000000000000"}),
        ),
        (
            "message_mark_unread",
            json!({"record_id": "c00000000000000000000000"}),
        ),
        ("message_draft_list", json!({"offset": 0, "limit": 1})),
        (
            "message_draft_get",
            json!({"message_draft_id": "c00000000000000000000000"}),
        ),
    ] {
        let response = rpc_request(method, params).await;
        assert_eq!(
            response["error"]["code"],
            ErrorType::NotAuthenticated.code(),
            "{method} should reach its authorization check rather than method-missing: {response}",
        );
    }
}

#[tokio::test]
async fn production_rpc_stack_registers_text_block_get() {
    let response = rpc_request("text_block_get", json!({})).await;
    assert_ne!(
        response["error"]["code"],
        json!(-32601),
        "text_block_get should be registered on the production RPC stack: {response}",
    );
}

#[tokio::test]
async fn production_rpc_stack_dispatches_registered_method() {
    let response = rpc_request("echo", json!({"value": 42})).await;
    assert_eq!(response["result"], json!({"value": 42}));
    assert_eq!(response["id"], 1);
}

#[tokio::test]
async fn production_rpc_stack_converts_endpoint_errors() {
    let response = rpc_request("error", json!([])).await;
    assert!(response.get("result").is_none());
    assert_eq!(response["error"]["code"], ErrorType::BadRequest.code());
    assert_eq!(
        response["error"]["message"],
        ErrorType::BadRequest.summary(),
    );
    assert!(
        response["error"]["data"]["call_trace"]
            .as_str()
            .is_some_and(|trace| trace.contains("always fails")),
    );
}

#[tokio::test]
async fn production_rpc_stack_registers_page_watchers() {
    let response =
        rpc_request("page_watchers", json!({"site_id": 42, "page_id": 42})).await;

    assert_eq!(response["error"]["code"], ErrorType::PageNotFound.code());
    assert_ne!(response["error"]["code"], -32601);
}

#[tokio::test]
async fn page_query_methods_are_registered_on_the_production_stack() {
    let payload = json!({
        "version": 1,
        "site_id": 0,
        "category": {"included": "all", "excluded": []},
        "tags": {"any_present": [], "all_present": [], "none_present": [], "untagged": false},
        "order": {"property": "created_at", "ascending": false},
        "pagination": {"offset": 0, "limit": 10, "per_page": 10, "reversed": false}
    });

    for method in ["page_query_find", "page_query_count"] {
        let response = rpc_request(method, payload.clone()).await;
        assert_ne!(
            response["error"]["code"],
            json!(-32601),
            "{method} should be registered on the production RPC stack: {response}",
        );
        assert_ne!(
            response["error"]["code"],
            json!(-32602),
            "{method} should deserialize the pinned DTO shape: {response}",
        );
    }
}

#[tokio::test]
async fn production_rpc_stack_registers_page_who_rated() {
    let response =
        rpc_request("page_who_rated", json!({"site_id": 42, "page_id": 42})).await;

    assert_eq!(
        response["error"]["code"],
        ErrorType::PermissionDenied.code()
    );
    assert_ne!(response["error"]["code"], -32601);
}

#[tokio::test]
async fn production_rpc_stack_registers_user_vote_history() {
    let response = rpc_request(
        "vote_list_user",
        json!({"site_id": 42, "user_id": 1, "limit": 10}),
    )
    .await;

    assert_eq!(
        response["error"]["code"],
        ErrorType::PermissionDenied.code(),
        "user vote history must stay private to its actor: {response}",
    );
    assert_ne!(response["error"]["code"], -32601);
    assert_ne!(response["error"]["code"], -32602);
}

async fn rpc_request_with_session(
    session_token: &str,
    method: &str,
    params: Value,
) -> Value {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");
    let (address, handle) =
        build_server_at(state, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
            .await
            .expect("Unable to start RPC server");

    let response = reqwest::Client::new()
        .post(format!("http://{address}"))
        .bearer_auth(
            env::var("DEEPWELL_RPC_TOKEN").expect("test RPC token must be configured"),
        )
        .header("X-Deepwell-Site-Id", "42")
        .header("X-Deepwell-Page", "category:page")
        .header("X-Deepwell-Session-Token", session_token)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        }))
        .send()
        .await
        .expect("RPC request should complete")
        .json()
        .await
        .expect("RPC response should be JSON");

    handle.stop().expect("RPC server should stop");
    handle.stopped().await;
    response
}

#[tokio::test]
async fn production_rpc_stack_rolls_back_internal_failure_writes() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");

    let session_token = {
        let txn = state
            .database
            .begin()
            .await
            .expect("Unable to start session transaction");
        let ctx = ServiceContext::new(&state, &txn);
        let token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: ADMIN_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "rpc-boundary-rollback-probe".to_owned(),
                restricted: false,
            },
        )
        .await
        .expect("admin session should be created");
        txn.commit()
            .await
            .expect("session transaction should commit");
        token
    };

    let probe_id = 1_000_000_000_i64
        + (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .subsec_nanos() as i64)
            .rem_euclid(500_000_000);

    let response = rpc_request_with_session(
        &session_token,
        "user_create",
        json!({
            "user_type": "regular",
            "name": "rpc-boundary-rollback-probe",
            "email": "rpc-boundary-rollback-probe@example.com",
            "locales": ["en", "en"],
            "password": "password",
            "bypass_filter": true,
            "bypass_email_verification": true,
            "override_user_id": probe_id,
            "ip_address": "192.0.2.1",
        }),
    )
    .await;

    assert!(
        response.get("result").is_none(),
        "duplicate locales must be rejected: {response}",
    );
    assert_eq!(
        response["error"]["code"],
        ErrorType::BadRequest.code(),
        "the probe must reach locale validation after its placeholder write: {response}",
    );

    let txn = state
        .database
        .begin()
        .await
        .expect("Unable to start verification transaction");
    let placeholder = KnownUser::find_by_id(probe_id)
        .one(&txn)
        .await
        .expect("known_user lookup should succeed");
    txn.rollback()
        .await
        .expect("verification transaction should roll back");

    assert!(
        placeholder.is_none(),
        "an internal failure must roll back the known_user placeholder insert",
    );

    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM known_user WHERE user_id = {probe_id}"
        ))
        .await
        .ok();
    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM session WHERE session_token = '{}'",
            session_token.replace('\'', "''"),
        ))
        .await
        .ok();
}

#[tokio::test]
async fn production_filter_rejection_audit_survives_endpoint_rollback() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");

    let session_token = {
        let txn = state
            .database
            .begin()
            .await
            .expect("Unable to start session transaction");
        let ctx = ServiceContext::new(&state, &txn);
        let token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: ADMIN_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "rpc-boundary-filter-audit-probe".to_owned(),
                restricted: false,
            },
        )
        .await
        .expect("admin session should be created");
        txn.commit()
            .await
            .expect("session transaction should commit");
        token
    };

    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let blocked_name = format!("wikidot-audit-durability-{suffix}");
    let rejected = create_user_with_registration_challenge(json!({
        "user_type": "regular",
        "name": blocked_name,
        "email": format!("audit-durability-{suffix}@example.com"),
        "locales": ["en"],
        "password": "audit-durability-password",
        "ip_address": "192.0.2.73",
    }))
    .await;

    assert!(
        rejected.get("result").is_none(),
        "the seeded wikidot user filter must reject registration: {rejected}",
    );
    assert_eq!(rejected["error"]["code"], json!(5100));
    let filter_error_data = rejected["error"]["data"]["extra"]
        .as_array()
        .and_then(|entries| entries.iter().find(|entry| entry["field"].is_string()))
        .unwrap_or_else(|| panic!("filter failure payload is missing: {rejected}"));
    assert_eq!(filter_error_data["field"], json!("name"));
    assert_eq!(filter_error_data["value"], json!(blocked_name));
    assert!(
        filter_error_data["failed_count"].as_u64().unwrap_or(0) >= 1,
        "filter failure shape must retain its failed count: {rejected}",
    );
    let public_error = rejected["error"].to_string();
    assert!(!public_error.contains("\"regex\""));
    assert!(!public_error.contains("Reserved name"));

    let needle = blocked_name.replace('\'', "''");
    let row = state
        .database
        .query_one_raw(Statement::from_sql_and_values(
            state.database.get_database_backend(),
            "SELECT event_id FROM audit_log WHERE event_type = 'filter.violation' AND extra_string_1 LIKE '%' || $1 || '%' ORDER BY event_id DESC LIMIT 1",
            [SqlValue::from(needle)],
        ))
        .await
        .expect("durable audit lookup should succeed")
        .unwrap_or_else(|| {
            panic!("filter rejection must commit audit evidence even though the endpoint rolled back")
        });
    let event_id: i64 = row
        .try_get("", "event_id")
        .expect("durable audit event id should be an integer");

    let audit = rpc_request_with_session(
        &session_token,
        "audit_log_get",
        json!({"event_id": event_id}),
    )
    .await;
    assert_eq!(
        audit["result"]["event_type"],
        json!("filter.violation"),
        "{audit}"
    );
    assert!(
        matches!(
            audit["result"]["metadata"]["field"].as_str(),
            Some("name" | "slug")
        ),
        "{audit}"
    );
    assert!(
        audit["result"]["ip_address"].as_str().is_some(),
        "platform staff must receive the rejection IP through the typed audit view: {audit}",
    );
    assert_eq!(
        audit["result"]["metadata"]["regex_redacted"],
        json!(true),
        "{audit}",
    );
    assert_eq!(
        audit["result"]["metadata"]["submitted_value_redacted"],
        json!(true),
        "{audit}",
    );
    let projected = audit["result"].to_string();
    assert!(!projected.contains(&blocked_name));
    assert!(!projected.contains("Reserved name"));
    assert!(!projected.contains("extra_string"));

    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM session WHERE session_token = '{}'",
            session_token.replace('\'', "''"),
        ))
        .await
        .ok();
}

#[tokio::test]
async fn production_rpc_stack_commits_terminal_mfa_rejection_state() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");

    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let name = format!("Rpc Boundary Mfa {suffix}");
    let email = format!("rpc-boundary-mfa-{suffix}@example.com");
    let password = "rpc-boundary-mfa-password";

    let created = create_user_with_registration_challenge(json!({
        "user_type": "regular",
        "name": name,
        "email": email,
        "locales": ["en"],
        "password": password,
        "ip_address": "192.0.2.1",
    }))
    .await;
    let user_id = created["result"]["user_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("user_create should return a user id: {created}"));

    let login = rpc_request(
        "login",
        json!({
            "name_or_email": name,
            "password": password,
            "ip_address": "192.0.2.1",
            "user_agent": "rpc-boundary-mfa",
        }),
    )
    .await;
    assert_eq!(
        login["result"]["needs_mfa"],
        json!(false),
        "first login should not require MFA: {login}",
    );
    let session_token = login["result"]["session_token"]
        .as_str()
        .expect("login should return a session token")
        .to_owned();

    let setup = rpc_request(
        "mfa_setup",
        json!({
            "user_id": user_id,
            "session_token": session_token,
            "ip_address": "192.0.2.1",
        }),
    )
    .await;
    let secret = setup["result"]["totp_secret"]
        .as_str()
        .unwrap_or_else(|| panic!("mfa_setup should return a TOTP secret: {setup}"))
        .to_owned();

    let mfa_login = rpc_request(
        "login",
        json!({
            "name_or_email": name,
            "password": password,
            "ip_address": "192.0.2.1",
            "user_agent": "rpc-boundary-mfa",
        }),
    )
    .await;
    assert_eq!(
        mfa_login["result"]["needs_mfa"],
        json!(true),
        "second login should require MFA: {mfa_login}",
    );
    let restricted_token = mfa_login["result"]["session_token"]
        .as_str()
        .expect("MFA login should return a restricted session token")
        .to_owned();

    let secret_bytes = BASE32_NOPAD
        .decode(secret.as_bytes())
        .expect("generated TOTP secret should be valid base32");
    let totp = TOTP::builder()
        .secret(secret_bytes)
        .algorithm(TotpAlgorithm::SHA256)
        .digits(state.config.totp_digits)
        .time_step(state.config.totp_time_step)
        .build()
        .expect("TOTP builder should accept Deepwell configuration");
    let timestamp = crate::common::wait_for_fresh_totp_window(
        state.config.totp_time_step,
        state.config.totp_time_skew,
        5,
    )
    .await;
    let valid_code = totp.generate_at(timestamp).to_string();
    let wrong_code = crate::common::wrong_totp_code(
        &totp,
        timestamp,
        state.config.totp_time_step,
        state.config.totp_digits,
    );

    let rejected = rpc_request(
        "mfa_verify",
        json!({
            "session_token": restricted_token,
            "totp_or_code": wrong_code,
            "ip_address": "192.0.2.1",
            "user_agent": "rpc-boundary-mfa",
        }),
    )
    .await;
    assert_eq!(
        rejected["error"]["code"],
        ErrorType::InvalidAuthentication.code(),
        "a wrong TOTP must be rejected: {rejected}",
    );

    let txn = state
        .database
        .begin()
        .await
        .expect("Unable to start verification transaction");
    let session = SessionTable::find_by_id(restricted_token.clone())
        .one(&txn)
        .await
        .expect("session lookup should succeed");
    txn.rollback()
        .await
        .expect("verification transaction should roll back");

    assert_eq!(
        session
            .expect("restricted session should exist")
            .mfa_failed_attempts,
        1,
        "a terminal MFA rejection must persist the failed-attempt counter",
    );

    for _ in 0..4 {
        let rejected = rpc_request(
            "mfa_verify",
            json!({
                "session_token": restricted_token,
                "totp_or_code": wrong_code,
                "ip_address": "192.0.2.1",
                "user_agent": "rpc-boundary-mfa",
            }),
        )
        .await;
        assert_eq!(
            rejected["error"]["code"],
            ErrorType::InvalidAuthentication.code(),
            "a wrong TOTP must be rejected: {rejected}",
        );
    }

    let fresh_login = rpc_request(
        "login",
        json!({
            "name_or_email": name,
            "password": password,
            "ip_address": "192.0.2.1",
            "user_agent": "rpc-boundary-mfa-fresh-session",
        }),
    )
    .await;
    let fresh_token = fresh_login["result"]["session_token"]
        .as_str()
        .expect("fresh login should return a restricted session token")
        .to_owned();
    let fresh_rejected = rpc_request(
        "mfa_verify",
        json!({
            "session_token": fresh_token,
            "totp_or_code": valid_code,
            "ip_address": "192.0.2.1",
            "user_agent": "rpc-boundary-mfa-fresh-session",
        }),
    )
    .await;
    assert_eq!(
        fresh_rejected["error"]["code"],
        ErrorType::InvalidAuthentication.code(),
        "a new restricted session must not restore the MFA guess budget: {fresh_rejected}",
    );

    let login_ip_bucket = AuthenticationAttemptService::login_ip_bucket("192.0.2.1");
    for statement in [
        format!("DELETE FROM session WHERE user_id = {user_id}"),
        format!(
            "DELETE FROM authentication_attempt WHERE bucket_key IN ('mfa:user:{user_id}', 'login:user:{user_id}', '{login_ip_bucket}')"
        ),
        format!("DELETE FROM \"user\" WHERE user_id = {user_id}"),
        format!("DELETE FROM known_user WHERE user_id = {user_id}"),
    ] {
        state.database.execute_unprepared(&statement).await.ok();
    }
}

#[tokio::test]
async fn production_rpc_stack_commits_password_failure_buckets() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let name = format!("Rpc Boundary Login {suffix}");
    let ip_address = "198.51.100.17";

    let created = create_user_with_registration_challenge(json!({
        "user_type": "regular",
        "name": name,
        "email": format!("rpc-boundary-login-{suffix}@example.com"),
        "locales": ["en"],
        "password": "rpc-boundary-login-password",
        "ip_address": ip_address,
    }))
    .await;
    let user_id = created["result"]["user_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("user_create should return a user id: {created}"));

    let mut rejection_code = None;
    for _ in 0..2 {
        let rejected = rpc_request(
            "login",
            json!({
                "name_or_email": name,
                "password": "wrong-rpc-boundary-login-password",
                "ip_address": ip_address,
                "user_agent": "rpc-boundary-login",
            }),
        )
        .await;
        let code = rejected["error"]["code"]
            .as_i64()
            .unwrap_or_else(|| panic!("bad password should be rejected: {rejected}"));
        assert_eq!(code, i64::from(ErrorType::InvalidAuthentication.code()));
        if let Some(previous_code) = rejection_code {
            assert_eq!(code, previous_code, "bad login responses stay generic");
        } else {
            rejection_code = Some(code);
        }
    }

    let login_ip_bucket = AuthenticationAttemptService::login_ip_bucket(ip_address);
    let login_pair_bucket =
        AuthenticationAttemptService::login_user_ip_bucket(user_id, ip_address);
    for (bucket_key, expected) in [
        (format!("login:user:{user_id}"), 2_i64),
        (login_pair_bucket.clone(), 2_i64),
        (login_ip_bucket.clone(), 2_i64),
    ] {
        let row = state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                state.database.get_database_backend(),
                "SELECT attempts FROM authentication_attempt WHERE bucket_key = $1",
                [SqlValue::from(bucket_key.clone())],
            ))
            .await
            .expect("authentication attempt query should succeed")
            .unwrap_or_else(|| panic!("expected persisted auth bucket {bucket_key}"));
        let attempts: i64 = row
            .try_get("", "attempts")
            .expect("attempt count should be an integer");
        assert_eq!(attempts, expected, "bucket {bucket_key} should persist");
    }

    let successful_login = rpc_request(
        "login",
        json!({
            "name_or_email": name,
            "password": "rpc-boundary-login-password",
            "ip_address": ip_address,
            "user_agent": "rpc-boundary-login-success",
        }),
    )
    .await;
    assert!(
        successful_login["result"]["session_token"].is_string(),
        "a valid password should log in and clear prior failure buckets: {successful_login}",
    );
    assert_eq!(
        authentication_bucket_attempts(&state.database, &login_pair_bucket).await,
        None,
        "successful login should clear its own (account, IP) bucket",
    );
    for bucket_key in [format!("login:user:{user_id}"), login_ip_bucket.clone()] {
        assert_eq!(
            authentication_bucket_attempts(&state.database, &bucket_key).await,
            Some(2),
            "successful login must only release its own reservation from the \
             shared bucket {bucket_key}, leaving the failure count intact",
        );
    }

    for statement in [
        format!(
            "DELETE FROM authentication_attempt WHERE bucket_key IN ('login:user:{user_id}', '{login_pair_bucket}', '{login_ip_bucket}')"
        ),
        format!("DELETE FROM session WHERE user_id = {user_id}"),
        format!("DELETE FROM \"user\" WHERE user_id = {user_id}"),
        format!("DELETE FROM known_user WHERE user_id = {user_id}"),
    ] {
        state.database.execute_unprepared(&statement).await.ok();
    }
}

#[tokio::test]
async fn production_rpc_login_lockout_is_scoped_to_the_source_ip() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let name = format!("Rpc Boundary Lockout {suffix}");
    let password = "rpc-boundary-lockout-password";
    let attacker_ip = "203.0.113.9";
    let owner_ip = "192.0.2.77";

    let created = create_user_with_registration_challenge(json!({
        "user_type": "regular",
        "name": name,
        "email": format!("rpc-boundary-lockout-{suffix}@example.com"),
        "locales": ["en"],
        "password": password,
        "ip_address": attacker_ip,
    }))
    .await;
    let user_id = created["result"]["user_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("user_create should return a user id: {created}"));

    for _ in 0..11 {
        let rejected = rpc_request(
            "login",
            json!({
                "name_or_email": name,
                "password": "wrong-rpc-boundary-lockout-password",
                "ip_address": attacker_ip,
                "user_agent": "rpc-boundary-lockout-attacker",
            }),
        )
        .await;
        assert_eq!(
            rejected["error"]["code"].as_i64(),
            Some(i64::from(ErrorType::InvalidAuthentication.code())),
            "bad password should be rejected: {rejected}",
        );
    }

    let pair_bucket =
        AuthenticationAttemptService::login_user_ip_bucket(user_id, attacker_ip);
    assert_eq!(
        authentication_bucket_attempts(&state.database, &pair_bucket).await,
        Some(11),
        "the (account, IP) bucket should saturate from the attacking source",
    );
    assert_eq!(
        authentication_bucket_attempts(
            &state.database,
            &format!("login:user:{user_id}"),
        )
        .await,
        Some(10),
        "the account-global bucket should only count attempts that passed the pair reserve",
    );

    let refused = rpc_request(
        "login",
        json!({
            "name_or_email": name,
            "password": password,
            "ip_address": attacker_ip,
            "user_agent": "rpc-boundary-lockout-owner-same-ip",
        }),
    )
    .await;
    assert_eq!(
        refused["error"]["code"].as_i64(),
        Some(i64::from(ErrorType::InvalidAuthentication.code())),
        "the strict lockout must still refuse even the correct password from the saturated source: {refused}",
    );

    let login = rpc_request(
        "login",
        json!({
            "name_or_email": name,
            "password": password,
            "ip_address": owner_ip,
            "user_agent": "rpc-boundary-lockout-owner",
        }),
    )
    .await;
    assert!(
        login["result"]["session_token"].is_string(),
        "a lockout earned from one source IP must not refuse the owner logging in from another IP: {login}",
    );
    assert_eq!(
        authentication_bucket_attempts(
            &state.database,
            &format!("login:user:{user_id}"),
        )
        .await,
        Some(10),
        "the owner's success must not erase failures recorded against the account-global bucket",
    );

    let attacker_ip_bucket = AuthenticationAttemptService::login_ip_bucket(attacker_ip);
    let owner_ip_bucket = AuthenticationAttemptService::login_ip_bucket(owner_ip);
    for statement in [
        format!(
            "DELETE FROM authentication_attempt WHERE bucket_key LIKE 'login:user:{user_id}%' OR bucket_key IN ('{attacker_ip_bucket}', '{owner_ip_bucket}')"
        ),
        format!("DELETE FROM session WHERE user_id = {user_id}"),
        format!("DELETE FROM \"user\" WHERE user_id = {user_id}"),
        format!("DELETE FROM known_user WHERE user_id = {user_id}"),
    ] {
        state.database.execute_unprepared(&statement).await.ok();
    }
}

#[tokio::test]
async fn production_rpc_successful_login_keeps_shared_ip_bucket() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let ip_address = "198.51.100.23";
    let own_password = "rpc-boundary-spray-own-password";

    let mut user_ids = Vec::new();
    let create_user = |label: &str, user_password: &str| {
        let name = format!("Rpc Boundary Spray {label} {suffix}");
        let email = format!("rpc-boundary-spray-{label}-{suffix}@example.com");
        let password = user_password.to_owned();
        async move {
            let created = create_user_with_registration_challenge(json!({
                "user_type": "regular",
                "name": name,
                "email": email,
                "locales": ["en"],
                "password": password,
                "ip_address": ip_address,
            }))
            .await;
            let user_id = created["result"]["user_id"].as_i64().unwrap_or_else(|| {
                panic!("user_create should return a user id: {created}")
            });
            (name, user_id)
        }
    };

    let mut target_names = Vec::new();
    for label in ["one", "two", "three"] {
        let (target_name, target_id) =
            create_user(label, "rpc-boundary-spray-target-password").await;
        target_names.push(target_name);
        user_ids.push(target_id);
    }
    let (own_name, own_id) = create_user("own", own_password).await;
    user_ids.push(own_id);

    for target_name in &target_names {
        for _ in 0..4 {
            let rejected = rpc_request(
                "login",
                json!({
                    "name_or_email": target_name,
                    "password": "wrong-rpc-boundary-spray-password",
                    "ip_address": ip_address,
                    "user_agent": "rpc-boundary-spray",
                }),
            )
            .await;
            assert_eq!(
                rejected["error"]["code"].as_i64(),
                Some(i64::from(ErrorType::InvalidAuthentication.code())),
                "bad password should be rejected: {rejected}",
            );
        }
    }

    let ip_bucket = AuthenticationAttemptService::login_ip_bucket(ip_address);
    assert_eq!(
        authentication_bucket_attempts(&state.database, &ip_bucket).await,
        Some(12),
        "failures spread across accounts should accumulate in the shared IP bucket",
    );

    let login = rpc_request(
        "login",
        json!({
            "name_or_email": own_name,
            "password": own_password,
            "ip_address": ip_address,
            "user_agent": "rpc-boundary-spray-own",
        }),
    )
    .await;
    assert!(
        login["result"]["session_token"].is_string(),
        "the attacker's own login should succeed: {login}",
    );
    assert_eq!(
        authentication_bucket_attempts(&state.database, &ip_bucket).await,
        Some(12),
        "one successful login must not clear the shared IP bucket that other accounts' failures filled",
    );

    for user_id in user_ids {
        for statement in [
            format!(
                "DELETE FROM authentication_attempt WHERE bucket_key LIKE 'login:user:{user_id}%'"
            ),
            format!("DELETE FROM session WHERE user_id = {user_id}"),
            format!("DELETE FROM \"user\" WHERE user_id = {user_id}"),
            format!("DELETE FROM known_user WHERE user_id = {user_id}"),
        ] {
            state.database.execute_unprepared(&statement).await.ok();
        }
    }
    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM authentication_attempt WHERE bucket_key = '{ip_bucket}'"
        ))
        .await
        .ok();
}

#[tokio::test]
async fn production_rpc_mfa_disable_attempts_persist_and_lock_out() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let ip_address = "192.0.2.14";
    let password = "rpc-boundary-mfa-disable-password";

    let build_totp = |secret: &str| -> TOTP {
        let secret_bytes = BASE32_NOPAD
            .decode(secret.as_bytes())
            .expect("generated TOTP secret should be valid base32");
        TOTP::builder()
            .secret(secret_bytes)
            .algorithm(TotpAlgorithm::SHA256)
            .digits(state.config.totp_digits)
            .time_step(state.config.totp_time_step)
            .build()
            .expect("TOTP builder should accept Deepwell configuration")
    };
    let valid_code = |secret: &str| {
        let totp = build_totp(secret);
        let time_step = state.config.totp_time_step;
        let time_skew = state.config.totp_time_skew;
        async move {
            let timestamp =
                crate::common::wait_for_fresh_totp_window(time_step, time_skew, 5).await;
            totp.generate_at(timestamp).to_string()
        }
    };
    let wrong_code = |secret: &str| -> String {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_secs()
            .checked_add_signed(state.config.totp_time_skew)
            .expect("configured TOTP time offset should produce a valid timestamp");
        crate::common::wrong_totp_code(
            &build_totp(secret),
            timestamp,
            state.config.totp_time_step,
            state.config.totp_digits,
        )
    };

    let setup_user = |label: &str| {
        let name = format!("Rpc Boundary Mfa Disable {label} {suffix}");
        let email = format!("rpc-boundary-mfa-disable-{label}-{suffix}@example.com");
        async move {
            let created = create_user_with_registration_challenge(json!({
                "user_type": "regular",
                "name": name,
                "email": email,
                "locales": ["en"],
                "password": password,
                "ip_address": ip_address,
            }))
            .await;
            let user_id = created["result"]["user_id"].as_i64().unwrap_or_else(|| {
                panic!("user_create should return a user id: {created}")
            });

            let login = rpc_request(
                "login",
                json!({
                    "name_or_email": name,
                    "password": password,
                    "ip_address": ip_address,
                    "user_agent": "rpc-boundary-mfa-disable",
                }),
            )
            .await;
            let session_token = login["result"]["session_token"]
                .as_str()
                .unwrap_or_else(|| panic!("login should return a session token: {login}"))
                .to_owned();

            let setup = rpc_request(
                "mfa_setup",
                json!({
                    "user_id": user_id,
                    "session_token": session_token,
                    "ip_address": ip_address,
                }),
            )
            .await;
            let secret = setup["result"]["totp_secret"]
                .as_str()
                .unwrap_or_else(|| {
                    panic!("mfa_setup should return a TOTP secret: {setup}")
                })
                .to_owned();

            (user_id, session_token, secret)
        }
    };

    let disable = |user_id: i64, session_token: String, code: String| async move {
        rpc_request(
            "mfa_disable",
            json!({
                "user_id": user_id,
                "session_token": session_token,
                "ip_address": ip_address,
                "password": password,
                "totp_or_code": code,
            }),
        )
        .await
    };

    let (user_id, session_token, secret) = setup_user("first").await;
    let mfa_bucket = format!("mfa:user:{user_id}");
    for _ in 0..3 {
        let rejected = disable(user_id, session_token.clone(), wrong_code(&secret)).await;
        assert!(
            rejected.get("error").is_some(),
            "a wrong second factor must reject the disable: {rejected}",
        );
    }
    assert_eq!(
        authentication_bucket_attempts(&state.database, &mfa_bucket).await,
        Some(3),
        "failed mfa_disable attempts must persist their throttle reservation",
    );

    let disabled =
        disable(user_id, session_token.clone(), valid_code(&secret).await).await;
    assert!(
        disabled.get("error").is_none(),
        "a correct disable before the cap should succeed: {disabled}",
    );
    assert_eq!(
        authentication_bucket_attempts(&state.database, &mfa_bucket).await,
        None,
        "a successful disable should clear the MFA bucket",
    );

    let (user_id_2, session_token_2, secret_2) = setup_user("second").await;
    let mfa_bucket_2 = format!("mfa:user:{user_id_2}");
    for _ in 0..5 {
        let rejected =
            disable(user_id_2, session_token_2.clone(), wrong_code(&secret_2)).await;
        assert!(
            rejected.get("error").is_some(),
            "a wrong second factor must reject the disable: {rejected}",
        );
    }
    assert_eq!(
        authentication_bucket_attempts(&state.database, &mfa_bucket_2).await,
        Some(5),
        "failed mfa_disable attempts should accumulate to the cap",
    );

    let refused = disable(
        user_id_2,
        session_token_2.clone(),
        valid_code(&secret_2).await,
    )
    .await;
    assert!(
        refused.get("error").is_some(),
        "once the MFA bucket is saturated, even a correct disable must be refused: {refused}",
    );

    let ip_bucket = AuthenticationAttemptService::login_ip_bucket(ip_address);
    for user_id in [user_id, user_id_2] {
        for statement in [
            format!(
                "DELETE FROM authentication_attempt WHERE bucket_key LIKE 'login:user:{user_id}%' OR bucket_key = 'mfa:user:{user_id}'"
            ),
            format!("DELETE FROM session WHERE user_id = {user_id}"),
            format!("DELETE FROM \"user\" WHERE user_id = {user_id}"),
            format!("DELETE FROM known_user WHERE user_id = {user_id}"),
        ] {
            state.database.execute_unprepared(&statement).await.ok();
        }
    }
    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM authentication_attempt WHERE bucket_key = '{ip_bucket}'"
        ))
        .await
        .ok();
}

#[tokio::test]
async fn production_rpc_serializes_recovery_code_use_across_sessions() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let name = format!("Rpc Boundary Recovery {suffix}");
    let email = format!("rpc-boundary-recovery-{suffix}@example.com");
    let password = "rpc-boundary-recovery-password";
    let ip_address = "203.0.113.29";

    let created = create_user_with_registration_challenge(json!({
        "user_type": "regular",
        "name": name,
        "email": email,
        "locales": ["en"],
        "password": password,
        "ip_address": ip_address,
    }))
    .await;
    let user_id = created["result"]["user_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("user_create should return a user id: {created}"));
    let initial_login = rpc_request(
        "login",
        json!({
            "name_or_email": name,
            "password": password,
            "ip_address": ip_address,
            "user_agent": "rpc-boundary-recovery-setup",
        }),
    )
    .await;
    let session_token = initial_login["result"]["session_token"]
        .as_str()
        .expect("initial login should return a session token")
        .to_owned();
    let setup = rpc_request(
        "mfa_setup",
        json!({
            "user_id": user_id,
            "session_token": session_token,
            "ip_address": ip_address,
        }),
    )
    .await;
    let recovery_code = setup["result"]["recovery_codes"][0]
        .as_str()
        .expect("MFA setup should return a recovery code")
        .to_owned();

    let login_attempt = |label: &'static str| {
        let name = name.clone();
        let password = password.to_owned();
        let ip_address = ip_address.to_owned();
        async move {
            let login = rpc_request(
                "login",
                json!({
                    "name_or_email": name,
                    "password": password,
                    "ip_address": ip_address,
                    "user_agent": format!("rpc-boundary-recovery-{label}"),
                }),
            )
            .await;
            login["result"]["session_token"]
                .as_str()
                .unwrap_or_else(|| {
                    panic!("MFA login should return a restricted session: {login}")
                })
                .to_owned()
        }
    };
    let (first_token, second_token) =
        tokio::join!(login_attempt("first"), login_attempt("second"),);

    let make_attempt = |token: String| {
        let recovery_code = recovery_code.clone();
        let ip_address = ip_address.to_owned();
        async move {
            rpc_request(
                "mfa_verify",
                json!({
                    "session_token": token,
                    "totp_or_code": recovery_code,
                    "ip_address": ip_address,
                    "user_agent": "rpc-boundary-recovery-race",
                }),
            )
            .await
        }
    };
    let (first, second) =
        tokio::join!(make_attempt(first_token), make_attempt(second_token));
    let first_succeeded = first.get("result").and_then(Value::as_str).is_some();
    let second_succeeded = second.get("result").and_then(Value::as_str).is_some();
    assert_ne!(
        first_succeeded, second_succeeded,
        "a recovery code must authenticate exactly one concurrent session: {first}, {second}",
    );

    let login_ip_bucket = AuthenticationAttemptService::login_ip_bucket(ip_address);
    for statement in [
        format!(
            "DELETE FROM authentication_attempt WHERE bucket_key IN ('mfa:user:{user_id}', 'login:user:{user_id}', '{login_ip_bucket}')"
        ),
        format!("DELETE FROM session WHERE user_id = {user_id}"),
        format!("DELETE FROM \"user\" WHERE user_id = {user_id}"),
        format!("DELETE FROM known_user WHERE user_id = {user_id}"),
    ] {
        state.database.execute_unprepared(&statement).await.ok();
    }
}

#[tokio::test]
async fn production_rpc_stack_rejects_nul_in_params() {
    for (method, params) in [
        ("user_get", json!({"user": "x\u{0}y"})),
        ("site_get", json!({"site": "scp-wiki\u{0}"})),
        ("page_get", json!({"site_id": 1, "page": "scp-001\u{0}"})),
        ("session_get", json!(["a\u{0}b"])),
        ("custom_domain_remove", json!(["a\u{0}b.example.com"])),
        (
            "user_create",
            json!({
                "name": "nul\u{0}name",
                "email": "nul@example.com",
                "password": "correct horse battery staple",
                "ip_address": "127.0.0.1",
            }),
        ),
    ] {
        let response = rpc_request(method, params).await;
        assert!(response.get("result").is_none(), "{method}: {response}");
        assert_eq!(
            response["error"]["code"],
            ErrorType::BadRequest.code(),
            "{method}: {response}",
        );
    }
}

#[tokio::test]
async fn audit_surface_methods_are_registered_on_the_production_stack() {
    for method in [
        "audit_log_list",
        "audit_log_get",
        "audit_monitor_create",
        "audit_monitor_list",
        "audit_monitor_update",
        "audit_monitor_delete",
    ] {
        let response = rpc_request(method, json!({})).await;
        assert_ne!(
            response["error"]["code"],
            json!(-32601),
            "{method}: {response}"
        );
    }
}

#[tokio::test]
async fn role_management_methods_are_registered_on_the_production_stack() {
    for method in [
        "list_site_roles",
        "role_create",
        "role_delete",
        "role_update_info",
        "role_update_permissions",
        "get_decorated_role_permissions",
    ] {
        let response = rpc_request(method, json!({})).await;
        assert_ne!(
            response["error"]["code"],
            json!(-32601),
            "{method}: {response}"
        );
    }
}

#[tokio::test]
async fn production_rpc_stack_allows_params_without_nul() {
    let response = rpc_request("echo", json!({"value": "literal \\u0000 text"})).await;
    assert_eq!(response["result"], json!({"value": "literal \\u0000 text"}));

    let response = rpc_request("user_get", json!({"user": "no-such-user-f15"})).await;
    assert_ne!(
        response["error"]["code"],
        ErrorType::BadRequest.code(),
        "{response}",
    );
}

#[tokio::test]
async fn filter_rejection_is_durable_after_rpc_rollback_and_publicly_redacted() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");

    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let regex = format!("blocked[\\-_]rpc[\\-_]{suffix}");
    let description = format!("ADMIN_FILTER_DESCRIPTION_{suffix}");
    let submitted_name = format!("blocked-rpc-{suffix}");

    let filter_id = {
        let txn = state
            .database
            .begin()
            .await
            .expect("Unable to start filter setup transaction");
        let ctx = ServiceContext::new(&state, &txn);
        let filter = FilterService::create(
            &ctx,
            None,
            CreateFilter {
                affects_user: true,
                affects_email: false,
                affects_page: false,
                affects_file: false,
                affects_forum: false,
                affects_message: false,
                match_kind: deepwell::types::FilterMatchKind::Regex,
                severity: deepwell::types::FilterSeverity::Block,
                public_reason: None,
                case_sensitive: true,
                regex: regex.clone(),
                description: description.clone(),
            },
        )
        .await
        .expect("test filter should be created");
        txn.commit()
            .await
            .expect("filter setup transaction should commit");
        filter.filter_id
    };

    let response = create_user_with_registration_challenge(json!({
        "user_type": "regular",
        "name": submitted_name,
        "email": format!("blocked-rpc-{suffix}@example.com"),
        "locales": ["en"],
        "password": "filter-boundary-password",
        "ip_address": "192.0.2.1",
    }))
    .await;
    let serialized = response.to_string();
    assert_eq!(
        response["error"]["code"], 5100,
        "matching user creation should be rejected with the public filter error: {response}",
    );
    assert_eq!(
        response["error"]["message"],
        "The request violates a configured content filter"
    );
    let extra_entries = response["error"]["data"]["extra"]
        .as_array()
        .expect("filter error should carry a per-frame extra array");
    assert!(
        extra_entries
            .iter()
            .any(|entry| entry["failed_count"] == json!(1)
                && entry["field"] == json!("name")),
        "one extra frame should carry the public failed count and field: {response}",
    );
    assert!(serialized.contains("failed_count"));
    assert!(!serialized.contains(&regex));
    assert!(!serialized.contains(&description));
    assert!(!serialized.contains("filter_id"));

    let audit_rows = AuditLog::find()
        .filter(AuditLogColumn::EventType.eq("filter.violation"))
        .order_by_desc(AuditLogColumn::EventId)
        .limit(50)
        .all(&state.database)
        .await
        .expect("filter violation audit query should succeed");
    let audit = audit_rows
        .iter()
        .find(|row| {
            row.extra_string_1.as_deref().is_some_and(|metadata| {
                serde_json::from_str::<Value>(metadata)
                    .map(|metadata| metadata["filter_id"] == json!(filter_id))
                    .unwrap_or(false)
            })
        })
        .unwrap_or_else(|| {
            panic!("durable violation audit for filter {filter_id} should exist")
        });
    let metadata: Value = serde_json::from_str(
        audit
            .extra_string_1
            .as_deref()
            .expect("filter violation audit should include metadata"),
    )
    .expect("filter violation metadata should be JSON");
    assert_eq!(metadata["filter_id"], filter_id);
    assert!(
        matches!(metadata["field"].as_str(), Some("name" | "slug")),
        "user creation filters both the name and its derived slug, either audit field is valid: {metadata}",
    );
    assert_eq!(metadata["regex"], regex);
    assert_eq!(metadata["description"], description);

    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM audit_log WHERE event_id = {}",
            audit.event_id
        ))
        .await
        .ok();
    state
        .database
        .execute_unprepared(&format!("DELETE FROM filter WHERE filter_id = {filter_id}"))
        .await
        .ok();
}

#[tokio::test]
async fn production_rpc_forum_post_source_serializes_and_uses_session_view_permission() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("forum post source RPC state should build");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();

    let (site_id, standalone_post, restricted_post, thread_ids, category_id, group_id) = {
        let txn = state
            .database
            .begin()
            .await
            .expect("forum post source fixture transaction should start");
        let ctx = ServiceContext::new(&state, &txn);
        let site_row = state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                state.database.get_database_backend(),
                "SELECT site_id FROM site WHERE slug = 'test' AND deleted_at IS NULL",
                [],
            ))
            .await
            .expect("test site lookup should succeed")
            .expect("seeded test site should exist");
        let site_id: i64 = site_row
            .try_get("", "site_id")
            .expect("test site id should be an integer");
        let admin_page_row = state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                state.database.get_database_backend(),
                "SELECT page_id FROM page WHERE site_id = $1 AND slug = '_admin' AND deleted_at IS NULL",
                [SqlValue::from(site_id)],
            ))
            .await
            .expect("admin page lookup should succeed")
            .expect("seeded admin page should exist");
        let admin_page_id: i64 = admin_page_row
            .try_get("", "page_id")
            .expect("admin page id should be an integer");

        let group = ForumService::create_group(
            &ctx,
            CreateForumGroup {
                site_id,
                user_id: ADMIN_USER_ID,
                name: format!("RPC forum source group {suffix}"),
                description: String::new(),
                visible: true,
                sort_index: None,
                from_wikidot: false,
            },
        )
        .await
        .expect("RPC forum source group should be created");
        let category = ForumService::create_category(
            &ctx,
            CreateForumCategory {
                forum_group_id: group.forum_group_id,
                user_id: ADMIN_USER_ID,
                name: format!("RPC forum source category {suffix}"),
                description: String::new(),
                sort_index: None,
                max_nest_level: Some(3),
                per_page_discussion: Some(false),
                layout: None,
                from_wikidot: false,
            },
        )
        .await
        .expect("RPC forum source category should be created");
        let make_post = async |page_id, title: String, wikitext: String| {
            let thread = ForumThreadService::create(
                &ctx,
                CreateForumThread {
                    forum_category_id: category.forum_category_id,
                    user_id: ADMIN_USER_ID,
                    associated_page_id: page_id,
                    title: format!("{title} thread"),
                    description: String::new(),
                    sticky: false,
                    from_wikidot: false,
                },
            )
            .await
            .expect("RPC forum source thread should be created");
            let post = ForumPostService::create(
                &ctx,
                CreateForumPost {
                    forum_thread_id: thread.forum_thread_id,
                    parent_post_id: None,
                    user_id: ADMIN_USER_ID,
                    title,
                    wikitext,
                    comments: "create RPC forum source fixture".to_owned(),
                    from_wikidot: false,
                },
            )
            .await
            .expect("RPC forum source post should be created");
            (thread.forum_thread_id, post)
        };
        let (standalone_thread_id, standalone_post) = make_post(
            None,
            format!("RPC standalone source {suffix}"),
            format!("rpc **standalone** source {suffix}"),
        )
        .await;
        let (restricted_thread_id, restricted_post) = make_post(
            Some(admin_page_id),
            format!("RPC restricted source {suffix}"),
            format!("rpc restricted source {suffix}"),
        )
        .await;
        let output = (
            site_id,
            standalone_post,
            restricted_post,
            [standalone_thread_id, restricted_thread_id],
            category.forum_category_id,
            group.forum_group_id,
        );
        txn.commit()
            .await
            .expect("forum post source fixture transaction should commit");
        output
    };

    let session_token = {
        let txn = state
            .database
            .begin()
            .await
            .expect("forum post source session transaction should start");
        let ctx = ServiceContext::new(&state, &txn);
        let token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: ADMIN_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "rpc-forum-post-source-probe".to_owned(),
                restricted: false,
            },
        )
        .await
        .expect("admin session should be created");
        txn.commit()
            .await
            .expect("forum post source session transaction should commit");
        token
    };

    let public_response = rpc_request(
        "forum_post_source_get",
        json!({"site_id": site_id, "forum_post_id": standalone_post.forum_post_id}),
    )
    .await;
    assert_eq!(
        public_response["result"],
        json!({
            "forum_post_id": standalone_post.forum_post_id,
            "revision_id": standalone_post.forum_post_revision_id,
            "title": format!("RPC standalone source {suffix}"),
            "content": format!("rpc **standalone** source {suffix}"),
        }),
        "anonymous reading of a public standalone thread must serialize the stable source identity: {public_response}",
    );

    let restricted_params =
        json!({"site_id": site_id, "forum_post_id": restricted_post.forum_post_id});
    let anonymous_restricted =
        rpc_request("forum_post_source_get", restricted_params.clone()).await;
    assert_eq!(
        anonymous_restricted["result"],
        Value::Null,
        "anonymous users must not read a post behind the reserved admin page: {anonymous_restricted}",
    );
    let admin_restricted = rpc_request_with_session(
        &session_token,
        "forum_post_source_get",
        restricted_params,
    )
    .await;
    assert_eq!(
        admin_restricted["result"],
        json!({
            "forum_post_id": restricted_post.forum_post_id,
            "revision_id": restricted_post.forum_post_revision_id,
            "title": format!("RPC restricted source {suffix}"),
            "content": format!("rpc restricted source {suffix}"),
        }),
        "the real session path must admit a user who can view the thread: {admin_restricted}",
    );

    let post_ids = format!(
        "{}, {}",
        standalone_post.forum_post_id, restricted_post.forum_post_id
    );
    for statement in [
        format!(
            "UPDATE forum_post SET latest_revision_id = NULL WHERE forum_post_id IN ({post_ids})"
        ),
        format!("DELETE FROM forum_post_revision WHERE forum_post_id IN ({post_ids})"),
        format!("DELETE FROM forum_post WHERE forum_post_id IN ({post_ids})"),
        format!(
            "DELETE FROM forum_thread WHERE forum_thread_id IN ({}, {})",
            thread_ids[0], thread_ids[1]
        ),
        format!("DELETE FROM forum_category WHERE forum_category_id = {category_id}"),
        format!("DELETE FROM forum_group WHERE forum_group_id = {group_id}"),
        format!(
            "DELETE FROM session WHERE session_token = '{}'",
            session_token.replace('\'', "''")
        ),
    ] {
        state.database.execute_unprepared(&statement).await.ok();
    }
}

#[tokio::test]
async fn production_rpc_rejects_reserved_role_names() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("Unable to set up server state");

    let session_token = {
        let txn = state
            .database
            .begin()
            .await
            .expect("Unable to start role session transaction");
        let ctx = ServiceContext::new(&state, &txn);
        let token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: ADMIN_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "rpc-boundary-reserved-role-name".to_owned(),
                restricted: false,
            },
        )
        .await
        .expect("admin session should be created");
        txn.commit()
            .await
            .expect("role session transaction should commit");
        token
    };

    let site = rpc_request("site_get", json!({"site": "scpaiueouiuiuiui"})).await;
    let site_id = site["result"]["site_id"]
        .as_i64()
        .unwrap_or_else(|| panic!("seeded editable site should exist: {site}"));
    let roles = rpc_request("list_site_roles", json!({"site_id": site_id})).await;
    let parent_role_id = roles["result"]
        .as_array()
        .and_then(|roles| roles.iter().find(|role| role["name"] == json!("member")))
        .and_then(|role| role["role_id"].as_i64())
        .unwrap_or_else(|| panic!("seeded member role should exist: {roles}"));

    for reserved_name in ["ＡＤＭＩＮ", " page\tauthor "] {
        let rejected = rpc_request_with_session(
            &session_token,
            "role_create",
            json!({
                "site_id": site_id,
                "name": reserved_name,
                "description": "Reserved role-name RPC probe",
                "parent_role_id": parent_role_id,
                "creating_user_id": ADMIN_USER_ID,
                "ip_address": "192.0.2.10",
            }),
        )
        .await;
        assert_eq!(
            rejected["error"]["code"],
            ErrorType::RoleNameReserved.code(),
            "reserved role name {reserved_name:?} must be rejected across the RPC boundary: {rejected}",
        );
        assert!(
            rejected["error"]["message"]
                .as_str()
                .is_some_and(|message| message.to_lowercase().contains("reserved")),
            "the RPC error must identify the reserved namespace: {rejected}",
        );
    }

    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the UNIX epoch")
        .as_nanos();
    let created = rpc_request_with_session(
        &session_token,
        "role_create",
        json!({
            "site_id": site_id,
            "name": format!("RPC Boundary Role {suffix}"),
            "description": "Non-reserved role created across the RPC boundary",
            "parent_role_id": parent_role_id,
            "creating_user_id": ADMIN_USER_ID,
            "ip_address": "192.0.2.10",
        }),
    )
    .await;
    let role_id = created["result"]["role_id"].as_i64().unwrap_or_else(|| {
        panic!("non-reserved role creation should succeed: {created}")
    });
    let revision = created["result"]["revision"]
        .as_i64()
        .unwrap_or_else(|| panic!("created role should carry a revision: {created}"));

    let rejected_rename = rpc_request_with_session(
        &session_token,
        "role_update_info",
        json!({
            "site_id": site_id,
            "role_id": role_id,
            "expected_role_revision": revision,
            "name": "\tStaff ",
            "description": "Non-reserved role created across the RPC boundary",
            "updating_user_id": ADMIN_USER_ID,
            "ip_address": "192.0.2.10",
        }),
    )
    .await;
    assert_eq!(
        rejected_rename["error"]["code"],
        ErrorType::RoleNameReserved.code(),
        "renaming into the reserved namespace must be rejected across the RPC boundary: {rejected_rename}",
    );

    let renamed = rpc_request_with_session(
        &session_token,
        "role_update_info",
        json!({
            "site_id": site_id,
            "role_id": role_id,
            "expected_role_revision": revision,
            "name": format!("RPC Boundary Renamed {suffix}"),
            "description": "Renamed role kept outside the reserved namespace",
            "updating_user_id": ADMIN_USER_ID,
            "ip_address": "192.0.2.10",
        }),
    )
    .await;
    assert_eq!(
        renamed["result"]["name"],
        json!(format!("RPC Boundary Renamed {suffix}")),
        "a non-reserved rename must still succeed after the rejection: {renamed}",
    );

    let deleted = rpc_request_with_session(
        &session_token,
        "role_delete",
        json!({
            "site_id": site_id,
            "role_id": role_id,
            "reparent_children": false,
            "deleting_user_id": ADMIN_USER_ID,
            "ip_address": "192.0.2.10",
        }),
    )
    .await;
    assert!(
        deleted["result"]["deleted_at"].is_string(),
        "the probe role should be deleted after the test: {deleted}",
    );

    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM session WHERE session_token = '{}'",
            session_token.replace('\'', "''"),
        ))
        .await
        .ok();
}

async fn cleanup_committed_page_milestone_fixture(state: &ServerState, page_ids: &[i64]) {
    let transaction = state
        .database
        .begin()
        .await
        .expect("page milestone fixture cleanup transaction should start");

    let revisions = PageRevisionTable::find()
        .filter(PageRevisionColumn::PageId.is_in(page_ids.iter().copied()))
        .all(&transaction)
        .await
        .expect("page milestone fixture revisions should load");

    let mut text_hashes = BTreeSet::new();
    for revision in revisions {
        text_hashes.insert(revision.wikitext_hash);
        text_hashes.insert(revision.compiled_body_html_hash);
        text_hashes.extend(revision.compiled_body_styles_hash);
        text_hashes.extend(revision.compiled_top_bar_html_hash);
        text_hashes.extend(revision.compiled_side_bar_html_hash);
    }

    PageTable::update_many()
        .col_expr(
            PageColumn::LatestRevisionId,
            sea_orm::sea_query::Expr::value(None::<i64>),
        )
        .filter(PageColumn::PageId.is_in(page_ids.iter().copied()))
        .exec(&transaction)
        .await
        .expect("page milestone fixture pages should detach revisions");

    for &page_id in page_ids {
        for sql in [
            "DELETE FROM moderation_review_item WHERE vandalism_score_id IN (SELECT score_id FROM vandalism_score WHERE page_id = $1)",
            "DELETE FROM vandalism_score WHERE page_id = $1",
            "DELETE FROM page_parent WHERE parent_page_id = $1 OR child_page_id = $1",
            "DELETE FROM page_connection WHERE from_page_id = $1 OR to_page_id = $1",
            "DELETE FROM page_connection_missing WHERE from_page_id = $1",
            "DELETE FROM page_link WHERE page_id = $1",
            "DELETE FROM page_lock WHERE page_id = $1",
            "DELETE FROM page_vote WHERE page_id = $1",
            "DELETE FROM text_block WHERE page_id = $1",
            "DELETE FROM audit_log WHERE page_id = $1",
        ] {
            transaction
                .execute_raw(Statement::from_sql_and_values(
                    state.database.get_database_backend(),
                    sql,
                    [SqlValue::from(page_id)],
                ))
                .await
                .expect("page milestone fixture page references should clear");
        }
    }

    PageRevisionTable::delete_many()
        .filter(PageRevisionColumn::PageId.is_in(page_ids.iter().copied()))
        .exec(&transaction)
        .await
        .expect("page milestone fixture revisions should delete");

    PageTable::delete_many()
        .filter(PageColumn::PageId.is_in(page_ids.iter().copied()))
        .exec(&transaction)
        .await
        .expect("page milestone fixture pages should delete");

    for hash in text_hashes {
        transaction
            .execute_raw(Statement::from_sql_and_values(
                state.database.get_database_backend(),
                "DELETE FROM text WHERE hash = $1 AND NOT EXISTS (SELECT 1 FROM page_revision WHERE wikitext_hash = text.hash OR compiled_body_html_hash = text.hash OR compiled_body_styles_hash = text.hash OR compiled_top_bar_html_hash = text.hash OR compiled_side_bar_html_hash = text.hash) AND NOT EXISTS (SELECT 1 FROM message_record WHERE wikitext_hash = text.hash OR compiled_hash = text.hash) AND NOT EXISTS (SELECT 1 FROM message_draft WHERE wikitext_hash = text.hash OR compiled_hash = text.hash) AND NOT EXISTS (SELECT 1 FROM forum_post_revision WHERE wikitext_hash = text.hash OR compiled_html_hash = text.hash)",
                [SqlValue::from(hash)],
            ))
            .await
            .expect("page milestone fixture text should prune");
    }

    transaction
        .commit()
        .await
        .expect("page milestone fixture cleanup should commit");
}

#[tokio::test]
async fn production_rpc_page_milestones_serialize_across_incarnations() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("page milestone RPC state should build");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after the Unix epoch")
        .as_nanos();
    let slug = format!("rpc-page-milestones-{suffix}");

    let (site_id, first_page_id, second_page_id) = {
        let site_row = state
            .database
            .query_one_raw(Statement::from_sql_and_values(
                state.database.get_database_backend(),
                "SELECT site_id FROM site WHERE slug = 'test' AND deleted_at IS NULL",
                [],
            ))
            .await
            .expect("test site lookup should succeed")
            .expect("seeded test site should exist");
        let site_id: i64 = site_row
            .try_get("", "site_id")
            .expect("test site id should be an integer");

        let create = async |title: &str| {
            let txn = state
                .database
                .begin()
                .await
                .expect("page milestone create transaction should start");
            let ctx = ServiceContext::new(&state, &txn);
            let page = PageService::create(
                &ctx,
                CreatePage {
                    site_id,
                    wikitext: format!("RPC page milestone fixture for {title}."),
                    title: title.to_owned(),
                    alt_title: None,
                    secondary_title: None,
                    tags: Vec::new(),
                    slug: slug.clone(),
                    layout: None,
                    revision_comments: "create RPC page milestone fixture".to_owned(),
                    user_id: ADMIN_USER_ID,
                    bypass_filter: true,
                    confirm_redirect: false,
                    ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                },
            )
            .await
            .expect("RPC page milestone fixture page should be created");
            txn.commit()
                .await
                .expect("page milestone create transaction should commit");
            page
        };
        let delete = async |page_id: i64, last_revision_id: i64| {
            let txn = state
                .database
                .begin()
                .await
                .expect("page milestone delete transaction should start");
            let ctx = ServiceContext::new(&state, &txn);
            PageService::delete(
                &ctx,
                DeletePage {
                    site_id,
                    page: Reference::Id(page_id),
                    last_revision_id,
                    revision_comments: "delete RPC page milestone fixture".to_owned(),
                    user_id: ADMIN_USER_ID,
                    ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                    deletion_message: None,
                },
            )
            .await
            .expect("RPC page milestone fixture page should be deleted");
            txn.commit()
                .await
                .expect("page milestone delete transaction should commit");
        };

        let first = create("RPC Milestone First").await;
        delete(first.page_id, first.revision_id).await;
        let second = create("RPC Milestone Second").await;
        delete(second.page_id, second.revision_id).await;
        let txn = state
            .database
            .begin()
            .await
            .expect("page milestone restore transaction should start");
        let ctx = ServiceContext::new(&state, &txn);
        PageService::restore(
            &ctx,
            RestorePage {
                site_id,
                page_id: first.page_id,
                slug: None,
                revision_comments: "restore RPC page milestone fixture".to_owned(),
                user_id: ADMIN_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .expect("RPC page milestone fixture page should be restored");
        txn.commit()
            .await
            .expect("page milestone restore transaction should commit");

        (site_id, first.page_id, second.page_id)
    };

    let session_token = {
        let txn = state
            .database
            .begin()
            .await
            .expect("page milestone session transaction should start");
        let ctx = ServiceContext::new(&state, &txn);
        let token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: ADMIN_USER_ID,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "rpc-page-milestone-probe".to_owned(),
                restricted: false,
            },
        )
        .await
        .expect("admin session should be created");
        txn.commit()
            .await
            .expect("page milestone session transaction should commit");
        token
    };

    let by_creation = rpc_request_with_session(
        &session_token,
        "page_milestones",
        json!({"site_id": site_id, "slug": slug}),
    )
    .await;
    let by_creation_entries = by_creation["result"].as_array().unwrap_or_else(|| {
        panic!("page_milestones should return an array: {by_creation}")
    });
    assert_eq!(by_creation_entries.len(), 2, "{by_creation}");
    assert_eq!(by_creation_entries[0]["page_id"], json!(first_page_id));
    assert_eq!(by_creation_entries[1]["page_id"], json!(second_page_id));
    assert_eq!(by_creation_entries[0]["site_id"], json!(site_id));
    assert_eq!(
        by_creation_entries[0]["title"],
        json!("RPC Milestone First")
    );
    assert_eq!(
        by_creation_entries[1]["title"],
        json!("RPC Milestone Second")
    );
    assert_eq!(
        by_creation_entries[0]["page_deleted_at"],
        Value::Null,
        "the restored incarnation is live: {by_creation}",
    );
    assert!(
        by_creation_entries[1]["page_deleted_at"].is_string(),
        "the deleted incarnation serializes its deletion timestamp: {by_creation}",
    );
    assert!(
        by_creation_entries[0]["latest_revision_id"].is_number(),
        "each milestone serializes its latest revision id: {by_creation}",
    );
    let first_created_at = by_creation_entries[0]["page_created_at"]
        .as_str()
        .expect("page_created_at should serialize as a string");
    let second_created_at = by_creation_entries[1]["page_created_at"]
        .as_str()
        .expect("page_created_at should serialize as a string");
    let first_created_at = time::OffsetDateTime::parse(first_created_at, &Rfc3339)
        .expect("page_created_at should be RFC 3339");
    let second_created_at = time::OffsetDateTime::parse(second_created_at, &Rfc3339)
        .expect("page_created_at should be RFC 3339");
    assert!(
        first_created_at < second_created_at,
        "creation order must be ascending: {by_creation}",
    );

    let by_deletion = rpc_request_with_session(
        &session_token,
        "page_milestones",
        json!({"site_id": site_id, "slug": slug, "sort": "deletion"}),
    )
    .await;
    let by_deletion_entries = by_deletion["result"].as_array().unwrap_or_else(|| {
        panic!("page_milestones should return an array: {by_deletion}")
    });
    assert_eq!(
        by_deletion_entries
            .iter()
            .map(|entry| entry["page_id"].as_i64())
            .collect::<Vec<_>>(),
        vec![Some(second_page_id), Some(first_page_id)],
        "deletion order lists the deleted incarnation first and the live one last: {by_deletion}",
    );

    let anonymous =
        rpc_request("page_milestones", json!({"site_id": site_id, "slug": slug})).await;
    let anonymous_entries = anonymous["result"]
        .as_array()
        .unwrap_or_else(|| panic!("page_milestones should return an array: {anonymous}"));
    assert_eq!(
        anonymous_entries.len(),
        1,
        "anonymous callers must not see the deleted incarnation: {anonymous}",
    );
    assert_eq!(anonymous_entries[0]["page_id"], json!(first_page_id));
    assert_eq!(anonymous_entries[0]["page_deleted_at"], Value::Null);

    let unsupported_sort = rpc_request_with_session(
        &session_token,
        "page_milestones",
        json!({"site_id": site_id, "slug": slug, "sort": "update"}),
    )
    .await;
    assert!(
        unsupported_sort.get("result").is_none(),
        "unsupported sort values must fail the DTO: {unsupported_sort}",
    );

    cleanup_committed_page_milestone_fixture(&state, &[first_page_id, second_page_id])
        .await;

    state
        .database
        .execute_unprepared(&format!(
            "DELETE FROM session WHERE session_token = '{}'",
            session_token.replace('\'', "''"),
        ))
        .await
        .ok();
}
