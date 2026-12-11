CREATE TABLE site_ip_ban (
    ip_ban_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id BIGINT REFERENCES site (site_id) ON DELETE CASCADE,
    ban_mode TEXT NOT NULL CHECK (ban_mode IN ('hashed_exact', 'hashed_subnet_v4_24', 'hashed_subnet_v6_48', 'cidr_range')),
    match_key TEXT NOT NULL CHECK (length(match_key) BETWEEN 3 AND 128),
    display_label TEXT NOT NULL CHECK (length(display_label) BETWEEN 1 AND 128),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 3 AND 1000),
    created_by BIGINT NOT NULL REFERENCES "user" (user_id),
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    revoked_by BIGINT REFERENCES "user" (user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_site_ip_ban_active
    ON site_ip_ban (site_id, ban_mode, match_key)
    WHERE revoked_at IS NULL;
