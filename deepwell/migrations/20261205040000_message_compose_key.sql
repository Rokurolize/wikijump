ALTER TABLE message_draft
    ADD COLUMN compose_key TEXT NULL;

ALTER TABLE message_record
    ADD COLUMN compose_key TEXT NULL;

CREATE UNIQUE INDEX message_draft_user_compose_key_uniq
    ON message_draft (user_id, compose_key)
    WHERE compose_key IS NOT NULL;

CREATE UNIQUE INDEX message_record_sender_compose_key_uniq
    ON message_record (sender_id, compose_key)
    WHERE compose_key IS NOT NULL;
