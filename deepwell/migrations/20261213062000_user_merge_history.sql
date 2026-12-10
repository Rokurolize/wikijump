CREATE TABLE user_merge (
    merge_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    source_user_id BIGINT NOT NULL UNIQUE REFERENCES "user" (user_id),
    target_user_id BIGINT NOT NULL REFERENCES "user" (user_id),
    merged_by_user_id BIGINT NOT NULL REFERENCES "user" (user_id),
    reason TEXT NOT NULL CHECK (length(reason) > 0 AND length(reason) <= 500),
    summary JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (source_user_id <> target_user_id)
);

CREATE INDEX idx_user_merge_target_user_id
    ON user_merge (target_user_id);
