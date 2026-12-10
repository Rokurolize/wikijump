ALTER TABLE page_category
    ADD COLUMN redirect_policy TEXT NOT NULL DEFAULT 'allow_all'
        CHECK (redirect_policy IN ('allow_all', 'disable_all', 'restrict_offsite', 'restrict_all')),
    ADD COLUMN redirect_allowed_role_ids BIGINT[] NOT NULL DEFAULT '{}',
    ADD COLUMN offsite_redirect_allowed_role_ids BIGINT[] NOT NULL DEFAULT '{}',
    ADD COLUMN require_redirect_confirmation BOOLEAN NOT NULL DEFAULT FALSE;
