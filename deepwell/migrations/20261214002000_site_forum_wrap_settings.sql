ALTER TABLE site
    ADD COLUMN IF NOT EXISTS forum_summary_wrap_length INTEGER,
    ADD COLUMN IF NOT EXISTS forum_post_wrap_length INTEGER;
