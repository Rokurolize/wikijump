ALTER TABLE site
    ADD COLUMN membership_minimum_age SMALLINT,
    ADD COLUMN membership_application_cooldown_days INTEGER,
    ADD COLUMN membership_application_instructions TEXT;
