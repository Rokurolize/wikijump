CREATE TABLE page_translation_link (
    translation_link_id BIGSERIAL PRIMARY KEY,
    source_site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    source_page_id BIGINT NOT NULL REFERENCES page (page_id) ON DELETE CASCADE,
    target_site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    target_page_id BIGINT NOT NULL REFERENCES page (page_id) ON DELETE CASCADE,
    synced_source_revision_id BIGINT,
    last_source_change_at TIMESTAMPTZ,
    last_notified_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (source_page_id, target_page_id),
    CHECK (source_page_id <> target_page_id)
);

CREATE INDEX page_translation_link_source_idx
    ON page_translation_link (source_site_id, source_page_id);

CREATE INDEX page_translation_link_target_idx
    ON page_translation_link (target_site_id, target_page_id);
