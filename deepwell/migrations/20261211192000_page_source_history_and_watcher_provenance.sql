ALTER TABLE page
    ADD COLUMN source_revision_count INTEGER,
    ADD COLUMN history_import_mode TEXT NOT NULL DEFAULT 'none'
        CHECK (history_import_mode IN ('none', 'snapshot_only', 'full_timeline')),
    ADD COLUMN watchers_imported_at TIMESTAMPTZ;

ALTER TABLE site
    ADD COLUMN watchers_imported_at TIMESTAMPTZ;
