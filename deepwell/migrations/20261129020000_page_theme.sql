ALTER TABLE page
    ADD COLUMN theme_kind TEXT NOT NULL DEFAULT 'inherit'
        CHECK (theme_kind IN ('inherit', 'built_in', 'external', 'custom')),
    ADD COLUMN theme_builtin_id BIGINT CHECK (theme_builtin_id > 0),
    ADD COLUMN theme_external_url TEXT,
    ADD COLUMN theme_custom_css TEXT CHECK (length(theme_custom_css) <= 65535),
    ADD CONSTRAINT page_theme_value_shape CHECK (
        (theme_kind = 'inherit' AND theme_builtin_id IS NULL AND theme_external_url IS NULL AND theme_custom_css IS NULL)
        OR (theme_kind = 'built_in' AND theme_builtin_id IS NOT NULL AND theme_external_url IS NULL AND theme_custom_css IS NULL)
        OR (theme_kind = 'external' AND theme_builtin_id IS NULL AND theme_external_url IS NOT NULL AND theme_custom_css IS NULL)
        OR (theme_kind = 'custom' AND theme_builtin_id IS NULL AND theme_external_url IS NULL AND theme_custom_css IS NOT NULL)
    );
