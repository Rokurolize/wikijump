CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE INDEX user_roster_search_slug_idx
    ON "user" (slug text_pattern_ops);

CREATE INDEX wikidot_user_roster_search_slug_idx
    ON wikidot_user (slug text_pattern_ops)
    WHERE slug IS NOT NULL;

CREATE INDEX user_roster_search_name_trgm_idx
    ON "user" USING gin ((lower(normalize(name, nfkc))) gin_trgm_ops);

CREATE INDEX wikidot_user_roster_search_name_trgm_idx
    ON wikidot_user USING gin ((lower(normalize(name, nfkc))) gin_trgm_ops)
    WHERE name IS NOT NULL;

CREATE INDEX relation_site_member_search_current_idx
    ON relation (dest_id, from_id)
    WHERE relation_type IN ('member', 'site-member')
        AND dest_type = 'site'
        AND from_type = 'user'
        AND overwritten_at IS NULL
        AND deleted_at IS NULL;
