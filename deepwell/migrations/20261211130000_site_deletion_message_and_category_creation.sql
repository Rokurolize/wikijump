ALTER TABLE site
    ADD COLUMN require_deletion_message BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN restrict_new_category_creation BOOLEAN NOT NULL DEFAULT FALSE;
