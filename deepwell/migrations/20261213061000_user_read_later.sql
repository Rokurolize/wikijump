CREATE TABLE user_read_later (
    read_later_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES "user" (user_id) ON DELETE CASCADE,
    page_id BIGINT NOT NULL REFERENCES page (page_id) ON DELETE CASCADE,
    position INT NOT NULL CHECK (position >= 0),
    note TEXT CHECK (note IS NULL OR length(note) <= 500),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (user_id, page_id)
);

CREATE INDEX idx_user_read_later_user_position
    ON user_read_later (user_id, position, created_at);
