ALTER TABLE site
    ADD COLUMN exclude_deleted_user_votes BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN exclude_banned_user_votes BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN exclude_departed_user_votes BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN nice_score_easter_egg BOOLEAN NOT NULL DEFAULT FALSE;
