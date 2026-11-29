WITH ranked_live_filters AS (
    SELECT
        filter.filter_id,
        ROW_NUMBER() OVER (
            PARTITION BY
                COALESCE(filter.site_id, 0),
                CASE
                    WHEN left(filter.regex, 4) = '(?i)' THEN 'i:' || substr(filter.regex, 5)
                    ELSE 's:' || filter.regex
                END
            ORDER BY filter.filter_id ASC
        ) AS ordinal
    FROM filter
    WHERE filter.deleted_at IS NULL
)
UPDATE filter
SET deleted_at = NOW() + (ranked_live_filters.ordinal * INTERVAL '1 microsecond')
FROM ranked_live_filters
WHERE filter.filter_id = ranked_live_filters.filter_id
  AND ranked_live_filters.ordinal > 1;

CREATE UNIQUE INDEX filter_active_scope_regex_unique_idx
    ON filter (
        COALESCE(site_id, 0),
        (
            CASE
                WHEN left(regex, 4) = '(?i)' THEN 'i:' || substr(regex, 5)
                ELSE 's:' || regex
            END
        )
    )
    WHERE deleted_at IS NULL;
