ALTER TABLE filter
    ADD COLUMN affects_message BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN match_kind TEXT NOT NULL DEFAULT 'regex',
    ADD COLUMN severity TEXT NOT NULL DEFAULT 'block',
    ADD COLUMN public_reason TEXT;

ALTER TABLE filter
    ADD CONSTRAINT filter_match_kind_check CHECK (match_kind IN ('regex', 'substring')),
    ADD CONSTRAINT filter_severity_check CHECK (severity IN ('block', 'flag')),
    ADD CONSTRAINT filter_substring_lowercase_check CHECK (match_kind = 'regex' OR regex = lower(regex)),
    ADD CONSTRAINT filter_tiered_block_public_reason_check CHECK (
        match_kind != 'substring'
        OR severity != 'block'
        OR (public_reason IS NOT NULL AND length(btrim(public_reason)) > 0)
    );

DROP INDEX filter_active_scope_regex_unique_idx;

CREATE UNIQUE INDEX filter_active_scope_pattern_unique_idx
    ON filter (
        COALESCE(site_id, 0),
        match_kind,
        (
            CASE
                WHEN match_kind = 'regex' AND left(regex, 4) = '(?i)' THEN 'i:' || substr(regex, 5)
                WHEN match_kind = 'regex' THEN 's:' || regex
                ELSE regex
            END
        )
    )
    WHERE deleted_at IS NULL;

CREATE TABLE moderation_review_item (
    review_item_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    resolved_at TIMESTAMPTZ,
    site_id BIGINT REFERENCES site(site_id),
    item_type TEXT NOT NULL,
    object_type TEXT NOT NULL,
    object_id TEXT NOT NULL,
    filter_id BIGINT REFERENCES filter(filter_id),
    field TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'open',
    resolution_outcome TEXT,
    resolved_by BIGINT REFERENCES known_user(user_id),
    resolution_note TEXT,
    dedupe_key TEXT NOT NULL,
    occurrence_count BIGINT NOT NULL DEFAULT 0,

    CHECK (item_type IN ('content_flag')),
    CHECK (status IN ('open', 'resolved')),
    CHECK ((status = 'open') = (resolved_at IS NULL)),
    CHECK ((status = 'open') = (resolution_outcome IS NULL)),
    CHECK ((status = 'open') = (resolved_by IS NULL)),
    CHECK (resolution_outcome IS NULL OR resolution_outcome IN ('action_taken', 'no_action', 'invalid_spam')),
    CHECK (occurrence_count >= 0),
    CHECK (length(dedupe_key) = 64)
);

CREATE UNIQUE INDEX moderation_review_item_open_dedupe_idx
    ON moderation_review_item (dedupe_key)
    WHERE status = 'open';

CREATE INDEX moderation_review_item_scope_status_idx
    ON moderation_review_item (site_id, status, review_item_id DESC);

CREATE INDEX moderation_review_item_object_idx
    ON moderation_review_item (object_type, object_id);

CREATE TABLE moderation_review_incidence (
    incidence_id BIGSERIAL PRIMARY KEY,
    review_item_id BIGINT NOT NULL REFERENCES moderation_review_item(review_item_id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    actor_user_id BIGINT REFERENCES known_user(user_id),
    ip_address INET NOT NULL,
    filter_id BIGINT NOT NULL REFERENCES filter(filter_id),
    severity TEXT NOT NULL,
    object_type TEXT NOT NULL,
    object_id TEXT NOT NULL,
    field TEXT NOT NULL,
    public_reason TEXT,
    submitted_value TEXT NOT NULL,
    context JSONB NOT NULL DEFAULT '{}'::JSONB,

    CHECK (severity IN ('flag')),
    CHECK (length(object_type) > 0),
    CHECK (length(object_id) > 0),
    CHECK (length(field) > 0)
);

CREATE INDEX moderation_review_incidence_item_idx
    ON moderation_review_incidence (review_item_id, incidence_id DESC);
