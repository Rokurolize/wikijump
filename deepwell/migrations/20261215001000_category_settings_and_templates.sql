CREATE TABLE category_policy (
    category_policy_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    category_slug TEXT NOT NULL,
    settings_overrides JSONB NOT NULL DEFAULT '{}'::jsonb,
    content_policy JSONB NOT NULL DEFAULT '{}'::jsonb,
    template_schema JSONB,
    require_template_for_creation BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (site_id, category_slug)
);

CREATE INDEX idx_category_policy_site_id ON category_policy (site_id);
