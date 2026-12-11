CREATE TABLE user_username_history (
    history_id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES "user"(user_id) ON DELETE CASCADE,
    previous_name TEXT NOT NULL,
    previous_slug TEXT NOT NULL,
    new_name TEXT NOT NULL,
    new_slug TEXT NOT NULL,
    changed_by BIGINT NOT NULL REFERENCES known_user(user_id),
    changed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX user_username_history_user_idx
    ON user_username_history (user_id, changed_at DESC);

CREATE INDEX user_username_history_previous_slug_idx
    ON user_username_history (previous_slug, changed_at DESC);
