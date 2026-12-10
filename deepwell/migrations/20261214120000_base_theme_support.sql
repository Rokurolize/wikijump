ALTER TABLE page_category
    ADD COLUMN is_theme_category BOOLEAN NOT NULL DEFAULT FALSE;

ALTER TABLE page
    ADD COLUMN base_theme_page_id BIGINT NULL REFERENCES page(page_id) ON DELETE SET NULL;

CREATE TABLE theme_page (
    page_id BIGINT PRIMARY KEY REFERENCES page(page_id) ON DELETE CASCADE,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    theme_css TEXT NOT NULL DEFAULT '',
    demo_wikitext TEXT NOT NULL DEFAULT '',
    replaces_base_css BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_theme_page_site_id ON theme_page(site_id);
