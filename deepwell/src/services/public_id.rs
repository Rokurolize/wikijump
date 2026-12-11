/*
 * services/public_id.rs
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
use std::fmt;
use std::str::FromStr;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicIdEntity {
    EmailInvitation,
    MemberApplication,
    MembershipLink,
    Notification,
    PrivateMessage,
    SiteBackup,
    AccountDeletionRequest,
}

impl PublicIdEntity {
    pub const ALL: &'static [Self] = &[
        Self::EmailInvitation,
        Self::MemberApplication,
        Self::MembershipLink,
        Self::Notification,
        Self::PrivateMessage,
        Self::SiteBackup,
        Self::AccountDeletionRequest,
    ];

    pub fn table_name(self) -> &'static str {
        match self {
            Self::EmailInvitation => "email_invitation",
            Self::MemberApplication => "member_application",
            Self::MembershipLink => "membership_link",
            Self::Notification => "notification",
            Self::PrivateMessage => "private_message",
            Self::SiteBackup => "site_backup",
            Self::AccountDeletionRequest => "account_deletion_request",
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::EmailInvitation => "inv",
            Self::MemberApplication => "app",
            Self::MembershipLink => "mlk",
            Self::Notification => "ntf",
            Self::PrivateMessage => "msg",
            Self::SiteBackup => "bkp",
            Self::AccountDeletionRequest => "del",
        }
    }
}

/// External, non-sequential UUID identifier exposed to end users instead of
/// internal auto-incrementing database primary keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicId {
    pub entity: PublicIdEntity,
    pub uuid: Uuid,
}

impl Serialize for PublicId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for PublicId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        raw.parse().map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicIdParseError {
    MissingPrefix,
    UnknownPrefix(String),
    InvalidUuid(String),
    EntityMismatch {
        expected: PublicIdEntity,
        actual: PublicIdEntity,
    },
}

impl fmt::Display for PublicIdParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPrefix => {
                write!(f, "public id must use '<prefix>_<uuid>' format")
            }
            Self::UnknownPrefix(p) => write!(f, "unknown public id prefix '{p}'"),
            Self::InvalidUuid(u) => write!(f, "invalid UUID segment '{u}'"),
            Self::EntityMismatch { expected, actual } => {
                write!(
                    f,
                    "expected public id for {} but got {}",
                    expected.table_name(),
                    actual.table_name()
                )
            }
        }
    }
}

impl std::error::Error for PublicIdParseError {}

impl PublicId {
    pub fn generate(entity: PublicIdEntity) -> Self {
        Self {
            entity,
            uuid: Uuid::new_v4(),
        }
    }

    pub fn from_uuid(entity: PublicIdEntity, uuid: Uuid) -> Self {
        Self { entity, uuid }
    }

    pub fn parse_for(
        entity: PublicIdEntity,
        raw: &str,
    ) -> Result<Self, PublicIdParseError> {
        let parsed: Self = raw.parse()?;
        if parsed.entity != entity {
            return Err(PublicIdParseError::EntityMismatch {
                expected: entity,
                actual: parsed.entity,
            });
        }
        Ok(parsed)
    }
}

impl fmt::Display for PublicId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}_{}", self.entity.prefix(), self.uuid)
    }
}

impl FromStr for PublicId {
    type Err = PublicIdParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (prefix, uuid_part) =
            s.split_once('_').ok_or(PublicIdParseError::MissingPrefix)?;
        let entity = PublicIdEntity::ALL
            .iter()
            .copied()
            .find(|e| e.prefix() == prefix)
            .ok_or_else(|| PublicIdParseError::UnknownPrefix(prefix.to_owned()))?;
        let uuid = Uuid::parse_str(uuid_part)
            .map_err(|_| PublicIdParseError::InvalidUuid(uuid_part.to_owned()))?;
        Ok(Self { entity, uuid })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_and_roundtrips_all_policy_entities() {
        for &entity in PublicIdEntity::ALL {
            let id = PublicId::generate(entity);
            let encoded = id.to_string();
            assert!(encoded.starts_with(&format!("{}_", entity.prefix())));
            let decoded = PublicId::parse_for(entity, &encoded).expect("valid public id");
            assert_eq!(decoded, id);
        }
    }

    #[test]
    fn rejects_cross_entity_id_substitution() {
        let backup_id = PublicId::generate(PublicIdEntity::SiteBackup).to_string();
        let err =
            PublicId::parse_for(PublicIdEntity::PrivateMessage, &backup_id).unwrap_err();
        assert!(matches!(err, PublicIdParseError::EntityMismatch { .. }));
    }
}
