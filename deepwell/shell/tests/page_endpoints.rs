/*
 * tests/page_endpoints.rs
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

//! Mock-database tests for the page endpoints. These live in the shell
//! integration-test tree because they drive the public endpoint surface;
//! the deepwell-shell-unit coverage lane runs this test target together
//! with the shell library and binary unit tests, so the endpoint lines
//! these cover are measured on pull requests.

use deepwell::endpoints::all as page;
use deepwell_core::error::ErrorType;

use deepwell_core::config::Config;
use deepwell_core::locales::Localizations;
use deepwell_core::middleware::RpcTokenDigest;
use deepwell_core::runtime::{ServerState, ServerStateInner, ServerStateParts};
use deepwell_core::services::blob::MimeAnalyzer;
use deepwell_core::services::email::EmailMailer;
use deepwell_core::services::{RequestContext, ServiceContext};
use jsonrpsee::types::Params;
use redis::aio::MultiplexedConnection;
use redis::{AsyncConnectionConfig, RedisConnectionInfo};
use rsmq_async::Rsmq;
use s3::bucket::Bucket;
use s3::creds::Credentials;
use s3::region::Region;
use sea_orm::{
    DatabaseConnection, DatabaseTransaction, DbBackend, MockDatabase, TransactionTrait,
};
use std::net::Ipv4Addr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

#[path = "page_endpoints/rate_authorization.rs"]
mod rate_authorization;
#[path = "page_endpoints/role_administration.rs"]
mod role_administration;
#[path = "page_endpoints/roles.rs"]
mod roles;
#[path = "page_endpoints/rpc.rs"]
mod rpc;
#[path = "page_endpoints/site_administration.rs"]
mod site_administration;

const STORED_OBJECT: &str = "stored object";

const RPC_TOKEN: &str =
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn make_params(value: serde_json::Value) -> Params<'static> {
    let raw = serde_json::value::to_raw_value(&value).expect("emit JSON");
    Params::new(Some(raw.get())).into_owned()
}

async fn answer_redis_commands(mut stream: DuplexStream) {
    let mut decoder = Default::default();
    while let Ok(command) =
        redis::parse_redis_value_async(&mut decoder, &mut stream).await
    {
        let reply: &[u8] = match command_name(&command).as_str() {
            "GET" | "HGET" => b"$-1\r\n",
            "DEL" | "EVAL" | "EVALSHA" | "EXPIRE" | "INCR" | "PUBLISH" => b":1\r\n",
            "SCAN" => b"*2\r\n$1\r\n0\r\n*0\r\n",
            _ => b"+OK\r\n",
        };
        stream.write_all(reply).await.unwrap();
    }
}

fn command_name(command: &redis::Value) -> String {
    let redis::Value::Array(words) = command else {
        return String::new();
    };
    words
        .first()
        .and_then(|word| redis::from_redis_value_ref::<String>(word).ok())
        .unwrap_or_default()
}

/// An object store that has every object, always with the same content.
async fn serve_objects(listener: TcpListener) {
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        tokio::spawn(async move {
            let mut received = Vec::new();
            let mut chunk = [0; 4096];
            loop {
                let request = String::from_utf8_lossy(&received).to_lowercase();
                if let Some((head, _)) = request.split_once("\r\n\r\n") {
                    let length = head
                        .split_once("content-length: ")
                        .and_then(|(_, rest)| rest.lines().next()?.parse().ok())
                        .unwrap_or(0);
                    if received.len() >= head.len() + 4 + length {
                        let body = match head.split(' ').next() {
                            Some("get") => STORED_OBJECT,
                            _ => "",
                        };
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: text/plain\r\nLast-Modified: Thu, 01 Jan 2026 00:00:00 GMT\r\nConnection: close\r\n\r\n{body}",
                            STORED_OBJECT.len(),
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                        return;
                    }
                }
                match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(count) => received.extend_from_slice(&chunk[..count]),
                }
            }
        });
    }
}

/// Formats every log line, as a server that logs everything does.
struct LogEverything;

impl log::Log for LogEverything {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        std::hint::black_box(record.args().to_string());
    }

    fn flush(&self) {}
}

async fn server_state(database: DatabaseConnection, config: Config) -> ServerState {
    let _ = log::set_logger(&LogEverything);
    log::set_max_level(log::LevelFilter::Trace);
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (client, server) = tokio::io::duplex(1024);
    tokio::spawn(answer_redis_commands(server));
    let (redis, driver) = MultiplexedConnection::new_with_config(
        &RedisConnectionInfo::default(),
        client,
        AsyncConnectionConfig::default(),
    )
    .await
    .unwrap();
    tokio::spawn(driver);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(serve_objects(listener));
    let region = Region::Custom {
        region: "test".to_owned(),
        endpoint,
    };
    let credentials =
        Credentials::new(Some("key"), Some("secret"), None, None, None).unwrap();
    let bucket = Bucket::new("unit-test", region, credentials)
        .unwrap()
        .with_path_style();
    Arc::new(ServerStateInner::new(ServerStateParts {
        rpc_token_digest: RpcTokenDigest::parse(RPC_TOKEN).unwrap(),
        database,
        rsmq: Rsmq::new_with_connection(redis.clone(), false, None)
            .await
            .unwrap(),
        redis,
        localizations: Localizations::open(&config.localization_path)
            .await
            .unwrap(),
        mime_analyzer: MimeAnalyzer::spawn(),
        s3_files_bucket: bucket.clone(),
        s3_tblocks_bucket: bucket,
        mailcheck_api_client: reqwest::Client::new(),
        email_mailer: EmailMailer::local(),
        render_permits: Arc::new(Semaphore::new(1)),
        config,
    }))
}

async fn harness(db: MockDatabase, config: Config) -> (ServerState, DatabaseTransaction) {
    let db = db
        .append_query_results(
            (0..64).map(|_| Vec::<deepwell_core::models::page::Model>::new()),
        )
        .append_exec_results((0..64).map(|_| sea_orm::MockExecResult {
            last_insert_id: 0,
            rows_affected: 0,
        }));
    let database = db.into_connection();
    let state = server_state(database.clone(), config).await;
    let transaction = database.begin().await.unwrap();
    (state, transaction)
}

async fn empty_harness() -> (ServerState, DatabaseTransaction) {
    harness(
        MockDatabase::new(DbBackend::Postgres),
        Config::integration_testing(),
    )
    .await
}

fn request(user_id: Option<i64>, site_id: Option<i64>) -> RequestContext {
    RequestContext {
        session: None,
        user_id,
        site_id,
        page_reference: None,
    }
}

fn site_model() -> deepwell_core::models::site::Model {
    deepwell_core::models::site::Model {
        site_id: 1,
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        from_wikidot: false,
        access_policy: deepwell_core::types::AccessPolicy::Open,
        slug: "test-site".to_owned(),
        name: "Test Site".to_owned(),
        tagline: String::new(),
        description: String::new(),
        locale: "en".to_owned(),
        default_page: "start".to_owned(),
        top_bar_page: "nav:top".to_owned(),
        side_bar_page: "nav:side".to_owned(),
        preferred_domain: None,
        layout: None,
        license: deepwell_core::types::License::CcBySa40,
        forum_max_nest_level: 3,
        favicon_source: None,
        ios_icon_source: None,
        windows_tile_source: None,
        settings_revision: 1,
        welcome_page: "system:welcome".to_owned(),
        google_analytics_enabled: false,
        google_analytics_profile: None,
        show_top_toolbar: true,
        show_bottom_toolbar: true,
        promote_on_other_sites: false,
        membership_by_application: false,
        membership_by_password: false,
        ban_search_enabled: false,
        forum_enabled: true,
        mailto_enabled: false,
        forum_signatures_enabled: false,
        forum_allow_self_delete: false,
        forum_necropost_threshold_days: None,
        forum_necropost_block: false,
        forum_collapsible_word_limit: None,
        block_cross_site_includes: false,
        enable_legacy_includes: true,
        allow_ad_hoc_tags: true,
        enable_section_editing: true,
        enable_append_editing: false,
        enable_data_forms: true,
        page_tags_help_copy: None,
        initial_score: 0,
        require_deletion_message: false,
        restrict_new_category_creation: false,
        exclude_deleted_user_votes: false,
        exclude_banned_user_votes: false,
        exclude_departed_user_votes: false,
        nice_score_easter_egg: false,
        custom_js_enabled: false,
        custom_js: None,
        delete_fragments_with_parent: false,
        hide_individual_votes: false,
        karma_enabled: false,
        max_image_file_size_bytes: None,
        max_image_width: None,
        max_image_height: None,
        forum_summary_wrap_length: None,
        forum_post_wrap_length: None,
        hide_score_before_vote: false,
        self_vote_blocked_values: Vec::new(),
        editor_layout: None,
        deny_empty_pages: false,
        drafts_enabled: true,
        draft_expiry_days: None,
        draft_require_discard_confirm: false,
        membership_password_hash: None,
        membership_application_passcode: None,
        membership_application_decline_message: None,
        membership_minimum_age: None,
        membership_application_cooldown_days: None,
        membership_application_instructions: None,
        membership_required_read_page: None,
        master_admin_user_id: Some(1),
        educational: false,
        educational_organization: None,
        educational_purpose: None,
        watchers_imported_at: None,
    }
}

fn assert_error_code<T: std::fmt::Debug>(
    result: deepwell_core::error::Result<T>,
    expected: ErrorType,
) {
    let error = result.unwrap_err();
    assert_eq!(
        deepwell_core::error::exn_error_to_rpc_error(error).code(),
        expected.code(),
    );
}

fn page_model(site_id: i64, deleted: bool) -> deepwell_core::models::page::Model {
    deepwell_core::models::page::Model {
        page_id: 10,
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: deleted.then_some(time::OffsetDateTime::UNIX_EPOCH),
        from_wikidot: false,
        site_id,
        latest_revision_id: Some(20),
        page_category_id: 5,
        slug: "sample".to_owned(),
        discussion_thread_id: None,
        layout: None,
        theme_kind: "inherit".to_owned(),
        theme_builtin_id: None,
        theme_external_url: None,
        theme_custom_css: None,
        rating_disabled: false,
        source_restricted: false,
        history_restricted: false,
        visibility_policy: deepwell_core::types::PageVisibilityPolicy::Default,
        license: None,
        license_other: None,
        bot_access: None,
        base_theme_page_id: None,
        source_revision_count: None,
        history_import_mode: "none".to_owned(),
        watchers_imported_at: None,
        max_source_length_override: None,
    }
}

#[tokio::test]
async fn page_endpoint_site_mismatch_guards_reject_foreign_site() {
    let (state, transaction) = empty_harness().await;
    let ctx =
        ServiceContext::new(&state, &transaction).with_request(request(None, Some(2)));

    assert_error_code(
        page::wikidot_categories_page_list_module(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "category_id": 5})),
        )
        .await,
        ErrorType::PermissionDenied,
    );
    assert_error_code(
        page::wikidot_site_changes_module(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": null, "page": "1",
                "perpage": "20", "category_id": null, "options": "{}",
            })),
        )
        .await,
        ErrorType::PermissionDenied,
    );
    assert_error_code(
        page::wikidot_forum_module(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "module_name": "ForumRecentPostsModule",
                "parameters": {},
            })),
        )
        .await,
        ErrorType::PermissionDenied,
    );
    assert_error_code(
        page::wikidot_forum_feed(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "kind": "threads"})),
        )
        .await,
        ErrorType::PermissionDenied,
    );
    assert_error_code(
        page::wikidot_site_changes_feed(
            &ctx,
            make_params(serde_json::json!({"site_id": 1})),
        )
        .await,
        ErrorType::PermissionDenied,
    );
    assert_error_code(
        page::wikidot_sitemap(&ctx, make_params(serde_json::json!({"site_id": 1}))).await,
        ErrorType::PermissionDenied,
    );
    assert_error_code(
        page::wikidot_members_list_module(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "parameters": {}})),
        )
        .await,
        ErrorType::PermissionDenied,
    );
}

#[tokio::test]
async fn page_endpoint_site_changes_validation_returns_not_ok() {
    let (state, transaction) = empty_harness().await;
    let ctx = ServiceContext::new(&state, &transaction);
    let cases = [
        // Non-positive page number.
        serde_json::json!({
            "site_id": 1, "page_id": null, "page": "0",
            "perpage": "20", "category_id": null, "options": "{}",
        }),
        // Only one of page_id/category_id present.
        serde_json::json!({
            "site_id": 1, "page_id": "10", "page": "1",
            "perpage": "20", "category_id": null, "options": "{}",
        }),
        // Malformed perpage that is not a bounded word scalar.
        serde_json::json!({
            "site_id": 1, "page_id": null, "page": "1",
            "perpage": "20x", "category_id": null, "options": "{}",
        }),
        // Unsupported filter options.
        serde_json::json!({
            "site_id": 1, "page_id": null, "page": "1",
            "perpage": "20", "category_id": null, "options": "bogus",
        }),
        // Browser shape with a non-positive host page id.
        serde_json::json!({
            "site_id": 1, "page_id": "0", "page": "1",
            "perpage": "20", "category_id": "", "options": "{}",
        }),
        // Browser shape with an unobserved perpage value.
        serde_json::json!({
            "site_id": 1, "page_id": "10", "page": "1",
            "perpage": "3", "category_id": "", "options": "{}",
        }),
        // Browser shape with a malformed category id.
        serde_json::json!({
            "site_id": 1, "page_id": "10", "page": "1",
            "perpage": "20", "category_id": "x", "options": "{}",
        }),
        // Browser shape with unsupported filter options.
        serde_json::json!({
            "site_id": 1, "page_id": "10", "page": "1",
            "perpage": "20", "category_id": "5", "options": "bogus",
        }),
        // Browser shape whose host page does not exist.
        serde_json::json!({
            "site_id": 1, "page_id": "10", "page": "1",
            "perpage": "20", "category_id": "", "options": "{}",
        }),
    ];
    for input in cases {
        let response = page::wikidot_site_changes_module(&ctx, make_params(input))
            .await
            .unwrap();
        assert_eq!(response.status, "not_ok");
        assert!(response.body.is_empty());
    }

    let word_perpage = page::wikidot_site_changes_module(
        &ctx,
        make_params(serde_json::json!({
            "site_id": 1, "page_id": null, "page": "1",
            "perpage": "abc-def", "category_id": null, "options": "{}",
        })),
    )
    .await
    .unwrap();
    assert_eq!(word_perpage.status, "ok");
    assert_eq!(
        word_perpage.body,
        "\tSorry, no revisions matching your criteria.",
    );
}

#[tokio::test]
async fn page_endpoint_missing_page_reads_are_empty_or_denied() {
    let (state, transaction) = empty_harness().await;
    let ctx = ServiceContext::new(&state, &transaction);

    assert!(
        page::page_get(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page": "missing"})),
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(
        !page::page_view_permission(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page": 10})),
        )
        .await
        .unwrap()
    );
    assert!(
        page::page_get(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page": "missing", "session_token": "",
            })),
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(
        page::page_get(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page": "_admin",
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_lifecycle_identity(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page": 10})),
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(
        page::page_get_direct(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(
        page::page_milestones(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "slug": "missing"})),
        )
        .await
        .unwrap()
        .is_empty()
    );
    assert_error_code(
        page::page_get_deleted(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "slug": "missing"})),
        )
        .await,
        ErrorType::PermissionDenied,
    );
    assert!(
        page::page_watchers(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_watchers_roster(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_who_rated(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_get_score(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page": 10})),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_get_files(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "deleted": null,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_get_license(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_get_bot_access(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_get_length_extension(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .is_err()
    );

    let authed = ServiceContext::new(&state, &transaction)
        .with_request(request(Some(42), Some(1)));
    assert!(
        page::page_get_deleted(
            &authed,
            make_params(serde_json::json!({"site_id": 1, "slug": "missing"})),
        )
        .await
        .unwrap()
        .is_empty()
    );
}

#[tokio::test]
async fn page_endpoint_direct_gate_hides_foreign_and_guards_deleted() {
    let db = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[page_model(2, false)]]);
    let (state, transaction) = harness(db, Config::integration_testing()).await;
    let ctx = ServiceContext::new(&state, &transaction);
    assert!(
        page::page_get_direct(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .unwrap()
        .is_none()
    );

    let db = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[page_model(1, true)]]);
    let (state, transaction) = harness(db, Config::integration_testing()).await;
    let ctx = ServiceContext::new(&state, &transaction);
    assert_error_code(
        page::page_get_direct(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "allow_deleted": true,
            })),
        )
        .await,
        ErrorType::PermissionDenied,
    );
}

#[tokio::test]
async fn page_endpoint_draft_delegation_handles_missing_draft() {
    let (state, transaction) = empty_harness().await;
    let ctx = ServiceContext::new(&state, &transaction)
        .with_request(request(Some(42), Some(1)));
    let identity = serde_json::json!({
        "site_id": 1, "user_id": 42, "page_id": null, "slug": "draft-page",
    });

    assert!(
        page::page_draft_get(&ctx, make_params(identity.clone()))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        !page::page_draft_exists(&ctx, make_params(identity.clone()))
            .await
            .unwrap()
    );
    assert!(
        page::page_draft_list_user(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "user_id": 42})),
        )
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
        !page::page_draft_remove(&ctx, make_params(identity.clone()))
            .await
            .unwrap()
    );
    assert!(
        page::page_draft_save(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "user_id": 42, "page_id": null,
                "slug": "draft-page", "title": "Draft", "wikitext": "body",
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_draft_discard(&ctx, make_params(identity.clone()))
            .await
            .is_err()
    );
    assert!(
        page::page_draft_convert_to_pull_request(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "user_id": 42, "page_id": null,
                "slug": "draft-page", "title": "Draft",
            })),
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn page_endpoint_mutations_require_authenticated_actor() {
    let (state, transaction) = empty_harness().await;
    let ctx =
        ServiceContext::new(&state, &transaction).with_request(request(None, Some(1)));
    let ip = "127.0.0.1";

    assert!(
        page::page_create(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "wikitext": "body", "title": "Title",
                "alt_title": null, "slug": "new-page", "layout": null,
                "revision_comments": "", "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_edit(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page": 10, "last_revision_id": 20,
                "revision_comments": "", "user_id": 42,
                "wikitext": "body", "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_delete(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page": 10, "last_revision_id": 20,
                "revision_comments": "", "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_move(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page": 10, "last_revision_id": 20,
                "new_slug": "moved", "revision_comments": "",
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_restore(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "revision_comments": "",
                "user_id": 42, "slug": null, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_rollback(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page": 10, "last_revision_id": 20,
                "revision_number": 1, "revision_comments": "",
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_undo(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page": 10, "last_revision_id": 20,
                "revision_number": 1, "revision_comments": "",
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_layout(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "layout": null,
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_rating_disabled(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "rating_disabled": true,
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_restrictions(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "source_restricted": true,
                "history_restricted": false, "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_bot_access(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "bot_access": null,
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_length_extension(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10,
                "max_source_length_override": null, "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_license(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "license": null,
                "license_other": null, "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_theme(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10,
                "theme": {"type": "inherit"}, "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_visibility_policy(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10,
                "visibility_policy": "default", "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::wikidot_legacy_set_tags(
            &ctx,
            make_params(serde_json::json!({
                "page_id": 10, "last_revision_id": 20, "action_index": 0,
                "action_fingerprint": "fingerprint", "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_deletion_decide(
            &ctx,
            make_params(serde_json::json!({
                "page_id": 10, "last_revision_id": 20,
                "decision": "approve",
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_rerender(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "category_id": 5, "page_id": 10,
            })),
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn page_endpoint_authenticated_setters_still_require_permission() {
    let (state, transaction) = empty_harness().await;
    let ctx = ServiceContext::new(&state, &transaction)
        .with_request(request(Some(42), Some(1)));
    let ip = "127.0.0.1";

    assert!(
        page::page_set_rating_disabled(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "rating_disabled": true,
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_restrictions(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "source_restricted": true,
                "history_restricted": false, "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_bot_access(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "bot_access": null,
                "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_length_extension(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10,
                "max_source_length_override": null, "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_license(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10, "license": null,
                "license_other": null, "user_id": 42, "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_set_visibility_policy(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "page_id": 10,
                "visibility_policy": "default", "user_id": 42,
                "ip_address": ip,
            })),
        )
        .await
        .is_err()
    );
}

#[tokio::test]
async fn page_endpoint_forum_feed_validates_kind_and_scope() {
    let db =
        MockDatabase::new(DbBackend::Postgres).append_query_results([[site_model()]]);
    let (state, transaction) = harness(db, Config::integration_testing()).await;
    let ctx = ServiceContext::new(&state, &transaction);
    assert_error_code(
        page::wikidot_forum_feed(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "kind": "bogus"})),
        )
        .await,
        ErrorType::BadRequest,
    );

    let db =
        MockDatabase::new(DbBackend::Postgres).append_query_results([[site_model()]]);
    let (state, transaction) = harness(db, Config::integration_testing()).await;
    let ctx = ServiceContext::new(&state, &transaction);
    assert_error_code(
        page::wikidot_forum_feed(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "kind": "threads",
                "category_id": 5, "thread_id": 7,
            })),
        )
        .await,
        ErrorType::BadRequest,
    );
}

#[tokio::test]
async fn page_endpoint_discussion_create_handles_missing_and_foreign_page() {
    let db =
        MockDatabase::new(DbBackend::Postgres).append_query_results([[site_model()]]);
    let (state, transaction) = harness(db, Config::integration_testing()).await;
    let ctx = ServiceContext::new(&state, &transaction);
    assert!(
        page::wikidot_page_discussion_create(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .unwrap()
        .is_none()
    );

    let db = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[site_model()]])
        .append_query_results([[page_model(2, false)]]);
    let (state, transaction) = harness(db, Config::integration_testing()).await;
    let ctx = ServiceContext::new(&state, &transaction);
    assert!(
        page::wikidot_page_discussion_create(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "page_id": 10})),
        )
        .await
        .unwrap()
        .is_none()
    );
}

#[tokio::test]
async fn page_endpoint_render_delegation_reports_missing_site() {
    let (state, transaction) = empty_harness().await;
    let ctx = ServiceContext::new(&state, &transaction);

    assert!(
        page::wikidot_page_preview(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "title": "Title", "wikitext": "body",
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::wikidot_page_preview(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "title": "Title", "wikitext": "body",
                "syntax_only": true,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::wikidot_list_pages_module(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "module_body": "", "parameters": {},
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::wikidot_categories_page_list_module(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "category_id": 5})),
        )
        .await
        .is_err()
    );
    assert!(
        page::wikidot_forum_module(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "module_name": "ForumRecentPostsModule",
                "parameters": {},
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::wikidot_members_list_module(
            &ctx,
            make_params(serde_json::json!({"site_id": 1, "parameters": {}})),
        )
        .await
        .is_ok()
    );
    assert!(
        page::wikidot_list_pages_feed(
            &ctx,
            make_params(serde_json::json!({"site_id": 1})),
        )
        .await
        .is_err()
    );
    assert!(matches!(
        page::wikidot_site_changes_feed(
            &ctx,
            make_params(serde_json::json!({"site_id": 1})),
        )
        .await,
        Ok(None) | Err(_)
    ));
    assert!(matches!(
        page::wikidot_sitemap(&ctx, make_params(serde_json::json!({"site_id": 1})),)
            .await,
        Ok(None) | Err(_)
    ));
}

#[tokio::test]
async fn page_endpoint_misc_delegation_handles_empty_database() {
    let (state, transaction) = empty_harness().await;
    let ctx = ServiceContext::new(&state, &transaction);

    assert!(
        page::page_check_empty_policy(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "user_id": 42, "wikitext": "body",
            })),
        )
        .await
        .unwrap()
    );
    assert!(
        page::user_page_history(&ctx, make_params(serde_json::json!({"user_id": 42})),)
            .await
            .is_ok()
    );
    assert!(
        page::page_check_duplicate_titles(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "title": "Title",
            })),
        )
        .await
        .is_ok()
    );
    assert!(
        page::page_lint_wikitext(
            &ctx,
            make_params(serde_json::json!({
                "site_id": 1, "wikitext": "body",
            })),
        )
        .await
        .is_ok()
    );
    assert!(
        page::page_tags_select(
            &ctx,
            make_params(serde_json::json!({
                "site": 1, "categories": null, "pages": null,
            })),
        )
        .await
        .is_err()
    );
    assert!(
        page::page_select(
            &ctx,
            make_params(serde_json::json!({
                "site": 1, "pagetype": null, "categories": null,
                "tags_any": null, "tags_all": null, "tags_none": null,
                "parent": null, "created_by": null, "rating": null,
                "order": null,
            })),
        )
        .await
        .is_err()
    );
}
