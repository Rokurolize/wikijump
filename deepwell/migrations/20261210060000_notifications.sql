CREATE TABLE notification (
    notification_id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES "user"(user_id) ON DELETE CASCADE,
    site_id BIGINT REFERENCES site(site_id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    url TEXT,
    actor_user_id BIGINT REFERENCES known_user(user_id) ON DELETE SET NULL,
    forum_thread_id BIGINT REFERENCES forum_thread(forum_thread_id) ON DELETE CASCADE,
    forum_post_id BIGINT REFERENCES forum_post(forum_post_id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    read_at TIMESTAMPTZ,
    deleted_at TIMESTAMPTZ
);

CREATE INDEX notification_user_active_idx
    ON notification (user_id, created_at DESC)
    WHERE deleted_at IS NULL;

CREATE INDEX notification_user_unread_idx
    ON notification (user_id, notification_id)
    WHERE deleted_at IS NULL AND read_at IS NULL;
