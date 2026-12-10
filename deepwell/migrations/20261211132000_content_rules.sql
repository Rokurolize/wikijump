CREATE TABLE content_rule (
    content_rule_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    category_slug TEXT,
    kind TEXT NOT NULL CHECK (
        kind IN (
            'required_substring',
            'required_regex',
            'required_module',
            'required_include'
        )
    ),
    pattern TEXT NOT NULL,
    description TEXT,
    staff_bypass BOOLEAN NOT NULL DEFAULT TRUE,
    created_by BIGINT NOT NULL REFERENCES "user" (user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at TIMESTAMPTZ,

    CHECK (length(pattern) > 0)
);

CREATE INDEX content_rule_site_id_idx
    ON content_rule (site_id)
    WHERE deleted_at IS NULL;
