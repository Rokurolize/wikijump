CREATE TABLE site_creation_invite (
    invite_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE CHECK (length(token_hash) = 64),
    token_prefix TEXT NOT NULL CHECK (length(token_prefix) BETWEEN 4 AND 16),
    created_by BIGINT NOT NULL REFERENCES "user" (user_id),
    intended_for_user_id BIGINT REFERENCES "user" (user_id) ON DELETE SET NULL,
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    expires_at TIMESTAMPTZ,
    consumed_at TIMESTAMPTZ,
    consumed_by BIGINT REFERENCES "user" (user_id) ON DELETE SET NULL,
    created_site_id BIGINT REFERENCES site (site_id) ON DELETE SET NULL,
    revoked_at TIMESTAMPTZ,
    revoked_by BIGINT REFERENCES "user" (user_id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_site_creation_invite_created
    ON site_creation_invite (created_at DESC);
