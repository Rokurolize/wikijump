CREATE INDEX IF NOT EXISTS page_revision_user_created_idx
    ON page_revision (user_id, created_at DESC, revision_id DESC);

CREATE INDEX IF NOT EXISTS file_revision_user_created_idx
    ON file_revision (user_id, created_at DESC, revision_id DESC);

CREATE INDEX IF NOT EXISTS forum_post_revision_user_created_idx
    ON forum_post_revision (user_id, created_at DESC, forum_post_revision_id DESC);
