CREATE TABLE mass_rollback_batch (
    batch_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    target_user_id BIGINT NOT NULL REFERENCES "user" (user_id) ON DELETE CASCADE,
    initiated_by BIGINT NOT NULL REFERENCES "user" (user_id),
    window_seconds BIGINT CHECK (window_seconds IS NULL OR window_seconds > 0),
    cutoff_at TIMESTAMPTZ,
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 3 AND 1000),
    status TEXT NOT NULL DEFAULT 'executed' CHECK (status IN ('executed', 'undone')),
    summary JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    undone_at TIMESTAMPTZ,
    undone_by BIGINT REFERENCES "user" (user_id)
);

CREATE INDEX idx_mass_rollback_batch_site
    ON mass_rollback_batch (site_id, created_at DESC);

CREATE TABLE mass_rollback_item (
    item_record_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    batch_id BIGINT NOT NULL REFERENCES mass_rollback_batch (batch_id) ON DELETE CASCADE,
    item_kind TEXT NOT NULL CHECK (item_kind IN ('forum_post', 'forum_thread', 'page_draft', 'page_created', 'page_revision')),
    item_id BIGINT NOT NULL,
    action_taken TEXT NOT NULL CHECK (action_taken IN ('deleted', 'reverted_and_hidden', 'skipped_not_latest')),
    previous_state JSONB NOT NULL DEFAULT '{}'::jsonb
);

CREATE INDEX idx_mass_rollback_item_batch
    ON mass_rollback_item (batch_id, item_record_id);
