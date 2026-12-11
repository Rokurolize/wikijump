CREATE TABLE user_read_history (
    read_history_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES "user" (user_id) ON DELETE CASCADE,
    site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    page_id BIGINT NOT NULL REFERENCES page (page_id) ON DELETE CASCADE,
    last_read_revision_id BIGINT REFERENCES page_revision (revision_id) ON DELETE SET NULL,
    read_count INT NOT NULL DEFAULT 1 CHECK (read_count >= 1),
    first_read_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_read_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (user_id, page_id)
);

CREATE INDEX idx_user_read_history_user_recent
    ON user_read_history (user_id, site_id, last_read_at DESC);
