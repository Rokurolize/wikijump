CREATE TABLE wikidot_username_capture (
    capture_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    captured_wikidot_username TEXT NOT NULL,
    captured_wikidot_slug TEXT NOT NULL UNIQUE,
    captured_wikidot_user_id BIGINT,
    beneficiary_user_id BIGINT NOT NULL REFERENCES "user"(user_id) ON DELETE CASCADE,
    approved_by_user_id BIGINT NOT NULL REFERENCES "user"(user_id),
    reason TEXT NOT NULL DEFAULT ''
);

CREATE INDEX idx_wikidot_username_capture_beneficiary
    ON wikidot_username_capture (beneficiary_user_id);
