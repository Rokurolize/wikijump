CREATE TABLE collaborative_page_config (
    page_id BIGINT PRIMARY KEY REFERENCES page(page_id) ON DELETE CASCADE,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    entry_template TEXT,
    default_order TEXT NOT NULL DEFAULT 'asc',
    allow_member_add BOOLEAN NOT NULL DEFAULT TRUE,
    allow_edit_others BOOLEAN NOT NULL DEFAULT FALSE,
    require_moderation BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE TABLE collaborative_entry (
    entry_id BIGSERIAL PRIMARY KEY,
    page_id BIGINT NOT NULL REFERENCES page(page_id) ON DELETE CASCADE,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    author_id BIGINT REFERENCES "user"(user_id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    updated_by_id BIGINT REFERENCES "user"(user_id) ON DELETE SET NULL,
    position BIGINT NOT NULL,
    wikitext TEXT NOT NULL,
    moderation_status TEXT NOT NULL DEFAULT 'approved',
    moderated_by_id BIGINT REFERENCES "user"(user_id) ON DELETE SET NULL,
    moderated_at TIMESTAMPTZ,
    moderation_note TEXT
);

CREATE INDEX idx_collaborative_entry_page_position
    ON collaborative_entry (page_id, position);

CREATE INDEX idx_collaborative_entry_site_status
    ON collaborative_entry (site_id, moderation_status);
