/*
 * services/saml/service/tests.rs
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
use crate::services::user::test_support::Script;
use std::net::{IpAddr, Ipv4Addr};
use time::OffsetDateTime;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const ENTITY_ID: &str = "https://idp.example.org/metadata";
const SSO_URL: &str = "https://idp.example.org/sso";
const SP_ENTITY_ID: &str = "https://wikijump.example.org/saml/sp";
const ACS_URL: &str = "https://wikijump.example.org/-/sso/saml/acs";
const CERTIFICATE: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8A";
const REQUEST_ID: &str = "_wj_request";

fn assert_error<T: std::fmt::Debug>(
    result: Result<T>,
    expected: ErrorType,
    reason: &str,
) {
    let error = result.unwrap_err();
    assert_eq!(error.error_type, expected, "{reason}");
    assert!(error.message.contains(reason), "{}", error.message);
}

fn assert_only_reads(sql: &[String]) {
    assert!(sql.iter().all(|sql| sql.starts_with("SELECT")), "{sql:?}");
}

fn provider() -> saml_identity_provider::Model {
    saml_identity_provider::Model {
        provider_id: 7,
        slug: str!("corp"),
        display_name: str!("Corp"),
        entity_id: str!(ENTITY_ID),
        sso_url: str!(SSO_URL),
        slo_url: None,
        x509_certificate_pem: str!(CERTIFICATE),
        name_id_format: str!(DEFAULT_NAME_ID_FORMAT),
        attribute_email: str!(DEFAULT_ATTRIBUTE_EMAIL),
        attribute_username: str!(DEFAULT_ATTRIBUTE_USERNAME),
        enabled: true,
        allow_auto_link_by_email: false,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
    }
}

#[test]
fn provider_slugs_are_short_lowercase_identifiers() {
    assert_eq!(validate_provider_slug(" Corp-1 ").unwrap(), "corp-1");
    assert_eq!(
        validate_provider_slug(&"a".repeat(64)).unwrap(),
        "a".repeat(64)
    );
    for slug in ["", "  ", "corp_1", "corp/1", &"a".repeat(65)] {
        assert_error(
            validate_provider_slug(slug),
            ErrorType::BadRequest,
            "slug must be 1-64",
        );
    }
}

#[test]
fn urls_must_be_https_or_loopback() {
    for url in [
        "https://idp.example.org",
        "http://localhost:8080/acs",
        "http://127.0.0.1/acs",
    ] {
        assert_eq!(
            validate_https_url(&format!(" {url} "), "sso_url").unwrap(),
            url
        );
    }
    for url in [
        "http://idp.example.org",
        "http://localhost.evil.example/acs",
        "http://127.0.0.1.evil.example/acs",
        "http://localhost@evil.example/acs",
        "https://",
        "javascript:alert(1)",
        "",
    ] {
        assert_error(
            validate_https_url(url, "sso_url"),
            ErrorType::BadRequest,
            "SAML sso_url must be an https:// URL",
        );
    }
}

fn creation() -> CreateSamlProviderInput {
    CreateSamlProviderInput {
        slug: str!("Corp"),
        display_name: str!(" Corp "),
        entity_id: format!(" {ENTITY_ID} "),
        sso_url: str!(SSO_URL),
        slo_url: None,
        x509_certificate_pem: format!(" {CERTIFICATE} "),
        name_id_format: None,
        attribute_email: Some(str!(" ")),
        attribute_username: None,
        enabled: true,
        allow_auto_link_by_email: false,
    }
}

async fn create(ctx: &ServiceContext<'_>) -> Result<SamlProviderView> {
    SamlService::create_provider(ctx, creation()).await
}

#[tokio::test]
async fn provider_creation_normalizes_input_and_fills_defaults() {
    let script = Script::default().rows([provider()]);
    let (created, sql) = script.run(create).await;
    assert_eq!(created.unwrap(), SamlProviderView::from(provider()));
    assert!(sql[0].starts_with(r#"INSERT INTO "saml_identity_provider""#));
    let written = [
        format!("'corp', 'Corp', '{ENTITY_ID}', '{SSO_URL}', NULL, '{CERTIFICATE}'"),
        format!("'{DEFAULT_NAME_ID_FORMAT}', 'email', 'username', TRUE, FALSE"),
    ]
    .join(", ");
    assert!(sql[0].contains(&written), "{}", sql[0]);

    script
        .assert_failures_surface(ErrorType::Saml, create)
        .await;
}

#[tokio::test]
async fn provider_creation_keeps_explicit_settings() {
    let input = CreateSamlProviderInput {
        slo_url: Some(str!("https://idp.example.org/slo")),
        name_id_format: Some(str!("format")),
        attribute_email: Some(str!("mail")),
        attribute_username: Some(str!("uid")),
        enabled: false,
        allow_auto_link_by_email: true,
        ..creation()
    };
    let (created, sql) = Script::default()
        .rows([provider()])
        .run(async |ctx| SamlService::create_provider(ctx, input).await)
        .await;
    created.unwrap();
    assert!(sql[0].contains("'https://idp.example.org/slo'"));
    assert!(sql[0].contains("'format', 'mail', 'uid', FALSE, TRUE"));
}

#[tokio::test]
async fn invalid_providers_are_refused_before_any_statement() {
    for (input, reason) in [
        (
            CreateSamlProviderInput {
                slug: str!("a b"),
                ..creation()
            },
            "provider slug",
        ),
        (
            CreateSamlProviderInput {
                display_name: str!(" "),
                ..creation()
            },
            "display_name cannot be empty",
        ),
        (
            CreateSamlProviderInput {
                entity_id: str!(" "),
                ..creation()
            },
            "entity_id cannot be empty",
        ),
        (
            CreateSamlProviderInput {
                sso_url: str!("http://idp.example.org"),
                ..creation()
            },
            "sso_url must be",
        ),
        (
            CreateSamlProviderInput {
                slo_url: Some(str!("http://idp.example.org")),
                ..creation()
            },
            "slo_url must be",
        ),
        (
            CreateSamlProviderInput {
                x509_certificate_pem: str!("-----BEGIN CERTIFICATE-----"),
                ..creation()
            },
            "x509_certificate_pem cannot be empty",
        ),
    ] {
        let (created, _) = Script::default()
            .run(async |ctx| SamlService::create_provider(ctx, input).await)
            .await;
        assert_error(created, ErrorType::BadRequest, reason);
    }
}

#[tokio::test]
async fn provider_listing_can_be_limited_to_enabled_ones() {
    let enabled_filter = r#"WHERE "saml_identity_provider"."enabled" = TRUE"#;
    for only_enabled in [true, false] {
        let script = Script::default().rows([provider()]);
        let (providers, sql) = script
            .run(async |ctx| SamlService::list_providers(ctx, only_enabled).await)
            .await;
        assert_eq!(providers.unwrap(), [SamlProviderView::from(provider())]);
        assert_eq!(sql[0].contains(enabled_filter), only_enabled);
        assert!(
            sql[0].ends_with(r#"ORDER BY "saml_identity_provider"."display_name" ASC"#)
        );
        script
            .assert_failures_surface(ErrorType::Saml, async |ctx| {
                SamlService::list_providers(ctx, only_enabled).await
            })
            .await;
    }
}

fn no_change() -> UpdateSamlProviderInput {
    UpdateSamlProviderInput {
        provider_id: 7,
        display_name: None,
        sso_url: None,
        slo_url: None,
        x509_certificate_pem: None,
        name_id_format: None,
        attribute_email: None,
        attribute_username: None,
        enabled: None,
        allow_auto_link_by_email: None,
    }
}

fn updating() -> Script {
    Script::default().rows([provider()]).rows([provider()])
}

#[tokio::test]
async fn provider_update_writes_only_the_given_columns() {
    let every_change = UpdateSamlProviderInput {
        provider_id: 7,
        display_name: Some(str!(" Renamed ")),
        sso_url: Some(str!("https://idp.example.org/new")),
        slo_url: Some(Some(str!("https://idp.example.org/slo"))),
        x509_certificate_pem: Some(str!(" NEWCERT ")),
        name_id_format: Some(str!("format")),
        attribute_email: Some(str!("mail")),
        attribute_username: Some(str!("uid")),
        enabled: Some(false),
        allow_auto_link_by_email: Some(true),
    };
    let clear_slo_url = UpdateSamlProviderInput {
        slo_url: Some(None),
        ..no_change()
    };
    for (input, assignments) in [
        (
            every_change,
            concat!(
                r#"SET "display_name" = 'Renamed', "#,
                r#""sso_url" = 'https://idp.example.org/new', "#,
                r#""slo_url" = 'https://idp.example.org/slo', "#,
                r#""x509_certificate_pem" = 'NEWCERT', "name_id_format" = 'format', "#,
                r#""attribute_email" = 'mail', "attribute_username" = 'uid', "#,
                r#""enabled" = FALSE, "allow_auto_link_by_email" = TRUE, "#,
                r#""updated_at" = '"#,
            ),
        ),
        (clear_slo_url, r#"SET "slo_url" = NULL, "updated_at" = '"#),
        (no_change(), r#"SET "updated_at" = '"#),
    ] {
        let (updated, sql) = updating()
            .run(async |ctx| SamlService::update_provider(ctx, input).await)
            .await;
        assert_eq!(updated.unwrap(), SamlProviderView::from(provider()));
        assert!(sql[1].contains(assignments), "{}", sql[1]);
        assert!(sql[1].contains(r#""saml_identity_provider"."provider_id" = 7"#));
    }

    updating()
        .assert_failures_surface(ErrorType::Saml, async |ctx| {
            SamlService::update_provider(ctx, no_change()).await
        })
        .await;
}

#[tokio::test]
async fn invalid_provider_updates_write_nothing() {
    for (input, reason) in [
        (
            UpdateSamlProviderInput {
                display_name: Some(str!(" ")),
                ..no_change()
            },
            "display_name cannot be empty",
        ),
        (
            UpdateSamlProviderInput {
                sso_url: Some(str!("http://idp.example.org")),
                ..no_change()
            },
            "sso_url must be",
        ),
        (
            UpdateSamlProviderInput {
                slo_url: Some(Some(str!("http://idp.example.org"))),
                ..no_change()
            },
            "slo_url must be",
        ),
        (
            UpdateSamlProviderInput {
                x509_certificate_pem: Some(str!("\n")),
                ..no_change()
            },
            "x509_certificate_pem cannot be empty",
        ),
    ] {
        let (updated, sql) = Script::default()
            .rows([provider()])
            .run(async |ctx| SamlService::update_provider(ctx, input).await)
            .await;
        assert_error(updated, ErrorType::BadRequest, reason);
        assert_only_reads(&sql);
    }

    let (updated, sql) = Script::default()
        .no_rows()
        .run(async |ctx| SamlService::update_provider(ctx, no_change()).await)
        .await;
    assert_error(updated, ErrorType::SamlProviderNotFound, "not found");
    assert_only_reads(&sql);
}

async fn delete(ctx: &ServiceContext<'_>) -> Result<()> {
    SamlService::delete_provider(ctx, 7).await
}

#[tokio::test]
async fn deleting_a_provider_reports_whether_it_existed() {
    let script = Script::default().affected(1);
    let (deleted, sql) = script.run(delete).await;
    deleted.unwrap();
    assert!(sql[0].starts_with(r#"DELETE FROM "saml_identity_provider""#));
    assert!(sql[0].ends_with(r#""provider_id" = 7"#));

    let (deleted, _) = Script::default().affected(0).run(delete).await;
    assert_error(deleted, ErrorType::SamlProviderNotFound, "not found");

    script
        .assert_failures_surface(ErrorType::Saml, delete)
        .await;
}

fn authn_input() -> StartSamlAuthnInput {
    StartSamlAuthnInput {
        provider_slug: str!("CORP"),
        sp_entity_id: format!(" {SP_ENTITY_ID} "),
        acs_url: str!(ACS_URL),
        relay_state: Some(str!("/start")),
    }
}

async fn start(ctx: &ServiceContext<'_>) -> Result<SamlAuthnRequestOutput> {
    SamlService::start_authn_request(ctx, authn_input()).await
}

fn pending_request() -> saml_authn_request::Model {
    let current_time = now();
    saml_authn_request::Model {
        request_id: str!(REQUEST_ID),
        provider_id: 7,
        relay_state: Some(str!("/stored")),
        created_at: current_time,
        expires_at: current_time + Duration::minutes(1),
        consumed_at: None,
    }
}

#[tokio::test]
async fn authn_request_is_stored_for_ten_minutes_before_it_is_returned() {
    let before = now();
    let script = Script::default()
        .rows([provider()])
        .rows([pending_request()]);
    let (started, sql) = script.run(start).await;
    let started = started.unwrap();
    let request_id = &started.request_id;
    assert!(request_id.starts_with("_wj_"));
    assert_eq!(request_id.len(), 36);
    assert_eq!(started.provider_id, 7);
    assert_eq!(started.provider_slug, "corp");
    assert_eq!(started.sso_url, SSO_URL);
    assert_eq!(started.relay_state.as_deref(), Some("/start"));
    assert!(started.expires_at >= before + Duration::minutes(10));
    assert!(started.expires_at <= now() + Duration::minutes(10));

    let xml = &started.saml_request_xml;
    assert_eq!(started.saml_request_b64, BASE64.encode(xml.as_bytes()));
    assert!(xml.contains(&format!(r#"ID="{request_id}""#)));
    assert!(xml.contains(&format!(r#"AssertionConsumerServiceURL="{ACS_URL}""#)));
    assert!(xml.contains(&format!("<saml:Issuer>{SP_ENTITY_ID}</saml:Issuer>")));

    assert!(sql[0].contains(r#""saml_identity_provider"."slug" = 'corp' AND"#));
    assert!(sql[0].contains(r#""saml_identity_provider"."enabled" = TRUE"#));
    assert!(sql[1].starts_with(r#"INSERT INTO "saml_authn_request""#));
    assert!(sql[1].contains(&format!("'{request_id}', 7, '/start'")));

    script.assert_failures_surface(ErrorType::Saml, start).await;
}

#[tokio::test]
async fn authn_request_needs_an_enabled_provider_and_valid_input() {
    let (started, sql) = Script::default().no_rows().run(start).await;
    assert_error(
        started,
        ErrorType::SamlProviderNotFound,
        "enabled SAML identity provider not found",
    );
    assert_only_reads(&sql);

    let bad_slug = StartSamlAuthnInput {
        provider_slug: str!("a b"),
        ..authn_input()
    };
    let bad_acs_url = StartSamlAuthnInput {
        acs_url: str!("http://evil.example/acs"),
        ..authn_input()
    };
    for (input, reason) in [
        (bad_slug, "provider slug"),
        (bad_acs_url, "acs_url must be"),
    ] {
        let (started, _) = Script::default()
            .run(async |ctx| SamlService::start_authn_request(ctx, input).await)
            .await;
        assert_error(started, ErrorType::BadRequest, reason);
    }
}

#[tokio::test]
async fn assertion_consumption_is_refused_until_xml_signature_verification_exists() {
    let input = ConsumeSamlAssertionInput {
        provider_slug: str!("corp"),
        sp_entity_id: str!(SP_ENTITY_ID),
        acs_url: str!(ACS_URL),
        saml_response_b64: str!("not-used"),
        relay_state: None,
        ip_address: IP,
        user_agent: str!("test-agent"),
    };
    let (login, sql) = Script::default()
        .run(async |ctx| SamlService::consume_assertion(ctx, input).await)
        .await;
    assert_error(
        login,
        ErrorType::InvalidAuthentication,
        "XML-DSig verification is implemented",
    );
    assert!(sql.is_empty());
}

fn stored_link() -> saml_user_link::Model {
    saml_user_link::Model {
        saml_user_link_id: 9,
        provider_id: 7,
        user_id: 42,
        external_subject: str!("alice"),
        external_email: Some(str!("old@example.org")),
        created_at: OffsetDateTime::UNIX_EPOCH,
        last_login_at: None,
    }
}

async fn link(ctx: &ServiceContext<'_>) -> Result<SamlUserLinkView> {
    let input = LinkSamlUserInput {
        provider_id: 7,
        user_id: 42,
        external_subject: str!(" alice "),
        external_email: None,
    };
    SamlService::link_user(ctx, input).await
}

#[tokio::test]
async fn linking_stores_the_trimmed_subject() {
    let script = Script::default().rows([stored_link()]);
    let (linked, sql) = script.run(link).await;
    assert_eq!(linked.unwrap(), SamlUserLinkView::from(stored_link()));
    assert!(sql[0].contains("7, 42, 'alice', NULL"), "{}", sql[0]);
    script.assert_failures_surface(ErrorType::Saml, link).await;

    let blank = LinkSamlUserInput {
        provider_id: 7,
        user_id: 42,
        external_subject: str!(" "),
        external_email: None,
    };
    let (linked, _) = Script::default()
        .run(async |ctx| SamlService::link_user(ctx, blank).await)
        .await;
    assert_error(
        linked,
        ErrorType::BadRequest,
        "external_subject cannot be empty",
    );
}

async fn list_links(ctx: &ServiceContext<'_>) -> Result<Vec<SamlUserLinkView>> {
    SamlService::list_user_links(ctx, 42).await
}

#[tokio::test]
async fn links_are_listed_for_one_user_oldest_first() {
    let script = Script::default().rows([stored_link()]);
    let (links, sql) = script.run(list_links).await;
    assert_eq!(links.unwrap(), [SamlUserLinkView::from(stored_link())]);
    assert!(sql[0].contains(r#"WHERE "saml_user_link"."user_id" = 42"#));
    assert!(sql[0].ends_with(r#"ORDER BY "saml_user_link"."created_at" ASC"#));
    script
        .assert_failures_surface(ErrorType::Saml, list_links)
        .await;
}

async fn unlink(ctx: &ServiceContext<'_>) -> Result<bool> {
    SamlService::unlink_user(ctx, 42, 7).await
}

#[tokio::test]
async fn unlinking_is_limited_to_the_users_own_link() {
    for (affected, expected) in [(1, true), (0, false)] {
        let script = Script::default().affected(affected);
        let (unlinked, sql) = script.run(unlink).await;
        assert_eq!(unlinked.unwrap(), expected);
        assert!(sql[0].ends_with(concat!(
            r#"WHERE "saml_user_link"."user_id" = 42 AND "#,
            r#""saml_user_link"."provider_id" = 7"#,
        )));
        script
            .assert_failures_surface(ErrorType::Saml, unlink)
            .await;
    }
}
