CREATE INDEX IF NOT EXISTS page_revision_nonzero_author_idx
    ON page_revision (site_id, user_id, page_id, revision_number, revision_id)
    WHERE revision_number <> 0;
