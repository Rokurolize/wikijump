-- Unverified email claims are non-exclusive. Only verified ownership reserves
-- an address, and ownership comparison uses the same NFKC-folded key as the
-- service-layer checks. Before narrowing the verified index, any legacy
-- NFKC-equivalent verified duplicates lose verification; their outstanding
-- emailed tokens are revoked because mailbox ownership is ambiguous.
WITH ranked_verified_users AS (
    SELECT
        "user".user_id,
        ROW_NUMBER() OVER (
            PARTITION BY lower(normalize("user".email, nfkc))
            ORDER BY "user".user_id ASC
        ) AS ordinal
    FROM "user"
    WHERE "user".user_type = 'regular'
      AND "user".deleted_at IS NULL
      AND "user".email <> ''
      AND "user".email_verified_at IS NOT NULL
), losing_verified_users AS (
    SELECT user_id
    FROM ranked_verified_users
    WHERE ordinal > 1
)
DELETE FROM email_token
WHERE user_id IN (SELECT user_id FROM losing_verified_users)
  AND consumed_at IS NULL;

WITH ranked_verified_users AS (
    SELECT
        "user".user_id,
        ROW_NUMBER() OVER (
            PARTITION BY lower(normalize("user".email, nfkc))
            ORDER BY "user".user_id ASC
        ) AS ordinal
    FROM "user"
    WHERE "user".user_type = 'regular'
      AND "user".deleted_at IS NULL
      AND "user".email <> ''
      AND "user".email_verified_at IS NOT NULL
), losing_verified_users AS (
    SELECT user_id
    FROM ranked_verified_users
    WHERE ordinal > 1
)
UPDATE "user"
SET email_verified_at = NULL
WHERE user_id IN (SELECT user_id FROM losing_verified_users);

DROP INDEX IF EXISTS user_email_active_unique_idx;
DROP INDEX IF EXISTS user_verified_email_active_unique_idx;

CREATE UNIQUE INDEX user_verified_email_active_unique_idx
    ON "user" (lower(normalize(email, nfkc)))
    WHERE user_type = 'regular'
      AND email_verified_at IS NOT NULL
      AND deleted_at IS NULL
      AND email <> '';
