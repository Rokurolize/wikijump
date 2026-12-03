CREATE INDEX IF NOT EXISTS page_revision_wikitext_hash_idx
    ON page_revision (wikitext_hash);
CREATE INDEX IF NOT EXISTS page_revision_compiled_body_html_hash_idx
    ON page_revision (compiled_body_html_hash);
CREATE INDEX IF NOT EXISTS page_revision_compiled_body_styles_hash_idx
    ON page_revision (compiled_body_styles_hash)
    WHERE compiled_body_styles_hash IS NOT NULL;
CREATE INDEX IF NOT EXISTS page_revision_compiled_top_bar_html_hash_idx
    ON page_revision (compiled_top_bar_html_hash)
    WHERE compiled_top_bar_html_hash IS NOT NULL;
CREATE INDEX IF NOT EXISTS page_revision_compiled_side_bar_html_hash_idx
    ON page_revision (compiled_side_bar_html_hash)
    WHERE compiled_side_bar_html_hash IS NOT NULL;

CREATE INDEX IF NOT EXISTS message_draft_wikitext_hash_idx
    ON message_draft (wikitext_hash);
CREATE INDEX IF NOT EXISTS message_draft_compiled_hash_idx
    ON message_draft (compiled_hash);

CREATE INDEX IF NOT EXISTS message_record_wikitext_hash_idx
    ON message_record (wikitext_hash);
CREATE INDEX IF NOT EXISTS message_record_compiled_hash_idx
    ON message_record (compiled_hash);

CREATE INDEX IF NOT EXISTS forum_post_revision_wikitext_hash_idx
    ON forum_post_revision (wikitext_hash);
CREATE INDEX IF NOT EXISTS forum_post_revision_compiled_html_hash_idx
    ON forum_post_revision (compiled_html_hash);

CREATE TABLE text_prune_state (
    id SMALLINT PRIMARY KEY CHECK (id = 0),
    resume_after BYTEA CHECK (resume_after IS NULL OR length(resume_after) = 16)
);

INSERT INTO text_prune_state (id, resume_after)
VALUES (0, NULL);
