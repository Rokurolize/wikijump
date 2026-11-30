CREATE TABLE page_lock_whitelist (
    page_lock_whitelist_id BIGSERIAL PRIMARY KEY,
    page_lock_id BIGINT NOT NULL REFERENCES page_lock (page_lock_id) ON DELETE CASCADE,
    user_id BIGINT NOT NULL REFERENCES known_user (user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),

    UNIQUE (page_lock_id, user_id)
);

CREATE INDEX page_lock_whitelist_page_lock_id_idx ON page_lock_whitelist (page_lock_id);
