ALTER TABLE site
    ADD COLUMN hide_score_before_vote BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN self_vote_blocked_values SMALLINT[] NOT NULL DEFAULT '{}';

ALTER TABLE page_category
    ADD COLUMN hide_score_before_vote BOOLEAN DEFAULT NULL,
    ADD COLUMN self_vote_blocked_values SMALLINT[] DEFAULT NULL;
