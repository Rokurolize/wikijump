CREATE TABLE site_alias (
    site_alias_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    alias_slug TEXT NOT NULL UNIQUE,
    target_site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    created_by_id BIGINT REFERENCES "user"(user_id) ON DELETE SET NULL,
    note TEXT
);

CREATE INDEX idx_site_alias_target_site_id ON site_alias (target_site_id);
