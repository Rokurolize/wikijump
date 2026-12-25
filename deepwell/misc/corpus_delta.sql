            SELECT
                e.event_id,
                e.site_id,
                s.slug AS site_slug,
                e.entity_kind,
                e.external_id,
                e.content_hash,
                p.page_id,
                p.slug,
                p.latest_revision_id,
                pr.revision_number::bigint AS revision_number,
                pr.title,
                t.contents AS wikitext
            FROM wikidot_bridge_event e
            JOIN site s ON s.site_id = e.site_id
            LEFT JOIN page_revision changed
                ON e.entity_kind = 'page_revision'
               AND changed.site_id = e.site_id
               AND changed.revision_id = substring(e.external_id FROM '^rev:([0-9]+)$')::bigint
            LEFT JOIN page p
                ON p.site_id = e.site_id
               AND p.page_id = CASE e.entity_kind
                   WHEN 'page' THEN substring(e.external_id FROM '^page:([0-9]+)$')::bigint
                   WHEN 'page_revision' THEN changed.page_id
               END
            LEFT JOIN page_revision pr
                ON pr.revision_id = p.latest_revision_id
               AND pr.page_id = p.page_id
            LEFT JOIN text t
                ON t.hash = pr.wikitext_hash
            WHERE e.event_id > $1
              AND e.status = 'applied'
              AND ($2::BIGINT IS NULL OR e.site_id = $2)
            ORDER BY e.event_id ASC
            LIMIT $3
