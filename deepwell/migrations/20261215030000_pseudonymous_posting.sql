CREATE TABLE user_pseudonym (
    pseudonym_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    user_id BIGINT NOT NULL REFERENCES "user" (user_id) ON DELETE CASCADE,
    is_anonymous BOOLEAN NOT NULL DEFAULT FALSE,
    display_name TEXT NOT NULL CHECK (length(display_name) BETWEEN 1 AND 80),
    target_type TEXT NOT NULL CHECK (target_type IN ('page_revision', 'forum_post', 'forum_thread')),
    target_id BIGINT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (target_type, target_id)
);

CREATE INDEX idx_user_pseudonym_site_user
    ON user_pseudonym (site_id, user_id, created_at DESC);

CREATE TABLE pseudonym_reveal_log (
    reveal_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    pseudonym_id BIGINT NOT NULL REFERENCES user_pseudonym (pseudonym_id) ON DELETE CASCADE,
    site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    revealed_by BIGINT NOT NULL REFERENCES "user" (user_id),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 3 AND 1000),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_pseudonym_reveal_log_site
    ON pseudonym_reveal_log (site_id, created_at DESC);
