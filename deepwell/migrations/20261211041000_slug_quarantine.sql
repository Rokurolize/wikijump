CREATE TABLE slug_quarantine (
    quarantine_id BIGSERIAL PRIMARY KEY,
    entity_type TEXT NOT NULL,
    entity_id BIGINT NOT NULL,
    site_id BIGINT REFERENCES site (site_id) ON DELETE CASCADE,
    slug TEXT NOT NULL,
    skeleton TEXT NOT NULL,
    reason TEXT NOT NULL,
    conflicting_slug TEXT,
    status TEXT NOT NULL DEFAULT 'pending',
    reviewed_by_user_id BIGINT REFERENCES known_user (user_id),
    reviewed_at TIMESTAMPTZ,
    review_notes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),

    CHECK (entity_type IN ('site', 'user', 'page')),
    CHECK (status IN ('pending', 'approved', 'rejected')),
    CHECK (length(slug) > 0),
    CHECK (length(reason) > 0),
    CHECK (status = 'pending' OR reviewed_by_user_id IS NOT NULL)
);

CREATE UNIQUE INDEX slug_quarantine_pending_entity_idx
    ON slug_quarantine (entity_type, entity_id)
    WHERE status = 'pending';

CREATE INDEX slug_quarantine_entity_status_idx ON slug_quarantine (entity_type, status);
CREATE INDEX slug_quarantine_site_status_idx ON slug_quarantine (site_id, status);
