CREATE INDEX IF NOT EXISTS page_parent_child_lookup_idx
    ON page_parent (child_page_id, created_at, parent_page_id);

CREATE INDEX IF NOT EXISTS wikidot_corpus_import_run_site_branch_idx
    ON wikidot_corpus_import_run (site_id, source_branch);
