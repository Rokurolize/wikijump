CREATE TABLE site_content_gate (
    content_gate_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    label TEXT NOT NULL,
    warning_message TEXT NOT NULL DEFAULT '',
    min_age SMALLINT CHECK (min_age IS NULL OR (min_age >= 1 AND min_age <= 120)),
    require_membership BOOLEAN NOT NULL DEFAULT FALSE,
    require_authenticated BOOLEAN NOT NULL DEFAULT FALSE,
    allowed_editor_role_ids BIGINT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    UNIQUE (site_id, tag)
);

CREATE TABLE page_content_gate (
    page_id BIGINT NOT NULL REFERENCES page(page_id) ON DELETE CASCADE,
    content_gate_id BIGINT NOT NULL REFERENCES site_content_gate(content_gate_id) ON DELETE CASCADE,
    applied_by_user_id BIGINT REFERENCES known_user(user_id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (page_id, content_gate_id)
);

CREATE INDEX idx_page_content_gate_gate_id
    ON page_content_gate (content_gate_id);

CREATE TABLE user_site_content_gate_preference (
    user_id BIGINT NOT NULL REFERENCES "user"(user_id) ON DELETE CASCADE,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('show_always', 'gate', 'hide_always')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, site_id, tag)
);
