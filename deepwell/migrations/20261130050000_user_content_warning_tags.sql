CREATE TABLE user_content_warning_tag (
    user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    tag TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('warn', 'hide')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, tag)
);
