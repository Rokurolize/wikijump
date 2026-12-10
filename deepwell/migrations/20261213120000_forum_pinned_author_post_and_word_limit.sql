ALTER TABLE forum_thread
    ADD COLUMN pinned_author_post_id BIGINT REFERENCES forum_post(forum_post_id) ON DELETE SET NULL;

ALTER TABLE site
    ADD COLUMN forum_collapsible_word_limit INTEGER;
