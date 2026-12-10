CREATE TABLE page_file_missing (
    from_page_id BIGINT NOT NULL REFERENCES page(page_id) ON DELETE CASCADE,
    to_site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    to_page_slug TEXT NOT NULL,
    file_name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    count INTEGER NOT NULL,
    PRIMARY KEY (from_page_id, to_site_id, to_page_slug, file_name)
);

CREATE INDEX idx_page_file_missing_target
    ON page_file_missing (to_site_id, to_page_slug, file_name);
