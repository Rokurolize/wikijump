CREATE TABLE page_deletion_approval (
    page_id BIGINT NOT NULL REFERENCES page (page_id) ON DELETE CASCADE,
    user_id BIGINT NOT NULL REFERENCES known_user (user_id) ON DELETE CASCADE,
    revision_id BIGINT NOT NULL REFERENCES page_revision (revision_id) ON DELETE CASCADE,
    PRIMARY KEY (page_id, user_id)
);
