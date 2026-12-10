ALTER TABLE page
    ADD COLUMN visibility_policy TEXT NOT NULL DEFAULT 'default';

ALTER TABLE page_lock
    ADD COLUMN allowed_role_ids BIGINT[] NOT NULL DEFAULT '{}';
