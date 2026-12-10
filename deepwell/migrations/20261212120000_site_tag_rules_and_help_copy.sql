ALTER TABLE site
    ADD COLUMN page_tags_help_copy TEXT;

CREATE TABLE site_tag_rule (
    site_tag_rule_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    rule_type TEXT NOT NULL,
    category_pattern TEXT,
    trigger_tags TEXT[] NOT NULL DEFAULT ARRAY[]::TEXT[],
    tags TEXT[] NOT NULL DEFAULT ARRAY[]::TEXT[],
    min_count INTEGER,
    max_count INTEGER,
    pattern TEXT,
    message TEXT NOT NULL DEFAULT '',
    enabled BOOLEAN NOT NULL DEFAULT true,
    priority INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (length(trim(name)) > 0),
    CHECK (rule_type IN (
        'require_any',
        'require_all',
        'forbid_all',
        'mutually_exclusive',
        'require_if_present',
        'max_total_tags',
        'pattern_match'
    )),
    CHECK (min_count IS NULL OR min_count >= 0),
    CHECK (max_count IS NULL OR max_count >= 0),
    CHECK (min_count IS NULL OR max_count IS NULL OR min_count <= max_count),
    UNIQUE (site_id, name)
);

CREATE INDEX site_tag_rule_site_id_idx
    ON site_tag_rule (site_id, priority, site_tag_rule_id);
