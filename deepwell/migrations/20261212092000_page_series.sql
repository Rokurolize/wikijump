CREATE TABLE page_series (
    page_series_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    slug TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_by_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    UNIQUE (site_id, slug)
);

CREATE TABLE page_series_entry (
    page_series_entry_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    page_series_id BIGINT NOT NULL REFERENCES page_series(page_series_id) ON DELETE CASCADE,
    page_id BIGINT NOT NULL REFERENCES page(page_id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    label TEXT,
    added_by_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    UNIQUE (page_series_id, page_id),
    UNIQUE (page_series_id, position)
);

CREATE INDEX idx_page_series_entry_page_id
    ON page_series_entry (page_id);
