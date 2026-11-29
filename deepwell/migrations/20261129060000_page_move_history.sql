CREATE TABLE page_move_history (
    page_move_history_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id),
    page_id BIGINT NOT NULL REFERENCES page(page_id),
    revision_id BIGINT NOT NULL REFERENCES page_revision(revision_id),
    moved_by_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    moved_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    from_category_id BIGINT NOT NULL REFERENCES page_category(category_id),
    from_slug TEXT NOT NULL,
    to_category_id BIGINT NOT NULL REFERENCES page_category(category_id),
    to_slug TEXT NOT NULL,

    CHECK (length(from_slug) > 0),
    CHECK (length(to_slug) > 0),
    CHECK (from_category_id != to_category_id OR from_slug != to_slug)
);

CREATE INDEX page_move_history_location_idx
    ON page_move_history (site_id, from_category_id, from_slug, moved_at DESC, page_move_history_id DESC);

CREATE INDEX page_move_history_page_idx
    ON page_move_history (page_id, moved_at DESC, page_move_history_id DESC);
