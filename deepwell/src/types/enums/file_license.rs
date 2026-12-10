/*
 * types/enums/file_license.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use crate::error::prelude::{Error, ErrorType, Result};
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use strum_macros::{Display, EnumIter, EnumString};

pub const MAXIMUM_FILE_LICENSE_NOTE_LENGTH: usize = 1000;

#[derive(
    EnumIter,
    Serialize,
    Deserialize,
    Debug,
    Copy,
    Clone,
    Hash,
    PartialEq,
    Eq,
    EnumString,
    Display,
)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum FileLicense {
    #[strum(serialize = "cc_by_sa_30", serialize = "cc-by-sa-3.0")]
    CcBySa30,
    #[strum(serialize = "cc_by_sa_40", serialize = "cc-by-sa-4.0")]
    CcBySa40,
    #[strum(serialize = "cc_by_30", serialize = "cc-by-3.0")]
    CcBy30,
    #[strum(serialize = "cc_by_40", serialize = "cc-by-4.0")]
    CcBy40,
    #[strum(serialize = "cc0", serialize = "cc-0")]
    Cc0,
    #[strum(serialize = "public_domain", serialize = "public-domain")]
    PublicDomain,
    #[strum(serialize = "fair_use", serialize = "fair-use")]
    FairUse,
    #[strum(serialize = "non_compliant", serialize = "non-compliant")]
    NonCompliant,
    Unknown,
    Other,
}

impl FileLicense {
    pub fn as_storage(self) -> &'static str {
        match self {
            Self::CcBySa30 => "cc_by_sa_30",
            Self::CcBySa40 => "cc_by_sa_40",
            Self::CcBy30 => "cc_by_30",
            Self::CcBy40 => "cc_by_40",
            Self::Cc0 => "cc0",
            Self::PublicDomain => "public_domain",
            Self::FairUse => "fair_use",
            Self::NonCompliant => "non_compliant",
            Self::Unknown => "unknown",
            Self::Other => "other",
        }
    }

    pub fn from_storage(raw: &str) -> Result<Self> {
        Self::from_str(raw.trim()).map_err(|_| {
            Error::new(
                format!("unknown file license value {raw:?}"),
                ErrorType::BadRequest,
            )
            .into()
        })
    }

    pub fn is_cc_by_sa_compatible(self) -> bool {
        matches!(
            self,
            Self::CcBySa30
                | Self::CcBySa40
                | Self::CcBy30
                | Self::CcBy40
                | Self::Cc0
                | Self::PublicDomain
        )
    }
}

pub fn normalize_file_license_note(note: Option<String>) -> Result<Option<String>> {
    let Some(note) = note else {
        return Ok(None);
    };
    let trimmed = note.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAXIMUM_FILE_LICENSE_NOTE_LENGTH {
        bail!(Error::new(
            format!(
                "file license note exceeds maximum length of {MAXIMUM_FILE_LICENSE_NOTE_LENGTH} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use strum::IntoEnumIterator;

    #[test]
    fn file_license_roundtrips_storage_and_serde() {
        for license in FileLicense::iter() {
            let stored = license.as_storage();
            assert_eq!(FileLicense::from_storage(stored).unwrap(), license);
            let json = serde_json::to_string(&license).unwrap();
            let parsed: FileLicense = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed, license);
        }
    }

    #[test]
    fn file_license_accepts_hyphenated_aliases() {
        assert_eq!(
            FileLicense::from_storage("cc-by-sa-3.0").unwrap(),
            FileLicense::CcBySa30
        );
        assert_eq!(
            FileLicense::from_storage("non-compliant").unwrap(),
            FileLicense::NonCompliant
        );
        assert!(FileLicense::from_storage("invalid-license").is_err());
    }

    #[test]
    fn file_license_compliance_classification() {
        assert!(FileLicense::CcBySa30.is_cc_by_sa_compatible());
        assert!(FileLicense::Cc0.is_cc_by_sa_compatible());
        assert!(FileLicense::PublicDomain.is_cc_by_sa_compatible());
        assert!(!FileLicense::NonCompliant.is_cc_by_sa_compatible());
        assert!(!FileLicense::Unknown.is_cc_by_sa_compatible());
        assert!(!FileLicense::FairUse.is_cc_by_sa_compatible());
    }

    #[test]
    fn normalize_file_license_note_trims_and_enforces_limit() {
        assert_eq!(normalize_file_license_note(None).unwrap(), None);
        assert_eq!(
            normalize_file_license_note(Some("   \n\t ".to_owned())).unwrap(),
            None
        );
        assert_eq!(
            normalize_file_license_note(Some("  Source: Wikimedia Commons  ".to_owned()))
                .unwrap(),
            Some("Source: Wikimedia Commons".to_owned())
        );
        let exact = "a".repeat(MAXIMUM_FILE_LICENSE_NOTE_LENGTH);
        assert_eq!(
            normalize_file_license_note(Some(exact.clone())).unwrap(),
            Some(exact)
        );
        let too_long = "a".repeat(MAXIMUM_FILE_LICENSE_NOTE_LENGTH + 1);
        assert!(normalize_file_license_note(Some(too_long)).is_err());
    }
}
