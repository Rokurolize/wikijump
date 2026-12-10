ALTER TABLE site
    ADD COLUMN max_image_file_size_bytes BIGINT CHECK (max_image_file_size_bytes IS NULL OR max_image_file_size_bytes > 0),
    ADD COLUMN max_image_width INTEGER CHECK (max_image_width IS NULL OR max_image_width > 0),
    ADD COLUMN max_image_height INTEGER CHECK (max_image_height IS NULL OR max_image_height > 0);
