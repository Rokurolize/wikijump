/*
 * services/saml/structs/tests.rs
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
use serde_json::json;
use std::net::Ipv4Addr;

#[test]
fn new_providers_are_enabled_but_never_link_by_email_unless_asked() {
    let input: CreateSamlProviderInput = serde_json::from_value(json!({
        "slug": "corp",
        "display_name": "Corp",
        "entity_id": "https://idp.example.org/metadata",
        "sso_url": "https://idp.example.org/sso",
        "x509_certificate_pem": "CERT",
    }))
    .unwrap();
    assert!(input.enabled);
    assert!(!input.allow_auto_link_by_email);
    assert_eq!(input.name_id_format, None);
}

#[test]
fn debug_output_hides_the_assertion_and_the_session_token() {
    let input = ConsumeSamlAssertionInput {
        provider_slug: str!("corp"),
        sp_entity_id: str!("https://sp.example.org"),
        acs_url: str!("https://sp.example.org/acs"),
        saml_response_b64: str!("secret-assertion"),
        relay_state: Some(str!("/start")),
        ip_address: Ipv4Addr::LOCALHOST.into(),
        user_agent: str!("test-agent"),
    };
    assert_eq!(
        format!("{input:?}"),
        concat!(
            r#"ConsumeSamlAssertionInput { provider_slug: "corp", "#,
            r#"sp_entity_id: "https://sp.example.org", "#,
            r#"acs_url: "https://sp.example.org/acs", saml_response_b64: "..", "#,
            r#"relay_state: Some("/start"), ip_address: 127.0.0.1, "#,
            r#"user_agent: "test-agent" }"#,
        )
    );

    let output = SamlLoginOutput {
        user_id: 42,
        provider_id: 7,
        external_subject: str!("alice@example.org"),
        session_token: str!("wj:secret-session"),
        auto_linked: true,
        relay_state: None,
    };
    assert_eq!(
        format!("{output:?}"),
        concat!(
            r#"SamlLoginOutput { user_id: 42, provider_id: 7, "#,
            r#"external_subject: "alice@example.org", session_token: "..", "#,
            r#"auto_linked: true, relay_state: None }"#,
        )
    );
}

#[test]
fn provider_view_carries_every_public_column_and_no_certificate() {
    let model = SamlProviderModel {
        provider_id: 7,
        slug: str!("corp"),
        display_name: str!("Corp"),
        entity_id: str!("https://idp.example.org/metadata"),
        sso_url: str!("https://idp.example.org/sso"),
        slo_url: Some(str!("https://idp.example.org/slo")),
        x509_certificate_pem: str!("CERT"),
        name_id_format: str!("format"),
        attribute_email: str!("mail"),
        attribute_username: str!("uid"),
        enabled: true,
        allow_auto_link_by_email: false,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
    };
    assert_eq!(
        serde_json::to_value(SamlProviderView::from(model)).unwrap(),
        json!({
            "provider_id": 7,
            "slug": "corp",
            "display_name": "Corp",
            "entity_id": "https://idp.example.org/metadata",
            "sso_url": "https://idp.example.org/sso",
            "slo_url": "https://idp.example.org/slo",
            "name_id_format": "format",
            "attribute_email": "mail",
            "attribute_username": "uid",
            "enabled": true,
            "allow_auto_link_by_email": false,
            "created_at": "1970-01-01T00:00:00Z",
            "updated_at": null,
        })
    );
}

#[test]
fn user_link_view_carries_every_column() {
    let model = SamlUserLinkModel {
        saml_user_link_id: 9,
        provider_id: 7,
        user_id: 42,
        external_subject: str!("alice"),
        external_email: Some(str!("alice@example.org")),
        created_at: OffsetDateTime::UNIX_EPOCH,
        last_login_at: Some(OffsetDateTime::UNIX_EPOCH),
    };
    assert_eq!(
        serde_json::to_value(SamlUserLinkView::from(model)).unwrap(),
        json!({
            "saml_user_link_id": 9,
            "provider_id": 7,
            "user_id": 42,
            "external_subject": "alice",
            "external_email": "alice@example.org",
            "created_at": "1970-01-01T00:00:00Z",
            "last_login_at": "1970-01-01T00:00:00Z",
        })
    );
}
