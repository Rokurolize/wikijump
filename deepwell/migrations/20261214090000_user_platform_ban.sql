ALTER TABLE "user"
    ADD COLUMN platform_banned_at TIMESTAMPTZ DEFAULT NULL,
    ADD COLUMN platform_ban_reason TEXT DEFAULT NULL,
    ADD COLUMN platform_banned_by BIGINT DEFAULT NULL REFERENCES known_user(user_id) ON DELETE SET NULL;

CREATE INDEX user_platform_banned_idx
    ON "user" (platform_banned_at)
    WHERE platform_banned_at IS NOT NULL;
