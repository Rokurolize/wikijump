CREATE TABLE audit_monitor (
    monitor_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT REFERENCES site(site_id),
    name TEXT NOT NULL,
    query JSONB NOT NULL,
    created_by BIGINT NOT NULL REFERENCES "user"(user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at TIMESTAMPTZ
);

CREATE INDEX audit_monitor_active_scope_idx
    ON audit_monitor (site_id, monitor_id)
    WHERE deleted_at IS NULL;
