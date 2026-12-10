CREATE TABLE site_username_rule (
    rule_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id),
    match_kind TEXT NOT NULL CHECK (match_kind IN ('regex', 'substring', 'prefix', 'suffix')),
    pattern TEXT NOT NULL CHECK (length(btrim(pattern)) > 0),
    case_sensitive BOOLEAN NOT NULL DEFAULT FALSE,
    reason TEXT NOT NULL CHECK (length(btrim(reason)) > 0),
    created_by BIGINT NOT NULL REFERENCES known_user(user_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at TIMESTAMPTZ
);

CREATE INDEX site_username_rule_active_site_idx
    ON site_username_rule (site_id, rule_id)
    WHERE deleted_at IS NULL;

CREATE TABLE vandalism_action (
    action_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    score_id BIGINT NOT NULL REFERENCES vandalism_score(score_id),
    review_item_id BIGINT NOT NULL REFERENCES moderation_review_item(review_item_id),
    site_id BIGINT NOT NULL REFERENCES site(site_id),
    page_id BIGINT NOT NULL REFERENCES page(page_id),
    target_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    reverted_revision_id BIGINT REFERENCES page_revision(revision_id),
    revert_revision_id BIGINT REFERENCES page_revision(revision_id),
    effective_score DOUBLE PRECISION NOT NULL CHECK (effective_score >= 0 AND effective_score <= 1),
    prior_flag_count BIGINT NOT NULL DEFAULT 0 CHECK (prior_flag_count >= 0),
    actions_taken JSONB NOT NULL DEFAULT '[]'::JSONB,
    status TEXT NOT NULL DEFAULT 'pending_review' CHECK (status IN ('pending_review', 'approved', 'undone')),
    reviewed_by BIGINT REFERENCES known_user(user_id),
    reviewed_at TIMESTAMPTZ,
    review_note TEXT
);

CREATE INDEX vandalism_action_site_status_idx
    ON vandalism_action (site_id, status, action_id DESC);

CREATE INDEX vandalism_action_review_item_idx
    ON vandalism_action (review_item_id);

CREATE TABLE vandalism_user_restriction (
    restriction_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    site_id BIGINT REFERENCES site(site_id),
    vandalism_action_id BIGINT REFERENCES vandalism_action(action_id),
    rate_limit_multiplier DOUBLE PRECISION NOT NULL DEFAULT 1.0 CHECK (rate_limit_multiplier >= 1.0),
    posting_blocked_until TIMESTAMPTZ,
    frozen BOOLEAN NOT NULL DEFAULT FALSE,
    lifted_at TIMESTAMPTZ,
    lifted_by BIGINT REFERENCES known_user(user_id),
    lift_reason TEXT
);

CREATE INDEX vandalism_user_restriction_active_user_idx
    ON vandalism_user_restriction (user_id, restriction_id DESC)
    WHERE lifted_at IS NULL;

ALTER TABLE moderation_review_item
    DROP CONSTRAINT moderation_review_item_item_type_check;

ALTER TABLE moderation_review_item
    ADD CONSTRAINT moderation_review_item_item_type_check
        CHECK (item_type IN (
            'content_flag',
            'report',
            'vandalism_score',
            'registration_spike',
            'shared_ip_registration',
            'revert_alert',
            'tag_churn_alert'
        )),
    ADD CONSTRAINT moderation_review_item_shared_ip_shape_check CHECK (
        item_type != 'shared_ip_registration'
        OR (site_id IS NULL AND object_type = 'user')
    ),
    ADD CONSTRAINT moderation_review_item_revert_monitor_shape_check CHECK (
        item_type NOT IN ('revert_alert', 'tag_churn_alert')
        OR (site_id IS NOT NULL AND object_type = 'page')
    );

INSERT INTO platform_setting (key, value, updated_at, updated_by)
VALUES (
    'revert_monitor',
    '{
        "enabled": true,
        "disabled_site_ids": [],
        "window_minutes": 60,
        "min_revert_count": 2,
        "min_tag_churn_count": 3,
        "staff_revert_weight": 2
    }'::JSONB,
    NOW(),
    NULL
)
ON CONFLICT (key) DO NOTHING;
