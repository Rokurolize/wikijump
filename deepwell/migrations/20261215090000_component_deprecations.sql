CREATE TABLE component_deprecation (
    component_deprecation_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    component_page_id BIGINT NOT NULL REFERENCES page (page_id) ON DELETE CASCADE,
    action TEXT NOT NULL CHECK (action IN ('remove', 'replace', 'update', 'other')),
    replacement_slug TEXT CHECK (replacement_slug IS NULL OR length(replacement_slug) <= 255),
    message TEXT CHECK (message IS NULL OR length(message) <= 2000),
    deadline_at TIMESTAMPTZ,
    deprecated_by BIGINT REFERENCES "user" (user_id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (component_page_id)
);

CREATE INDEX idx_component_deprecation_site
    ON component_deprecation (site_id, component_page_id);
