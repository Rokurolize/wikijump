ALTER TABLE "user"
    ADD COLUMN notification_display_mode TEXT NOT NULL DEFAULT 'standard'
    CHECK (notification_display_mode IN ('standard', 'subtle', 'badge-only', 'muted'));
