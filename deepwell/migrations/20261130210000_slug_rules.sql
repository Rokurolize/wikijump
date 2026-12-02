CREATE TABLE slug_rule (
    slug_rule_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site (site_id),
    kind TEXT NOT NULL CHECK (kind IN ('blacklist', 'whitelist')),
    pattern TEXT NOT NULL,
    note TEXT,
    created_by BIGINT NOT NULL REFERENCES "user" (user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at TIMESTAMPTZ,

    CHECK (length(pattern) > 0)
);

CREATE INDEX slug_rule_site_id_idx
    ON slug_rule (site_id)
    WHERE deleted_at IS NULL;

CREATE UNIQUE INDEX slug_rule_active_site_pattern_unique_idx
    ON slug_rule (site_id, pattern)
    WHERE deleted_at IS NULL;
