ALTER TABLE site
    ADD COLUMN enable_section_editing BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN enable_append_editing BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN enable_data_forms BOOLEAN NOT NULL DEFAULT true;
