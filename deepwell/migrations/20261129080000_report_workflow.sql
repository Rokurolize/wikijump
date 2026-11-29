ALTER TABLE moderation_review_item
    ALTER COLUMN field DROP NOT NULL,
    ADD COLUMN reporter_user_id BIGINT REFERENCES known_user(user_id),
    ADD COLUMN report_reason TEXT,
    ADD COLUMN report_body TEXT,
    ADD COLUMN resolution_note_visibility TEXT NOT NULL DEFAULT 'reviewer_only';

ALTER TABLE moderation_review_item
    DROP CONSTRAINT moderation_review_item_item_type_check;

ALTER TABLE moderation_review_item
    ADD CONSTRAINT moderation_review_item_item_type_check CHECK (item_type IN ('content_flag', 'report')),
    ADD CONSTRAINT moderation_review_item_resolution_note_visibility_check CHECK (resolution_note_visibility IN ('reviewer_only')),
    ADD CONSTRAINT moderation_review_item_report_shape_check CHECK (
        item_type != 'report'
        OR (
            reporter_user_id IS NOT NULL
            AND report_reason IS NOT NULL
            AND length(btrim(report_reason)) > 0
        )
    ),
    ADD CONSTRAINT moderation_review_item_content_flag_shape_check CHECK (
        item_type != 'content_flag'
        OR (filter_id IS NOT NULL AND field IS NOT NULL)
    );

CREATE INDEX moderation_review_item_reporter_idx
    ON moderation_review_item (reporter_user_id, review_item_id DESC)
    WHERE item_type = 'report';

DROP TABLE message_report;
