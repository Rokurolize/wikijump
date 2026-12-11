CREATE INDEX relation_page_translation_dest_idx
    ON relation (dest_id, from_id)
    WHERE relation_type = 'page-translation'
      AND overwritten_at IS NULL
      AND deleted_at IS NULL;

CREATE INDEX relation_page_translation_from_idx
    ON relation (from_id, dest_id)
    WHERE relation_type = 'page-translation'
      AND overwritten_at IS NULL
      AND deleted_at IS NULL;

CREATE TABLE wikidot_bridge_cursor (
    site_id BIGINT PRIMARY KEY REFERENCES site(site_id) ON DELETE CASCADE,
    wikidot_site_id BIGINT,
    wikidot_unix_name TEXT NOT NULL,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    sync_pages BOOLEAN NOT NULL DEFAULT TRUE,
    sync_revisions BOOLEAN NOT NULL DEFAULT TRUE,
    sync_forums BOOLEAN NOT NULL DEFAULT TRUE,
    sync_files BOOLEAN NOT NULL DEFAULT TRUE,
    sync_translations BOOLEAN NOT NULL DEFAULT TRUE,
    last_page_revision_at TIMESTAMPTZ,
    last_forum_post_at TIMESTAMPTZ,
    last_synced_at TIMESTAMPTZ,
    last_error TEXT,
    total_pages_synced BIGINT NOT NULL DEFAULT 0,
    total_revisions_synced BIGINT NOT NULL DEFAULT 0,
    total_threads_synced BIGINT NOT NULL DEFAULT 0,
    total_posts_synced BIGINT NOT NULL DEFAULT 0,
    total_files_synced BIGINT NOT NULL DEFAULT 0,
    total_translations_synced BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE wikidot_bridge_event (
    event_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    entity_kind TEXT NOT NULL CHECK (
        entity_kind IN (
            'page',
            'page_revision',
            'forum_thread',
            'forum_post',
            'file',
            'translation'
        )
    ),
    external_id TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    status TEXT NOT NULL CHECK (
        status IN ('applied', 'skipped_duplicate', 'failed')
    ),
    error_message TEXT,
    processed_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (site_id, entity_kind, external_id, content_hash)
);

CREATE INDEX wikidot_bridge_event_site_processed_idx
    ON wikidot_bridge_event (site_id, processed_at DESC);
