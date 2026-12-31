/*
 * types/enums/forum_critique_stage.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumString};

#[derive(
    Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum ForumCritiqueStage {
    Idea,
    Greenlighted,
    Draft,
    Archived,
    Rejected,
}

impl ForumCritiqueStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idea => "idea",
            Self::Greenlighted => "greenlighted",
            Self::Draft => "draft",
            Self::Archived => "archived",
            Self::Rejected => "rejected",
        }
    }
}

#[test]
fn stage_spelling_matches_json_and_display() {
    for (stage, spelling) in [
        (ForumCritiqueStage::Idea, "idea"),
        (ForumCritiqueStage::Greenlighted, "greenlighted"),
        (ForumCritiqueStage::Draft, "draft"),
        (ForumCritiqueStage::Archived, "archived"),
        (ForumCritiqueStage::Rejected, "rejected"),
    ] {
        assert_eq!(stage.as_str(), spelling);
        assert_eq!(stage.to_string(), spelling);
        assert_eq!(
            serde_json::to_string(&stage).unwrap(),
            format!(r#""{spelling}""#),
        );
        assert_eq!(spelling.parse::<ForumCritiqueStage>().unwrap(), stage);
    }
}
