CREATE TABLE page_part (
    page_part_id BIGSERIAL PRIMARY KEY,
    page_id BIGINT NOT NULL REFERENCES page (page_id) ON DELETE CASCADE,
    part_index INTEGER NOT NULL CHECK (part_index >= 0),
    part_slug TEXT,
    title TEXT NOT NULL DEFAULT '',
    wikitext TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ,

    UNIQUE (page_id, part_index)
);

CREATE UNIQUE INDEX page_part_page_slug_idx
    ON page_part (page_id, part_slug)
    WHERE part_slug IS NOT NULL;

CREATE INDEX page_part_page_id_idx ON page_part (page_id);
