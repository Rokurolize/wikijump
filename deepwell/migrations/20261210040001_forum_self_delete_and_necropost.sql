ALTER TABLE site
    ADD COLUMN forum_allow_self_delete BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN forum_necropost_threshold_days INTEGER,
    ADD COLUMN forum_necropost_block BOOLEAN NOT NULL DEFAULT false;
