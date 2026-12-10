CREATE TABLE site_family (
    site_family_id BIGSERIAL PRIMARY KEY,
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    mirror_staff_roles BOOLEAN NOT NULL DEFAULT true,
    mirror_page_permissions BOOLEAN NOT NULL DEFAULT false,
    mirror_categories BOOLEAN NOT NULL DEFAULT false,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ,

    CHECK (length(slug) > 0),
    CHECK (length(name) > 0)
);

CREATE TABLE site_family_member (
    site_family_member_id BIGSERIAL PRIMARY KEY,
    site_family_id BIGINT NOT NULL REFERENCES site_family (site_family_id) ON DELETE CASCADE,
    site_id BIGINT NOT NULL UNIQUE REFERENCES site (site_id) ON DELETE CASCADE,
    role TEXT NOT NULL,
    role_label TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ,

    CHECK (role IN ('main', 'sandbox', 'administration', 'translation', 'other'))
);

CREATE INDEX site_family_member_family_id_idx ON site_family_member (site_family_id);
CREATE INDEX site_family_member_family_role_idx ON site_family_member (site_family_id, role);
