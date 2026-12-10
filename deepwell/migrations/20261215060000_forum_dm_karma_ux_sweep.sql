ALTER TABLE site
    ADD COLUMN IF NOT EXISTS hide_individual_votes BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS karma_enabled BOOLEAN NOT NULL DEFAULT TRUE;

CREATE TABLE IF NOT EXISTS forum_thread_backlink (
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    page_id BIGINT NOT NULL REFERENCES page(page_id) ON DELETE CASCADE,
    forum_thread_id BIGINT NOT NULL REFERENCES forum_thread(forum_thread_id) ON DELETE CASCADE,
    PRIMARY KEY (page_id, forum_thread_id)
);

CREATE INDEX IF NOT EXISTS forum_thread_backlink_thread_idx
    ON forum_thread_backlink (site_id, forum_thread_id);
