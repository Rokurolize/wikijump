/*
 * types/enums/page_visibility_policy.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use sea_orm::DeriveValueType;
use serde::{Deserialize, Serialize};
use strum_macros::{Display, EnumIter, EnumString};

#[derive(
    Default,
    EnumIter,
    Serialize,
    Deserialize,
    Debug,
    Copy,
    Clone,
    Hash,
    PartialEq,
    Eq,
    DeriveValueType,
    EnumString,
    Display,
)]
#[sea_orm(value_type = "String")]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab_case", ascii_case_insensitive)]
pub enum PageVisibilityPolicy {
    #[default]
    Default,
    MembersOnly,
    AuthorOrStaff,
    StaffOnly,
    Unlisted,
}

#[cfg(test)]
mod tests {
    use super::PageVisibilityPolicy;
    use sea_orm::{Value, sea_query::ValueType};

    #[test]
    fn visibility_policy_round_trips_json_and_db() {
        for (policy, canonical) in [
            (PageVisibilityPolicy::Default, "default"),
            (PageVisibilityPolicy::MembersOnly, "members-only"),
            (PageVisibilityPolicy::AuthorOrStaff, "author-or-staff"),
            (PageVisibilityPolicy::StaffOnly, "staff-only"),
            (PageVisibilityPolicy::Unlisted, "unlisted"),
        ] {
            let json = serde_json::to_string(&policy).expect("serialize policy");
            assert_eq!(json, format!(r#""{canonical}""#));
            assert_eq!(
                serde_json::from_str::<PageVisibilityPolicy>(&json)
                    .expect("deserialize policy"),
                policy,
            );
            let db_val: Value = policy.into();
            assert_eq!(db_val, Value::String(Some(canonical.to_owned())));
            assert_eq!(
                <PageVisibilityPolicy as ValueType>::try_from(db_val)
                    .expect("round-trip db value"),
                policy,
            );
        }
    }
}
