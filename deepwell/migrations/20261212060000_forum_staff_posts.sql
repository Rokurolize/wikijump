ALTER TABLE forum_post
    ADD COLUMN IF NOT EXISTS is_staff_post BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS staff_reply_status TEXT NOT NULL DEFAULT 'open'
        CHECK (staff_reply_status IN ('open', 'protected', 'closed'));
