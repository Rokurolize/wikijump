/*
 * services/oauth2/structs/tests.rs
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

#[test]
fn scopes_and_pkce_methods_round_trip_through_their_wire_names() {
    for (name, scope) in [
        ("identify", OAuth2Scope::Identify),
        ("email", OAuth2Scope::Email),
        ("profile", OAuth2Scope::Profile),
        ("read", OAuth2Scope::Read),
        ("write", OAuth2Scope::Write),
    ] {
        assert_eq!(scope.as_str(), name);
        assert_eq!(name.parse::<OAuth2Scope>(), Ok(scope));
    }
    for (name, method) in [
        ("S256", OAuth2PkceMethod::S256),
        ("plain", OAuth2PkceMethod::Plain),
    ] {
        assert_eq!(method.as_str(), name);
        assert_eq!(name.parse::<OAuth2PkceMethod>(), Ok(method));
        assert_eq!(serde_json::to_value(method).unwrap(), json!(name));
    }
    assert_eq!("s256".parse::<OAuth2PkceMethod>(), Err(()));
    assert_eq!("Identify".parse::<OAuth2Scope>(), Err(()));
}

#[test]
fn registered_clients_are_confidential_unless_declared_public() {
    let input: RegisterOAuth2ClientInput = serde_json::from_value(json!({
        "name": "App",
        "redirect_uris": ["https://app.example.org/cb"],
        "allowed_scopes": ["identify"],
    }))
    .unwrap();
    assert!(input.is_confidential);
    assert_eq!(input.description, "");
}

fn summary() -> OAuth2ClientSummary {
    OAuth2ClientSummary::from(OAuth2ClientModel {
        client_id: str!("wj_client_test"),
        owner_user_id: 42,
        name: str!("App"),
        description: str!("About"),
        client_secret_hash: Some(str!("secret-hash")),
        redirect_uris: vec![str!("https://app.example.org/cb")],
        allowed_scopes: vec![str!("identify")],
        is_confidential: true,
        revoked_at: Some(OffsetDateTime::UNIX_EPOCH),
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
    })
}

#[test]
fn client_summary_carries_every_column_but_the_secret_hash() {
    assert_eq!(
        serde_json::to_value(summary()).unwrap(),
        json!({
            "client_id": "wj_client_test",
            "owner_user_id": 42,
            "name": "App",
            "description": "About",
            "redirect_uris": ["https://app.example.org/cb"],
            "allowed_scopes": ["identify"],
            "is_confidential": true,
            "revoked_at": "1970-01-01T00:00:00Z",
            "created_at": "1970-01-01T00:00:00Z",
            "updated_at": null,
        })
    );
}

#[test]
fn debug_output_shows_context_but_hides_every_secret() {
    let secret = || str!("top-secret");
    let registered = RegisteredOAuth2Client {
        client: summary(),
        client_secret: Some(secret()),
    };
    let authorized = AuthorizeOAuth2Output {
        code: secret(),
        redirect_uri: str!("https://app.example.org/cb"),
        scopes: vec![str!("identify")],
        state: Some(str!("state-1")),
        expires_at: OffsetDateTime::UNIX_EPOCH,
    };
    let exchange = ExchangeOAuth2CodeInput {
        client_id: str!("wj_client_test"),
        client_secret: Some(secret()),
        code: secret(),
        redirect_uri: str!("https://app.example.org/cb"),
        code_verifier: Some(secret()),
    };
    let refresh = RefreshOAuth2TokenInput {
        client_id: str!("wj_client_test"),
        client_secret: Some(secret()),
        refresh_token: secret(),
        scopes: None,
    };
    let revoke = RevokeOAuth2TokenInput {
        client_id: str!("wj_client_test"),
        client_secret: Some(secret()),
        token: secret(),
    };
    let tokens = OAuth2TokenResponse {
        token_type: str!("Bearer"),
        access_token: secret(),
        refresh_token: secret(),
        expires_in: 3600,
        scope: str!("identify"),
        scopes: vec![str!("identify")],
    };
    for (output, visible, redactions) in [
        (format!("{registered:?}"), "wj_client_test", 1),
        (format!("{authorized:?}"), "state-1", 1),
        (format!("{exchange:?}"), "https://app.example.org/cb", 3),
        (format!("{refresh:?}"), "scopes: None", 2),
        (format!("{revoke:?}"), "wj_client_test", 2),
        (format!("{tokens:?}"), "expires_in: 3600", 2),
    ] {
        assert!(!output.contains("top-secret"), "{output}");
        assert!(output.contains(visible), "{output}");
        assert_eq!(output.matches(r#""..""#).count(), redactions, "{output}");
    }
}
