ALTER TABLE page
    ADD COLUMN max_source_length_override INTEGER
    CHECK (max_source_length_override IS NULL OR max_source_length_override > 0);
