/*
 * services/settings_transfer/service/validation.rs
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

use super::SettingsTransferService;
use crate::error::prelude::{Error, ErrorType, Result};
use crate::services::settings_transfer::structs::{
    CATEGORY_BANS, CATEGORY_FORUM_STRUCTURE, CATEGORY_GENERAL, CATEGORY_MEMBERSHIP,
    CATEGORY_PAGE_CATEGORIES, CATEGORY_ROLES, SITE_SETTINGS_TRANSFER_FORMAT,
    SITE_SETTINGS_TRANSFER_VERSION, SUPPORTED_CATEGORIES, SiteSettingsDocument,
};
use crate::services::user::User as AccountUser;
use crate::services::{ServiceContext, UserService};
use crate::types::Reference;
use std::collections::BTreeSet;
use time::format_description::well_known::Rfc3339;

#[derive(Debug)]
pub(super) struct ImportFailure {
    pub(super) category: String,
    pub(super) field: Option<String>,
    pub(super) message: String,
}

impl ImportFailure {
    pub(super) fn new(
        category: impl Into<String>,
        field: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            category: category.into(),
            field: field.map(str::to_owned),
            message: message.into(),
        }
    }
}

impl SettingsTransferService {
    pub(super) fn resolve_categories(
        requested: Option<Vec<String>>,
    ) -> Result<Vec<String>> {
        let Some(requested) = requested else {
            return Ok(SUPPORTED_CATEGORIES
                .iter()
                .map(|value| (*value).to_string())
                .collect());
        };
        if requested.is_empty() {
            return Err(Error::new(
                "at least one settings category must be selected",
                ErrorType::BadRequest,
            )
            .into());
        }
        let mut seen = BTreeSet::new();
        let mut categories = Vec::new();
        for category in requested {
            let key = category.trim();
            if key.is_empty() {
                return Err(Error::new(
                    "settings category name cannot be empty",
                    ErrorType::BadRequest,
                )
                .into());
            }
            if !SUPPORTED_CATEGORIES.contains(&key) {
                return Err(Error::new(
                    format!("unsupported settings category '{key}'"),
                    ErrorType::BadRequest,
                )
                .into());
            }
            if seen.insert(key.to_string()) {
                categories.push(key.to_string());
            }
        }
        Ok(categories)
    }

    pub(super) fn resolve_import_categories(
        requested: Option<Vec<String>>,
        document: &SiteSettingsDocument,
    ) -> Result<Vec<String>> {
        let requested = Self::resolve_categories(requested)?;
        let mut categories = Vec::new();
        for category in requested {
            let present = match category.as_str() {
                CATEGORY_GENERAL => document.general.is_some(),
                CATEGORY_PAGE_CATEGORIES => document.page_categories.is_some(),
                CATEGORY_BANS => document.bans.is_some(),
                CATEGORY_ROLES => document.roles.is_some(),
                CATEGORY_FORUM_STRUCTURE => document.forum_structure.is_some(),
                CATEGORY_MEMBERSHIP => document.membership.is_some(),
                _ => false,
            };
            if present {
                categories.push(category);
            }
        }
        if categories.is_empty() {
            return Err(Error::new(
                "settings transfer document does not contain any selected category",
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(categories)
    }

    pub(super) fn parse_document(text: &str) -> Result<SiteSettingsDocument> {
        let document: SiteSettingsDocument = toml::from_str(text).map_err(|err| {
            Error::new(
                format!("invalid settings transfer TOML: {err}"),
                ErrorType::BadRequest,
            )
        })?;
        if document.format != SITE_SETTINGS_TRANSFER_FORMAT {
            return Err(Error::new(
                format!("unsupported settings transfer format '{}'", document.format),
                ErrorType::BadRequest,
            )
            .into());
        }
        if document.version != SITE_SETTINGS_TRANSFER_VERSION {
            return Err(Error::new(
                format!("unsupported settings transfer version {}", document.version),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(document)
    }

    pub(super) fn serialize_document(document: &SiteSettingsDocument) -> Result<String> {
        toml::to_string_pretty(document).map_err(|err| {
            Error::new(
                format!("failed to serialize settings transfer document: {err}"),
                ErrorType::Site,
            )
            .into()
        })
    }

    pub(super) async fn resolve_active_transfer_user(
        ctx: &ServiceContext<'_>,
        index: usize,
        field: &'static str,
        slug: &str,
        record_kind: &str,
    ) -> std::result::Result<AccountUser, ImportFailure> {
        let user = UserService::get(
            ctx,
            Reference::Slug(std::borrow::Cow::Borrowed(slug)),
        )
        .await
        .map_err(|err| {
            ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!("{record_kind} {index}: failed to resolve user '{slug}': {err}",),
            )
        })?;

        if user.user_id() == 0 {
            return Err(ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!(
                    "{record_kind} {index}: user '{slug}' is not a valid membership user",
                ),
            ));
        }
        let is_active = match &user {
            AccountUser::Wikijump(user) => user.deleted_at.is_none(),
            AccountUser::Wikidot(user) => !user.is_deleted,
        };
        if !is_active {
            return Err(ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!("{record_kind} {index}: user '{slug}' is not an active user"),
            ));
        }
        Ok(user)
    }

    pub(super) fn parse_optional_timestamp(
        value: Option<&String>,
        index: usize,
        field: &'static str,
        record_kind: &str,
    ) -> std::result::Result<Option<time::OffsetDateTime>, ImportFailure> {
        let Some(value) = value else {
            return Ok(None);
        };
        let value = value.trim();
        if value.is_empty() {
            return Err(ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!("{record_kind} {index}: {field} cannot be empty"),
            ));
        }
        time::OffsetDateTime::parse(value, &Rfc3339)
            .map(Some)
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some(field),
                    format!(
                        "{record_kind} {index}: {field} is not a valid RFC3339 timestamp: {err}",
                    ),
                )
            })
    }

    pub(super) fn theme_from_storage(
        kind: &str,
        builtin_id: Option<i64>,
        external_url: Option<&str>,
        custom_css: Option<&str>,
    ) -> Option<crate::services::settings::ThemeSetting> {
        let theme = match kind {
            "inherit" => crate::services::settings::ThemeSetting::Inherit,
            "built_in" => {
                crate::services::settings::ThemeSetting::BuiltIn { id: builtin_id? }
            }
            "external" => crate::services::settings::ThemeSetting::External {
                url: external_url?.to_owned(),
            },
            "custom" => crate::services::settings::ThemeSetting::Custom {
                css: custom_css?.to_owned(),
            },
            _ => return None,
        };
        if theme.validate().is_ok() {
            Some(theme)
        } else {
            None
        }
    }
}
