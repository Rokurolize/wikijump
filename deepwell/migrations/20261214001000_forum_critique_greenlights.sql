CREATE TABLE forum_critique_workflow (
    workflow_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    forum_category_id BIGINT REFERENCES forum_category(forum_category_id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    required_greenlights INTEGER NOT NULL DEFAULT 2,
    allow_self_greenlight BOOLEAN NOT NULL DEFAULT FALSE,
    auto_tag_on_greenlight TEXT,
    draft_forum_category_id BIGINT REFERENCES forum_category(forum_category_id) ON DELETE SET NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now()
);

CREATE INDEX forum_critique_workflow_site_category_idx
    ON forum_critique_workflow (site_id, forum_category_id);

CREATE TABLE forum_critique_entry (
    critique_entry_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    forum_thread_id BIGINT NOT NULL UNIQUE REFERENCES forum_thread(forum_thread_id) ON DELETE CASCADE,
    workflow_id BIGINT REFERENCES forum_critique_workflow(workflow_id) ON DELETE SET NULL,
    stage TEXT NOT NULL DEFAULT 'idea',
    draft_url TEXT,
    promoted_thread_id BIGINT REFERENCES forum_thread(forum_thread_id) ON DELETE SET NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now()
);

CREATE INDEX forum_critique_entry_site_stage_idx
    ON forum_critique_entry (site_id, stage, updated_at DESC);

CREATE TABLE forum_greenlight (
    greenlight_id BIGSERIAL PRIMARY KEY,
    site_id BIGINT NOT NULL REFERENCES site(site_id) ON DELETE CASCADE,
    forum_thread_id BIGINT NOT NULL REFERENCES forum_thread(forum_thread_id) ON DELETE CASCADE,
    reviewer_user_id BIGINT NOT NULL REFERENCES known_user(user_id),
    comment TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT now(),
    revoked_at TIMESTAMP WITH TIME ZONE,
    revoked_by BIGINT REFERENCES known_user(user_id)
);

CREATE INDEX forum_greenlight_thread_active_idx
    ON forum_greenlight (forum_thread_id, revoked_at);
