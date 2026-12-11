/*
 * services/forum_critique/mod.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

mod service;
mod structs;

pub use self::service::{
    DEFAULT_REQUIRED_GREENLIGHTS, ForumCritiqueService, MAX_REQUIRED_GREENLIGHTS,
    MIN_REQUIRED_GREENLIGHTS, compute_stage_after_greenlight_change,
    validate_draft_promotion, validate_greenlight_grant, validate_required_greenlights,
};
pub use self::structs::{
    AdvanceCritiqueToDraft, ForumCritiqueView, ForumGreenlightView, GrantForumGreenlight,
    RevokeForumGreenlight, SetForumCritiqueStage, UpsertForumCritiqueWorkflow,
};
