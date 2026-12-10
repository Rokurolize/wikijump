ALTER TABLE page_vote
    ADD COLUMN disabled_reason TEXT;

CREATE INDEX IF NOT EXISTS idx_page_vote_user_created_active
    ON page_vote (user_id, created_at)
    WHERE deleted_at IS NULL;
