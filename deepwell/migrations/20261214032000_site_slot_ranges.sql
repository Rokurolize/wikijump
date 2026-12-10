CREATE TABLE site_slot_range (
    slot_range_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    category_slug TEXT NOT NULL DEFAULT '_default',
    slug_prefix TEXT NOT NULL DEFAULT '',
    slug_suffix TEXT NOT NULL DEFAULT '',
    start_number INTEGER NOT NULL CHECK (start_number >= 0),
    end_number INTEGER NOT NULL CHECK (end_number >= start_number AND (end_number - start_number) <= 100000),
    zero_pad_width SMALLINT NOT NULL DEFAULT 0 CHECK (zero_pad_width >= 0 AND zero_pad_width <= 12),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    UNIQUE (site_id, name)
);

CREATE INDEX idx_site_slot_range_site_enabled
    ON site_slot_range (site_id, enabled);
