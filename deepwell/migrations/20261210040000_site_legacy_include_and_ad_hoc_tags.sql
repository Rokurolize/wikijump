ALTER TABLE site
    ADD COLUMN enable_legacy_includes BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN allow_ad_hoc_tags BOOLEAN NOT NULL DEFAULT true;
