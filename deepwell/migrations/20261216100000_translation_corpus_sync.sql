-- Translation corpus sync, same-slug lifecycle fix, and delta backfill tracking.
--
-- 1. Allow multiple soft-deleted page incarnations to share a historical
--    (source_site, source_fullname) in wikidot_page_snapshot; live slug
--    uniqueness is already enforced by page_current_site_slug_unique.
ALTER TABLE wikidot_page_snapshot
    DROP CONSTRAINT IF EXISTS wikidot_page_snapshot_source_site_source_fullname_key;

CREATE INDEX IF NOT EXISTS wikidot_page_snapshot_site_fullname_idx
    ON wikidot_page_snapshot (source_site, source_fullname);

-- 2. Per-entity completeness tracking for delta-only backfill workers.
--    completeness_mask bits:
--      bit 0 (1):   page_meta_core
--      bit 1 (2):   lifecycle_identities
--      bit 2 (4):   head_source
--      bit 3 (8):   revision_list
--      bit 4 (16):  revision_bodies
--      bit 5 (32):  discussion_meta
--      bit 6 (64):  discussion_posts
--      bit 7 (128): file_manifest
--      bit 8 (256): file_blobs
CREATE TABLE IF NOT EXISTS wikidot_entity_sync_state (
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    fullname TEXT NOT NULL,
    page_id BIGINT REFERENCES page(page_id) ON DELETE SET NULL,
    wikidot_page_id BIGINT,
    entity_uuid UUID,
    completeness_mask INTEGER NOT NULL DEFAULT 0,
    remote_updated_at TIMESTAMPTZ,
    remote_revision_count INTEGER CHECK (remote_revision_count IS NULL OR remote_revision_count >= 0),
    remote_comment_count INTEGER CHECK (remote_comment_count IS NULL OR remote_comment_count >= 0),
    remote_commented_at TIMESTAMPTZ,
    forum_thread_id BIGINT,
    last_meta_seen_at TIMESTAMPTZ,
    last_source_sync_at TIMESTAMPTZ,
    last_rev_sync_at TIMESTAMPTZ,
    last_disc_sync_at TIMESTAMPTZ,
    last_file_sync_at TIMESTAMPTZ,
    PRIMARY KEY (site_id, fullname)
);

CREATE INDEX IF NOT EXISTS wikidot_entity_sync_state_incomplete_idx
    ON wikidot_entity_sync_state (site_id, completeness_mask, remote_updated_at DESC);

CREATE INDEX IF NOT EXISTS wikidot_entity_sync_state_wikidot_id_idx
    ON wikidot_entity_sync_state (site_id, wikidot_page_id)
    WHERE wikidot_page_id IS NOT NULL;

-- 3. Thread-level pagination cursor for incremental discussion tail fetches.
CREATE TABLE IF NOT EXISTS wikidot_discussion_sync_state (
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    forum_thread_id BIGINT NOT NULL,
    page_id BIGINT REFERENCES page(page_id) ON DELETE SET NULL,
    total_pages_known INTEGER NOT NULL DEFAULT 0 CHECK (total_pages_known >= 0),
    highest_fetched_page INTEGER NOT NULL DEFAULT 0 CHECK (highest_fetched_page >= 0),
    highest_post_id BIGINT,
    fetched_post_count INTEGER NOT NULL DEFAULT 0 CHECK (fetched_post_count >= 0),
    last_checked_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (site_id, forum_thread_id)
);

-- 4. Persistent negative-cache tombstones (permanent & TTL) to eliminate
--    repeated probes of 404/deleted/forbidden pages and uncreated threads.
CREATE TABLE IF NOT EXISTS wikidot_negative_cache (
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    entity_kind TEXT NOT NULL CHECK (entity_kind IN ('page', 'discussion', 'revision', 'file')),
    entity_key TEXT NOT NULL,
    reason TEXT NOT NULL,
    http_status INTEGER,
    fault_string TEXT,
    first_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_checked_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    retry_after TIMESTAMPTZ,
    attempt_count INTEGER NOT NULL DEFAULT 1 CHECK (attempt_count >= 1),
    PRIMARY KEY (site_id, entity_kind, entity_key)
);

CREATE INDEX IF NOT EXISTS wikidot_negative_cache_retry_idx
    ON wikidot_negative_cache (site_id, entity_kind, retry_after)
    WHERE retry_after IS NOT NULL;
