ALTER TABLE page_category
    ADD COLUMN rating_hide_duration_seconds BIGINT NULL
        CHECK (rating_hide_duration_seconds IS NULL OR rating_hide_duration_seconds >= 0);
