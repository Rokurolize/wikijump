ALTER TABLE site
    ADD COLUMN delete_fragments_with_parent BOOLEAN NOT NULL DEFAULT FALSE;
