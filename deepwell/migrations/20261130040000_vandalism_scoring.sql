CREATE TABLE vandalism_score (
    score_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    site_id BIGINT NOT NULL REFERENCES site(site_id),
    page_id BIGINT NOT NULL REFERENCES page(page_id),
    revision_id BIGINT NOT NULL REFERENCES page_revision(revision_id),
    actor_user_id BIGINT REFERENCES known_user(user_id),
    event_type TEXT NOT NULL,
    score DOUBLE PRECISION NOT NULL,
    threshold DOUBLE PRECISION NOT NULL,
    flagged BOOLEAN NOT NULL,
    model_version TEXT NOT NULL,
    heuristic_version TEXT NOT NULL,
    config_snapshot JSONB NOT NULL,
    factors JSONB NOT NULL,
    inputs JSONB NOT NULL,

    CHECK (event_type IN ('create', 'edit')),
    CHECK (score >= 0 AND score <= 1),
    CHECK (threshold >= 0 AND threshold <= 1),
    CHECK (length(model_version) > 0),
    CHECK (length(heuristic_version) > 0)
);

CREATE UNIQUE INDEX vandalism_score_revision_unique_idx
    ON vandalism_score (revision_id);

CREATE INDEX vandalism_score_site_flagged_idx
    ON vandalism_score (site_id, flagged, created_at DESC);

CREATE INDEX vandalism_score_page_idx
    ON vandalism_score (page_id, created_at DESC);

ALTER TABLE moderation_review_item
    ADD COLUMN vandalism_score_id BIGINT REFERENCES vandalism_score(score_id);

ALTER TABLE moderation_review_item
    DROP CONSTRAINT moderation_review_item_item_type_check;

ALTER TABLE moderation_review_item
    ADD CONSTRAINT moderation_review_item_item_type_check
        CHECK (item_type IN ('content_flag', 'report', 'vandalism_score')),
    ADD CONSTRAINT moderation_review_item_vandalism_shape_check CHECK (
        item_type != 'vandalism_score'
        OR (vandalism_score_id IS NOT NULL AND site_id IS NOT NULL)
    );

CREATE INDEX moderation_review_item_vandalism_score_idx
    ON moderation_review_item (vandalism_score_id)
    WHERE item_type = 'vandalism_score';

INSERT INTO platform_setting (key, value, updated_at, updated_by)
VALUES (
    'vandalism_scoring',
    '{
        "enabled": true,
        "disabled_site_ids": [],
        "flag_threshold": 0.60,
        "weights": {
            "account_age": 0.18,
            "membership_age": 0.08,
            "contribution_count": 0.10,
            "recent_edit_velocity": 0.12,
            "recent_forum_velocity": 0.06,
            "staff_status": -0.20,
            "replacement_ratio": 0.28,
            "page_owner": -0.15,
            "risky_component": 0.06,
            "tiered_word_flag": 0.10
        },
        "model_version": "cluebot-static-v1",
        "heuristic_version": "heuristic-v1",
        "automatic_action_enabled": false
    }'::JSONB,
    NOW(),
    NULL
)
ON CONFLICT (key) DO NOTHING;
