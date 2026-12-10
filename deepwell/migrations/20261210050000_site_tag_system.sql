CREATE TABLE site_tag (
    site_tag_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description_wikitext TEXT NOT NULL DEFAULT '',
    lock_start_at TIMESTAMPTZ,
    lock_end_at TIMESTAMPTZ,
    created_by BIGINT REFERENCES known_user(user_id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (length(trim(name)) > 0),
    CHECK (lock_start_at IS NULL OR lock_end_at IS NULL OR lock_start_at <= lock_end_at),
    UNIQUE (site_id, name)
);

CREATE INDEX site_tag_site_id_idx
    ON site_tag (site_id);

CREATE TABLE site_tag_role_lock (
    site_tag_id BIGINT NOT NULL REFERENCES site_tag(site_tag_id) ON DELETE CASCADE,
    role_id BIGINT NOT NULL REFERENCES role(role_id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (site_tag_id, role_id)
);

CREATE INDEX site_tag_role_lock_role_id_idx
    ON site_tag_role_lock (role_id);

CREATE TABLE site_tag_relation (
    site_tag_relation_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    source_tag_id BIGINT NOT NULL REFERENCES site_tag(site_tag_id) ON DELETE CASCADE,
    target_tag_id BIGINT NOT NULL REFERENCES site_tag(site_tag_id) ON DELETE CASCADE,
    relation_type TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (source_tag_id <> target_tag_id),
    CHECK (relation_type IN ('requires', 'conflicts', 'suggests', 'warns_conflict', 'related')),
    UNIQUE (site_id, source_tag_id, target_tag_id, relation_type)
);

CREATE INDEX site_tag_relation_site_source_idx
    ON site_tag_relation (site_id, source_tag_id);

CREATE INDEX site_tag_relation_site_target_idx
    ON site_tag_relation (site_id, target_tag_id);
