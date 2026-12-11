CREATE TABLE saml_identity_provider (
    provider_id BIGSERIAL PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    entity_id TEXT NOT NULL UNIQUE,
    sso_url TEXT NOT NULL,
    slo_url TEXT,
    x509_certificate_pem TEXT NOT NULL,
    name_id_format TEXT NOT NULL DEFAULT 'urn:oasis:names:tc:SAML:1.1:nameid-format:emailAddress',
    attribute_email TEXT NOT NULL DEFAULT 'email',
    attribute_username TEXT NOT NULL DEFAULT 'username',
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    allow_auto_link_by_email BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ
);

CREATE TABLE saml_user_link (
    saml_user_link_id BIGSERIAL PRIMARY KEY,
    provider_id BIGINT NOT NULL REFERENCES saml_identity_provider(provider_id) ON DELETE CASCADE,
    user_id BIGINT NOT NULL REFERENCES "user"(user_id) ON DELETE CASCADE,
    external_subject TEXT NOT NULL,
    external_email TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_login_at TIMESTAMPTZ,
    UNIQUE (provider_id, external_subject)
);

CREATE INDEX saml_user_link_user_idx
    ON saml_user_link (user_id, provider_id);

CREATE TABLE saml_authn_request (
    request_id TEXT PRIMARY KEY,
    provider_id BIGINT NOT NULL REFERENCES saml_identity_provider(provider_id) ON DELETE CASCADE,
    relay_state TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMPTZ NOT NULL,
    consumed_at TIMESTAMPTZ
);

CREATE INDEX saml_authn_request_provider_idx
    ON saml_authn_request (provider_id, expires_at DESC);
