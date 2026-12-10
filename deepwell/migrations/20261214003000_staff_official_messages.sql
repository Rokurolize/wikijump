ALTER TABLE message_record
    ADD COLUMN IF NOT EXISTS sender_site_id BIGINT REFERENCES site(site_id),
    ADD COLUMN IF NOT EXISTS delivered_by_user_id BIGINT REFERENCES known_user(user_id),
    ADD COLUMN IF NOT EXISTS is_official_staff_notice BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX IF NOT EXISTS message_record_staff_notice_idx
    ON message_record (sender_site_id, created_at DESC)
    WHERE is_official_staff_notice = TRUE;
