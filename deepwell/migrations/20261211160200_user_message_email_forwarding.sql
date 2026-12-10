ALTER TABLE "user"
    ADD COLUMN message_email_forwarding TEXT NOT NULL DEFAULT 'disabled'
    CHECK (message_email_forwarding IN ('disabled', 'all', 'direct_only'));
