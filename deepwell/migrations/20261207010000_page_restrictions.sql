ALTER TABLE page
    ADD COLUMN source_restricted BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN history_restricted BOOLEAN NOT NULL DEFAULT false;
