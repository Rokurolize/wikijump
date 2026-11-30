CREATE INDEX IF NOT EXISTS page_revision_first_author_user_idx
    ON page_revision (site_id, user_id, page_id)
    WHERE revision_number = 0;
