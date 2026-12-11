ALTER TABLE site
    ADD COLUMN deny_empty_pages BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN drafts_enabled BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN draft_expiry_days INTEGER,
    ADD COLUMN draft_require_discard_confirm BOOLEAN NOT NULL DEFAULT false;

ALTER TABLE page_draft
    ADD COLUMN author_note TEXT NOT NULL DEFAULT '',
    ADD COLUMN is_suggestion BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN expires_at TIMESTAMPTZ;
