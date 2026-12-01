CREATE TABLE page_lock_release (
    page_lock_release_id BIGSERIAL PRIMARY KEY,
    page_lock_id BIGINT NOT NULL REFERENCES page_lock (page_lock_id) ON DELETE CASCADE,
    user_id BIGINT NOT NULL REFERENCES known_user (user_id),
    created_by BIGINT NOT NULL REFERENCES known_user (user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    revoked_by BIGINT REFERENCES known_user (user_id),
    consumed_at TIMESTAMPTZ,
    consumed_by_revision_id BIGINT REFERENCES page_revision (revision_id),
    reason TEXT NOT NULL DEFAULT '',
    CHECK (expires_at > created_at),
    CHECK (revoked_at IS NULL OR consumed_at IS NULL)
);

CREATE INDEX page_lock_release_page_lock_id_idx ON page_lock_release (page_lock_id);
CREATE INDEX page_lock_release_user_id_idx ON page_lock_release (user_id);
CREATE UNIQUE INDEX page_lock_release_active_unique_idx
    ON page_lock_release (page_lock_id, user_id)
    WHERE revoked_at IS NULL AND consumed_at IS NULL;
