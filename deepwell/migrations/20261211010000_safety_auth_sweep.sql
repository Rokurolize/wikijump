ALTER TABLE role
    ADD COLUMN require_mfa BOOLEAN NOT NULL DEFAULT FALSE;

CREATE TABLE site_ban_sync (
    target_site_id BIGINT PRIMARY KEY REFERENCES site(site_id),
    source_site_id BIGINT NOT NULL REFERENCES site(site_id),
    created_by BIGINT NOT NULL REFERENCES known_user(user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CHECK (target_site_id <> source_site_id)
);

CREATE INDEX site_ban_sync_source_site_idx
    ON site_ban_sync (source_site_id);

CREATE TABLE site_ban_mirror (
    target_site_id BIGINT NOT NULL REFERENCES site(site_id),
    source_site_id BIGINT NOT NULL REFERENCES site(site_id),
    user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    PRIMARY KEY (target_site_id, user_id),
    CHECK (target_site_id <> source_site_id)
);

CREATE INDEX site_ban_mirror_source_user_idx
    ON site_ban_mirror (source_site_id, user_id);

CREATE TABLE site_staff_sync (
    target_site_id BIGINT PRIMARY KEY REFERENCES site(site_id),
    source_site_id BIGINT NOT NULL REFERENCES site(site_id),
    created_by BIGINT NOT NULL REFERENCES known_user(user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CHECK (target_site_id <> source_site_id)
);

CREATE INDEX site_staff_sync_source_site_idx
    ON site_staff_sync (source_site_id);

ALTER TABLE moderation_review_item
    DROP CONSTRAINT moderation_review_item_item_type_check;

ALTER TABLE moderation_review_item
    ADD CONSTRAINT moderation_review_item_item_type_check
        CHECK (item_type IN ('content_flag', 'report', 'vandalism_score', 'registration_spike')),
    ADD CONSTRAINT moderation_review_item_registration_spike_shape_check CHECK (
        item_type != 'registration_spike'
        OR (site_id IS NULL AND object_type = 'user')
    );

INSERT INTO platform_setting (key, value, updated_at, updated_by)
VALUES (
    'registration_spike_detection',
    '{
        "enabled": true,
        "window_minutes": 60,
        "baseline_windows": 24,
        "min_window_count": 10,
        "spike_multiplier": 3.0
    }'::JSONB,
    NOW(),
    NULL
)
ON CONFLICT (key) DO NOTHING;
