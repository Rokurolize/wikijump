CREATE TABLE page_hold (
    page_hold_id BIGSERIAL PRIMARY KEY,
    page_id BIGINT NOT NULL REFERENCES page (page_id),
    site_id BIGINT NOT NULL REFERENCES site (site_id),
    user_id BIGINT NOT NULL REFERENCES known_user (user_id),
    reason TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    lifted_at TIMESTAMPTZ,
    lifted_by_user_id BIGINT REFERENCES known_user (user_id),

    CHECK (length(reason) > 0),
    CHECK (lifted_at IS NULL OR lifted_by_user_id IS NOT NULL)
);

CREATE UNIQUE INDEX page_hold_active_page_id_idx
    ON page_hold (page_id)
    WHERE lifted_at IS NULL;

CREATE INDEX page_hold_site_id_idx ON page_hold (site_id);
CREATE INDEX page_hold_page_id_idx ON page_hold (page_id);
