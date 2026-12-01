-- Forum tier locks: allow locking forum categories and groups.
-- Follows the forum_thread_lock shape (active lock is the non-deleted, non-expired row).

CREATE TABLE forum_category_lock (
    forum_category_lock_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    updated_at TIMESTAMP WITH TIME ZONE,
    deleted_at TIMESTAMP WITH TIME ZONE,
    expires_at TIMESTAMP WITH TIME ZONE,
    from_wikidot BOOLEAN NOT NULL DEFAULT false,
    forum_category_id BIGINT NOT NULL REFERENCES forum_category(forum_category_id),
    user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    reason TEXT NOT NULL,
    lock_type TEXT NOT NULL,
    allow_new_posts BOOLEAN NOT NULL DEFAULT false,
    allow_post_edits BOOLEAN NOT NULL DEFAULT false,
    allow_post_deletions BOOLEAN NOT NULL DEFAULT false,

    UNIQUE (forum_category_id, deleted_at)
);

CREATE TABLE forum_group_lock (
    forum_group_lock_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    updated_at TIMESTAMP WITH TIME ZONE,
    deleted_at TIMESTAMP WITH TIME ZONE,
    expires_at TIMESTAMP WITH TIME ZONE,
    from_wikidot BOOLEAN NOT NULL DEFAULT false,
    forum_group_id BIGINT NOT NULL REFERENCES forum_group(forum_group_id),
    user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    reason TEXT NOT NULL,
    lock_type TEXT NOT NULL,
    allow_new_posts BOOLEAN NOT NULL DEFAULT false,
    allow_post_edits BOOLEAN NOT NULL DEFAULT false,
    allow_post_deletions BOOLEAN NOT NULL DEFAULT false,

    UNIQUE (forum_group_id, deleted_at)
);
