ALTER TABLE message
    DROP CONSTRAINT IF EXISTS message_check;

UPDATE message
SET flag_inbox = TRUE,
    flag_outbox = TRUE
WHERE flag_self = TRUE;
