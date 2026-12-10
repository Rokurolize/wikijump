CREATE TABLE page_edit_denied_attempt (
    attempt_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site (site_id) ON DELETE CASCADE,
    page_id BIGINT REFERENCES page (page_id) ON DELETE SET NULL,
    slug TEXT NOT NULL CHECK (length(slug) BETWEEN 1 AND 256),
    user_id BIGINT REFERENCES "user" (user_id) ON DELETE SET NULL,
    reason TEXT NOT NULL CHECK (reason IN ('page_locked', 'permission_denied', 'category_restricted', 'site_blocked', 'banned', 'other')),
    source_ip_hash TEXT CHECK (source_ip_hash IS NULL OR length(source_ip_hash) <= 128),
    attempted_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_page_edit_denied_attempt_site_time
    ON page_edit_denied_attempt (site_id, attempted_at DESC);

CREATE INDEX idx_page_edit_denied_attempt_site_slug
    ON page_edit_denied_attempt (site_id, slug, attempted_at DESC);
