/*
 * services/context/test_state.rs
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

use crate::config::Config;
use crate::hash::k12_hash;
use crate::locales::Localizations;
use crate::middleware::RpcTokenDigest;
use crate::models::{
    message_recipient, message_record, page, page_category, page_revision, role, site,
    text, user,
};
use crate::runtime::{ServerState, ServerStateInner, ServerStateParts};
use crate::services::blob::MimeAnalyzer;
use crate::services::email::EmailMailer;
use crate::services::render::COMPILED_GENERATOR;
use crate::types::{
    AccessPolicy, License, MessageRecipientType, PageRevisionType, PageVisibilityPolicy,
    UserColorScheme, UserFontPreference, UserNotificationDisplayMode, UserType,
};
use redis::aio::MultiplexedConnection;
use redis::{AsyncConnectionConfig, RedisConnectionInfo};
use rsmq_async::Rsmq;
use s3::bucket::Bucket;
use s3::creds::Credentials;
use s3::region::Region;
use sea_orm::{DatabaseConnection, IntoMockRow, MockRow, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use time::OffsetDateTime;
use tokio::io::{AsyncWriteExt, DuplexStream};
use tokio::sync::Semaphore;

/// Redis holds no keys and accepts every write.
pub(crate) const REDIS_EMPTY: &[u8] = b"$-1\r\n";

/// What an empty Redis answers instead of nil. The job queue reads its settings with HMGET and TIME.
const EMPTY_REDIS_REPLIES: [(&str, &str); 11] = [
    ("DEL", ":0\r\n"),
    ("EVALSHA", ":1\r\n"),
    ("HINCRBY", ":1\r\n"),
    ("HMGET", "*3\r\n$1\r\n0\r\n$1\r\n0\r\n$2\r\n-1\r\n"),
    ("HSET", ":1\r\n"),
    ("INCR", ":1\r\n"),
    ("PUBLISH", ":0\r\n"),
    ("SCAN", "*2\r\n$1\r\n0\r\n*0\r\n"),
    ("SET", "+OK\r\n"),
    ("TIME", "*2\r\n$1\r\n1\r\n$1\r\n0\r\n"),
    ("ZADD", ":1\r\n"),
];

async fn answer_redis_commands(mut stream: DuplexStream, reply: &'static [u8]) {
    let mut decoder = Default::default();
    let mut transaction: Option<Vec<&[u8]>> = None;
    while let Ok(command) =
        redis::parse_redis_value_async(&mut decoder, &mut stream).await
    {
        let words: Vec<Vec<u8>> = redis::from_redis_value(command).unwrap();
        let command = String::from_utf8_lossy(&words[0]);
        let own_reply = EMPTY_REDIS_REPLIES
            .iter()
            .find(|(name, _)| reply == REDIS_EMPTY && *name == command)
            .map_or(reply, |(_, own_reply)| own_reply.as_bytes());
        let answer = match (&*command, &mut transaction) {
            ("SCRIPT", _) => b"+OK\r\n".to_vec(),
            ("MULTI", _) if reply == REDIS_EMPTY => {
                transaction = Some(Vec::new());
                b"+OK\r\n".to_vec()
            }
            ("EXEC", Some(replies)) => {
                let header = format!("*{}\r\n", replies.len()).into_bytes();
                let answer = [header, replies.concat()].concat();
                transaction = None;
                answer
            }
            (_, Some(replies)) => {
                replies.push(own_reply);
                b"+QUEUED\r\n".to_vec()
            }
            _ => own_reply.to_vec(),
        };
        stream.write_all(&answer).await.unwrap();
    }
}

pub(crate) async fn state_with_database(database: DatabaseConnection) -> ServerState {
    state_with_redis_reply(database, b"+OK\r\n").await
}

pub(crate) async fn state_with_redis_reply(
    database: DatabaseConnection,
    reply: &'static [u8],
) -> ServerState {
    let bucket = Bucket::new(
        "unit-test",
        Region::UsEast1,
        Credentials::anonymous().unwrap(),
    )
    .unwrap();
    state_with_redis_reply_and_bucket(database, reply, bucket).await
}

pub(crate) async fn state_with_redis_reply_and_s3_endpoint(
    database: DatabaseConnection,
    reply: &'static [u8],
    endpoint: String,
) -> ServerState {
    let bucket = Bucket::new(
        "unit-test",
        Region::Custom {
            region: "test".to_owned(),
            endpoint,
        },
        Credentials::anonymous().unwrap(),
    )
    .unwrap()
    .with_path_style();
    state_with_redis_reply_and_bucket(database, reply, bucket).await
}

async fn state_with_redis_reply_and_bucket(
    database: DatabaseConnection,
    reply: &'static [u8],
    bucket: Box<Bucket>,
) -> ServerState {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (client, server) = tokio::io::duplex(1024);
    tokio::spawn(answer_redis_commands(server, reply));
    let (redis, driver) = MultiplexedConnection::new_with_config(
        &RedisConnectionInfo::default(),
        client,
        AsyncConnectionConfig::default(),
    )
    .await
    .unwrap();
    tokio::spawn(driver);
    let config = Config::integration_testing();

    Arc::new(ServerStateInner::new(ServerStateParts {
        rpc_token_digest: RpcTokenDigest::parse(&"a".repeat(64)).unwrap(),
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

pub(crate) fn inserted_id_row(column: &'static str, id: i64) -> MockRow {
    BTreeMap::from([(column, Value::from(id))]).into_mock_row()
}

pub(crate) fn sample_user(user_id: i64) -> user::Model {
    user::Model {
        user_id,
        user_type: UserType::Regular,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        revision: 0,
        deleted_at: None,
        platform_banned_at: None,
        platform_ban_reason: None,
        platform_banned_by: None,
        name: "Example User".to_owned(),
        slug: "example-user".to_owned(),
        name_changes_left: 2,
        last_name_change_added_at: OffsetDateTime::UNIX_EPOCH,
        last_renamed_at: None,
        email: "user@example.com".to_owned(),
        email_verified_at: Some(OffsetDateTime::UNIX_EPOCH),
        email_validation_info: None,
        email_validation_at: None,
        password: "stored-password-hash".to_owned(),
        multi_factor_secret: None,
        multi_factor_recovery_codes: None,
        multi_factor_last_totp_step: None,
        locales: vec!["en".to_owned()],
        color_scheme: UserColorScheme::System,
        font_preference: UserFontPreference::Default,
        no_redirect: false,
        desktop_notifications_enabled: false,
        notify_forum_replies: true,
        message_email_forwarding: "disabled".to_owned(),
        notification_display_mode: UserNotificationDisplayMode::Standard,
        avatar_s3_hash: None,
        tinyavatar_s3_hash: None,
        forum_signature: None,
        real_name: None,
        pronouns: None,
        birthday: None,
        location: None,
        biography: None,
        website: None,
        user_page: None,
        analytics_opt_out: false,
        data_processing_consent_at: None,
        privacy_policy_version: None,
    }
}

pub(crate) fn sample_site() -> site::Model {
    site::Model {
        site_id: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        from_wikidot: false,
        access_policy: AccessPolicy::Open,
        slug: str!("test-site"),
        name: str!("Test Site"),
        tagline: String::new(),
        description: String::new(),
        locale: str!("en"),
        default_page: str!("start"),
        top_bar_page: str!("nav:top"),
        side_bar_page: str!("nav:side"),
        preferred_domain: None,
        layout: None,
        license: License::CcBySa40,
        forum_max_nest_level: 3,
        favicon_source: None,
        ios_icon_source: None,
        windows_tile_source: None,
        settings_revision: 1,
        welcome_page: str!("system:welcome"),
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
        master_admin_user_id: None,
        educational: false,
        educational_organization: None,
        educational_purpose: None,
        watchers_imported_at: None,
    }
}

pub(crate) fn sample_message_record(
    external_id: &str,
    sender_id: i64,
) -> message_record::Model {
    message_record::Model {
        external_id: external_id.to_owned(),
        created_at: OffsetDateTime::UNIX_EPOCH,
        drafted_at: OffsetDateTime::UNIX_EPOCH,
        retracted_at: None,
        sender_id,
        subject: format!("subject {external_id}"),
        wikitext_hash: k12_hash(external_id.as_bytes()).to_vec(),
        compiled_hash: k12_hash(external_id.as_bytes()).to_vec(),
        compiled_at: OffsetDateTime::UNIX_EPOCH,
        compiled_generator: COMPILED_GENERATOR.clone(),
        reply_to: None,
        forwarded_from: None,
        compose_key: None,
        sender_site_id: Some(1),
        delivered_by_user_id: Some(1),
        is_official_staff_notice: true,
    }
}

pub(crate) fn sample_message_recipient(
    record_id: &str,
    recipient_id: i64,
    recipient_type: MessageRecipientType,
) -> message_recipient::Model {
    message_recipient::Model {
        record_id: record_id.to_owned(),
        recipient_id,
        recipient_type,
    }
}

pub(crate) fn sample_text(contents: &str) -> text::Model {
    text::Model {
        hash: k12_hash(contents.as_bytes()).to_vec(),
        contents: contents.to_owned(),
    }
}

pub(crate) fn sample_page() -> page::Model {
    page::Model {
        page_id: 10,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        from_wikidot: false,
        site_id: 1,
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
        visibility_policy: PageVisibilityPolicy::Default,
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

pub(crate) fn sample_category(slug: &str) -> page_category::Model {
    page_category::Model {
        category_id: 5,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        site_id: 1,
        slug: slug.to_owned(),
        layout: None,
        top_bar_page: None,
        side_bar_page: None,
        template_page_id: None,
        license: None,
        license_other: None,
        rating_enabled: None,
        rating_permission: None,
        rating_visibility: None,
        rating_type: None,
        rating_hide_duration_seconds: None,
        hide_score_before_vote: None,
        self_vote_blocked_values: None,
        per_page_discussion: None,
        settings_revision: 1,
        theme_kind: "inherit".to_owned(),
        theme_builtin_id: None,
        theme_external_url: None,
        theme_custom_css: None,
        autonumber_enabled: false,
        autonumber_next: 1,
        is_theme_category: false,
        redirect_policy: "allow_all".to_owned(),
        redirect_allowed_role_ids: Vec::new(),
        offsite_redirect_allowed_role_ids: Vec::new(),
        require_redirect_confirmation: false,
        pull_requests_enabled: false,
    }
}

pub(crate) fn sample_revision() -> page_revision::Model {
    page_revision::Model {
        revision_id: 20,
        revision_type: PageRevisionType::Create,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        revision_number: 0,
        page_id: 10,
        site_id: 1,
        user_id: 1,
        anonymous_author_ip: None,
        from_wikidot: false,
        changes: Vec::new(),
        wikitext_hash: k12_hash(b"source").to_vec(),
        compiled_body_html_hash: k12_hash(b"body").to_vec(),
        compiled_body_styles_hash: None,
        compiled_top_bar_html_hash: Some(k12_hash(b"bar").to_vec()),
        compiled_side_bar_html_hash: Some(k12_hash(b"bar").to_vec()),
        compiled_at: OffsetDateTime::UNIX_EPOCH,
        compiled_generator: COMPILED_GENERATOR.clone(),
        comments: String::new(),
        hidden: Vec::new(),
        title: "Sample".to_owned(),
        alt_title: None,
        secondary_title: None,
        slug: "sample".to_owned(),
        tags: Vec::new(),
        preview: None,
        override_title: None,
        override_description: None,
        override_header_main: None,
        override_header_sub: None,
        override_noindex: false,
        override_primary_image: None,
    }
}

pub(crate) fn sample_role() -> role::Model {
    role::Model {
        role_id: 7,
        site_id: 1,
        name: "Editors".to_owned(),
        description: String::new(),
        from_wikidot: false,
        is_virtual: false,
        require_mfa: false,
        parent_role_id: None,
        revision: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
    }
}
