ALTER TABLE moderation_review_item
    DROP CONSTRAINT moderation_review_item_resolution_outcome_check;

ALTER TABLE moderation_review_item
    ADD CONSTRAINT moderation_review_item_resolution_outcome_check CHECK (
        resolution_outcome IS NULL
        OR resolution_outcome IN ('action_taken', 'no_action', 'invalid_spam', 'reporter_retracted')
    ),
    ADD CONSTRAINT moderation_review_item_reporter_retraction_shape_check CHECK (
        resolution_outcome IS DISTINCT FROM 'reporter_retracted'
        OR (
            item_type = 'report'
            AND reporter_user_id IS NOT NULL
            AND resolved_by = reporter_user_id
        )
    );
