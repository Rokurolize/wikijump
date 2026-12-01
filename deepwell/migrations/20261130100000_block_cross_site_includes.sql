ALTER TABLE site
    ADD COLUMN block_cross_site_includes BOOLEAN NOT NULL DEFAULT false;
