ALTER TABLE page_category
    ADD COLUMN pull_requests_enabled BOOLEAN NOT NULL DEFAULT false;

CREATE TABLE page_pull_request (
    page_pull_request_id BIGSERIAL PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ,
    resolved_at TIMESTAMPTZ,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    page_id BIGINT NOT NULL REFERENCES page(page_id) ON DELETE CASCADE,
    author_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    base_revision_id BIGINT NOT NULL REFERENCES page_revision(revision_id),
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    proposed_title TEXT NOT NULL,
    proposed_wikitext TEXT NOT NULL,
    proposed_comments TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'open',
    reviewer_user_id BIGINT REFERENCES known_user(user_id),
    review_note TEXT,
    merged_revision_id BIGINT REFERENCES page_revision(revision_id),
    discussion_thread_id BIGINT REFERENCES forum_thread(forum_thread_id)
);

CREATE INDEX idx_page_pull_request_site_page_status
    ON page_pull_request (site_id, page_id, status);

CREATE INDEX idx_page_pull_request_site_author
    ON page_pull_request (site_id, author_user_id);
