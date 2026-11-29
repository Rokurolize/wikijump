ALTER TABLE "user"
    ADD COLUMN color_scheme TEXT NOT NULL DEFAULT 'system'
        CHECK (color_scheme IN ('system', 'light', 'dark')),
    ADD COLUMN font_preference TEXT NOT NULL DEFAULT 'default'
        CHECK (font_preference IN ('default', 'open-dyslexic'));
