CREATE TABLE forum_thread_tag (
    forum_thread_tag_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    forum_thread_id BIGINT NOT NULL REFERENCES forum_thread(forum_thread_id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    created_by BIGINT NOT NULL REFERENCES known_user(user_id),
    UNIQUE (forum_thread_id, tag)
);

CREATE INDEX forum_thread_tag_site_tag_idx
    ON forum_thread_tag (site_id, tag, forum_thread_id);

CREATE TABLE forum_post_tag (
    forum_post_tag_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    forum_post_id BIGINT NOT NULL REFERENCES forum_post(forum_post_id) ON DELETE CASCADE,
    tag TEXT NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    created_by BIGINT NOT NULL REFERENCES known_user(user_id),
    UNIQUE (forum_post_id, tag)
);

CREATE INDEX forum_post_tag_site_tag_idx
    ON forum_post_tag (site_id, tag, forum_post_id);
