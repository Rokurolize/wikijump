INSERT INTO page_lock (page_id, user_id, lock_type, reason, from_wikidot)
SELECT p.page_id, -1, 'permission-only', 'System-generated page lock', false
FROM page p
WHERE p.deleted_at IS NULL
  AND EXISTS (SELECT 1 FROM known_user WHERE user_id = -1)
  AND p.slug IN (
    'nav:side',
    'nav:top',
    'search:site',
    'admin:manage',
    '_admin',
    'system:join',
    'system:members',
    'system:recent-changes',
    'system:page-tags',
    'system:list-all-pages',
    'forum:start'
  )
  AND NOT EXISTS (
    SELECT 1
    FROM page_lock pl
    WHERE pl.page_id = p.page_id
      AND pl.deleted_at IS NULL
      AND (pl.expires_at IS NULL OR pl.expires_at > now())
  );
