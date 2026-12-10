CREATE TABLE forum_reply_notification (
    forum_reply_notification_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    read_at TIMESTAMP WITH TIME ZONE,
    site_id BIGINT NOT NULL REFERENCES site(site_id),
    forum_thread_id BIGINT NOT NULL REFERENCES forum_thread(forum_thread_id),
    parent_post_id BIGINT NOT NULL REFERENCES forum_post(forum_post_id),
    reply_post_id BIGINT NOT NULL REFERENCES forum_post(forum_post_id),
    recipient_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    replier_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    reply_title TEXT NOT NULL DEFAULT '',
    UNIQUE (recipient_user_id, reply_post_id)
);

CREATE INDEX forum_reply_notification_recipient_idx
    ON forum_reply_notification (recipient_user_id, read_at, created_at DESC, forum_reply_notification_id DESC);
