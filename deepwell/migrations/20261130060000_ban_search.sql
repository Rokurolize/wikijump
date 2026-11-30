ALTER TABLE site
    ADD COLUMN ban_search_enabled BOOLEAN NOT NULL DEFAULT true;

UPDATE relation
SET metadata =
    (metadata - 'reason')
    || jsonb_build_object(
        'public_reason', COALESCE(metadata->>'public_reason', ''),
        'private_reason', COALESCE(metadata->>'private_reason', metadata->>'reason', '')
    )
WHERE relation_type IN ('ban', 'site-ban')
    AND metadata ? 'reason';
