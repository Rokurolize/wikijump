CREATE TABLE wikidot_user_bridge (
    bridge_id BIGSERIAL PRIMARY KEY,
    wikijump_user_id BIGINT NOT NULL UNIQUE REFERENCES "user"(user_id) ON DELETE CASCADE,
    wikidot_user_id INTEGER NOT NULL UNIQUE,
    wikidot_username TEXT NOT NULL,
    wikidot_slug TEXT NOT NULL,
    sync_profile_fields BOOLEAN NOT NULL DEFAULT TRUE,
    last_synced_at TIMESTAMPTZ,
    last_sync_status TEXT NOT NULL DEFAULT 'pending',
    last_sync_error TEXT,
    verified_via TEXT NOT NULL DEFAULT 'claim_token',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ
);

CREATE INDEX wikidot_user_bridge_status_idx
    ON wikidot_user_bridge (last_sync_status, updated_at DESC);
