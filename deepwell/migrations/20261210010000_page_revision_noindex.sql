ALTER TABLE page_revision
    ADD COLUMN override_noindex BOOLEAN NOT NULL DEFAULT FALSE;
