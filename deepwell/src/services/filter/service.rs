/*
 * services/filter/service.rs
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

use super::matcher::{FilterMatcher, FilterSummary, normalize_substring_text};
use super::structs::{CreateFilter, FilterClass, FilterType, UpdateFilter};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::filter::{self, Entity as Filter, Model as FilterModel};
use crate::services::ServiceContext;
use crate::types::{FilterMatchKind, FilterSeverity, Maybe};
use crate::utils::now;
use pastey::paste;
use regex::{RegexBuilder, RegexSet, escape};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};

pub const FILTER_REGEX_MAX_BYTES: usize = 4096;
pub const FILTER_REGEX_COMPILED_SIZE_LIMIT: usize = 1024 * 1024;

#[derive(Debug)]
pub struct FilterService;

impl FilterService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
        CreateFilter {
            affects_user,
            affects_email,
            affects_page,
            affects_file,
            affects_forum,
            affects_message,
            match_kind,
            severity,
            public_reason,
            case_sensitive,
            regex,
            description,
        }: CreateFilter,
    ) -> Result<FilterModel> {
        let txn = ctx.transaction();
        let regex =
            Self::validate_and_normalize_pattern(&regex, case_sensitive, match_kind)?;
        let public_reason =
            Self::validate_public_reason(public_reason, match_kind, severity)?;

        info!("Creating filter with regex '{regex}' because '{description}'");

        let regex_for_error = regex.clone();
        let make_error = || {
            Error::new(
                format!(
                    "failed to create filter with base regex pattern '{}': user {}, email {}, page {}, file {}, forum {}, message {}, match kind {}, severity {}, case sensitive {}",
                    regex_for_error,
                    affects_user,
                    affects_email,
                    affects_page,
                    affects_file,
                    affects_forum,
                    affects_message,
                    match_kind,
                    severity,
                    case_sensitive,
                ),
                ErrorType::Filter,
            )
        };

        Self::check_conflicts(ctx, site_id, match_kind, &regex, None, "create")
            .await
            .or_raise(make_error)?;

        let model = filter::ActiveModel {
            site_id: Set(site_id),
            affects_user: Set(affects_user),
            affects_email: Set(affects_email),
            affects_page: Set(affects_page),
            affects_file: Set(affects_file),
            affects_forum: Set(affects_forum),
            affects_message: Set(affects_message),
            match_kind: Set(match_kind),
            severity: Set(severity),
            public_reason: Set(public_reason),
            regex: Set(regex),
            description: Set(description),
            ..Default::default()
        };
        match model.insert(txn).await {
            Ok(filter) => Ok(filter),
            Err(error) if is_filter_active_unique_violation(&error) => {
                Err(Error::new("filter already exists", ErrorType::FilterExists).into())
            }
            Err(error) => Err(error).or_raise(make_error),
        }
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        filter_id: i64,
        input: UpdateFilter,
    ) -> Result<FilterModel> {
        let txn = ctx.transaction();
        let current = Self::get(ctx, filter_id).await?;
        let make_error = || {
            Error::new(
                format!("failed to update filter ID {}", filter_id),
                ErrorType::Filter,
            )
        };

        let affects_user = input.affects_user.clone().into_active_value();
        let affects_email = input.affects_email.clone().into_active_value();
        let affects_page = input.affects_page.clone().into_active_value();
        let affects_file = input.affects_file.clone().into_active_value();
        let affects_forum = input.affects_forum.clone().into_active_value();
        let affects_message = input.affects_message.clone().into_active_value();
        let description = input.description.clone().into_active_value();
        let match_kind = match input.match_kind.clone() {
            Maybe::Set(value) => value,
            Maybe::Unset => current.match_kind,
        };
        let severity = match input.severity.clone() {
            Maybe::Set(value) => value,
            Maybe::Unset => current.severity,
        };
        let public_reason = match input.public_reason.clone() {
            Maybe::Set(value) => value,
            Maybe::Unset => current.public_reason.clone(),
        };
        let public_reason =
            Self::validate_public_reason(public_reason, match_kind, severity)?;

        let current_case_sensitive = !current.regex.starts_with("(?i)");
        let case_sensitive = match input.case_sensitive {
            Maybe::Set(value) => value,
            Maybe::Unset => current_case_sensitive,
        };
        let base_regex = match input.regex {
            Maybe::Set(value) => value,
            Maybe::Unset => current
                .regex
                .strip_prefix("(?i)")
                .unwrap_or(&current.regex)
                .to_owned(),
        };
        let regex = Self::validate_and_normalize_pattern(
            &base_regex,
            case_sensitive,
            match_kind,
        )?;
        if regex != current.regex || match_kind != current.match_kind {
            Self::check_conflicts(
                ctx,
                current.site_id,
                match_kind,
                &regex,
                Some(filter_id),
                "update",
            )
            .await
            .or_raise(make_error)?;
        }

        let model = filter::ActiveModel {
            filter_id: Set(filter_id),
            affects_user,
            affects_email,
            affects_page,
            affects_file,
            affects_forum,
            affects_message,
            match_kind: Set(match_kind),
            severity: Set(severity),
            public_reason: Set(public_reason),
            regex: Set(regex),
            description,
            updated_at: Set(Some(now())),
            ..Default::default()
        };
        match model.update(txn).await {
            Ok(filter) => Ok(filter),
            Err(error) if is_filter_active_unique_violation(&error) => {
                Err(Error::new("filter already exists", ErrorType::FilterExists).into())
            }
            Err(error) => Err(error).or_raise(make_error),
        }
    }

    pub async fn delete(ctx: &ServiceContext<'_>, filter_id: i64) -> Result<FilterModel> {
        info!("Deleting filter with ID {filter_id}");
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to delete filter ID {}", filter_id),
                ErrorType::Filter,
            )
        };

        let filter = Self::get(ctx, filter_id).await.or_raise(make_error)?;

        if filter.deleted_at.is_some() {
            error!("Attempting to remove already-deleted filter");
            bail!(Error::new(
                format!("cannot delete filter ID {}, is already deleted", filter_id),
                ErrorType::FilterNotFound,
            ));
        }

        let model = filter::ActiveModel {
            filter_id: Set(filter_id),
            deleted_at: Set(Some(now())),
            ..Default::default()
        };
        let filter = model.update(txn).await.or_raise(make_error)?;
        Ok(filter)
    }

    pub async fn restore(
        ctx: &ServiceContext<'_>,
        filter_id: i64,
    ) -> Result<FilterModel> {
        let txn = ctx.transaction();

        info!("Undeleting filter with ID {filter_id}");

        let make_error = || {
            Error::new(
                format!("failed to restore (undelete) filter ID {}", filter_id),
                ErrorType::Filter,
            )
        };

        let filter = Self::get(ctx, filter_id).await?;
        if filter.deleted_at.is_none() {
            error!("Attempting to un-delete extant filter");
            bail!(Error::new(
                format!(
                    "cannot restore (undelete) filter ID {} that isn't deleted",
                    filter_id,
                ),
                ErrorType::FilterNotDeleted
            ));
        }

        Self::check_conflicts(
            ctx,
            filter.site_id,
            filter.match_kind,
            &filter.regex,
            Some(filter_id),
            "restore",
        )
        .await
        .or_raise(make_error)?;

        let model = filter::ActiveModel {
            filter_id: Set(filter_id),
            deleted_at: Set(None),
            ..Default::default()
        };
        match model.update(txn).await {
            Ok(filter) => Ok(filter),
            Err(error) if is_filter_active_unique_violation(&error) => {
                Err(Error::new("filter already exists", ErrorType::FilterExists).into())
            }
            Err(error) => Err(error).or_raise(make_error),
        }
    }

    #[inline]
    pub async fn get(ctx: &ServiceContext<'_>, filter_id: i64) -> Result<FilterModel> {
        find_or_error!(Self::get_optional(ctx, filter_id), "filter", Filter)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        filter_id: i64,
    ) -> Result<Option<FilterModel>> {
        let make_error = || {
            Error::new(
                format!("failed to get filter ID {}", filter_id),
                ErrorType::Filter,
            )
        };

        let txn = ctx.transaction();
        let filter = Filter::find_by_id(filter_id)
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(filter)
    }

    pub async fn get_all(
        ctx: &ServiceContext<'_>,
        filter_class: FilterClass,
        filter_type: Option<FilterType>,
        deleted: Option<bool>,
    ) -> Result<Vec<FilterModel>> {
        let txn = ctx.transaction();

        let make_error = || {
            let mut message = format!("failed to get all {} ", filter_class.name());

            match deleted {
                Some(true) => message.push_str("deleted "),
                Some(false) => message.push_str("extant "),
                None => (),
            }

            message.push_str("filters ");

            if let Some(filter_type) = filter_type {
                str_write!(&mut message, "of type {:?} ", filter_type);
            }

            match filter_class {
                FilterClass::Platform => message.push_str("on the platform"),
                FilterClass::Site(site_id) => {
                    str_write!(&mut message, "on site ID {}", site_id)
                }
                FilterClass::PlatformAndSite(site_id) => {
                    str_write!(&mut message, "on the platform and on site ID {}", site_id)
                }
            }

            Error::new(message, ErrorType::Filter)
        };

        let filter_condition =
            filter_type.map(|filter_type| filter_type.into_column().eq(true));

        let deleted_condition = match deleted {
            Some(true) => Some(filter::Column::DeletedAt.is_not_null()),
            Some(false) => Some(filter::Column::DeletedAt.is_null()),
            None => None,
        };

        let filters = Filter::find()
            .filter(
                Condition::all()
                    .add(filter_class.to_condition())
                    .add_option(filter_condition)
                    .add_option(deleted_condition),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(filters)
    }

    pub async fn list_page(
        ctx: &ServiceContext<'_>,
        filter_class: FilterClass,
        filter_type: Option<FilterType>,
        deleted: Option<bool>,
        cursor: Option<i64>,
        limit: u64,
    ) -> Result<(Vec<FilterModel>, Option<i64>)> {
        let txn = ctx.transaction();
        let filter_condition =
            filter_type.map(|filter_type| filter_type.into_column().eq(true));
        let deleted_condition = match deleted {
            Some(true) => Some(filter::Column::DeletedAt.is_not_null()),
            Some(false) => Some(filter::Column::DeletedAt.is_null()),
            None => None,
        };
        let cursor_condition = cursor.map(|cursor| filter::Column::FilterId.lt(cursor));

        let mut filters = Filter::find()
            .filter(
                Condition::all()
                    .add(filter_class.to_condition())
                    .add_option(filter_condition)
                    .add_option(deleted_condition)
                    .add_option(cursor_condition),
            )
            .order_by_desc(filter::Column::FilterId)
            .limit(limit.saturating_add(1))
            .all(txn)
            .await
            .or_raise(|| Error::new("failed to list filters", ErrorType::Filter))?;

        let next_cursor = if filters.len() as u64 > limit {
            filters.pop();
            filters.last().map(|filter| filter.filter_id)
        } else {
            None
        };
        Ok((filters, next_cursor))
    }

    pub async fn get_matcher(
        ctx: &ServiceContext<'_>,
        filter_class: FilterClass,
        filter_type: FilterType,
    ) -> Result<FilterMatcher> {
        let make_error = || Error::new("failed to get filter matcher", ErrorType::Filter);

        let filters = Self::get_all(ctx, filter_class, Some(filter_type), Some(false))
            .await
            .or_raise(make_error)?;

        let mut regexes = Vec::new();
        let mut regex_filters = Vec::new();
        let mut literal_filters = Vec::new();

        for FilterModel {
            filter_id,
            site_id,
            match_kind,
            severity,
            public_reason,
            regex,
            description,
            ..
        } in filters
        {
            let summary = FilterSummary {
                filter_id,
                site_id,
                match_kind,
                severity,
                public_reason,
                regex: str!(regex.as_str()),
                description,
            };
            match match_kind {
                FilterMatchKind::Regex => {
                    regexes.push(regex);
                    regex_filters.push(summary);
                }
                FilterMatchKind::Substring => literal_filters.push(summary),
            }
        }

        let regex_set = RegexSet::new(regexes).or_raise(|| {
            Error::new(
                "invalid regular expression found in database",
                ErrorType::Filter,
            )
        })?;

        Ok(FilterMatcher::new(
            regex_set,
            regex_filters,
            literal_filters,
        ))
    }

    pub fn validate_and_normalize_pattern(
        pattern: &str,
        case_sensitive: bool,
        match_kind: FilterMatchKind,
    ) -> Result<String> {
        if pattern.is_empty() {
            bail!(Error::new(
                "filter pattern cannot be empty",
                ErrorType::FilterRegexInvalid {
                    regex: str!(pattern)
                },
            ));
        }
        if pattern.len() > FILTER_REGEX_MAX_BYTES {
            bail!(Error::new(
                format!("filter pattern exceeds {} bytes", FILTER_REGEX_MAX_BYTES,),
                ErrorType::FilterRegexInvalid {
                    regex: str!(pattern)
                },
            ));
        }

        if match_kind == FilterMatchKind::Substring {
            let normalized = normalize_substring_text(pattern);
            if normalized.len() > FILTER_REGEX_MAX_BYTES {
                bail!(Error::new(
                    format!("filter pattern exceeds {} bytes", FILTER_REGEX_MAX_BYTES,),
                    ErrorType::FilterRegexInvalid {
                        regex: str!(pattern)
                    },
                ));
            }
            let escaped = escape(&normalized);
            let _ = RegexBuilder::new(&escaped)
                .size_limit(FILTER_REGEX_COMPILED_SIZE_LIMIT)
                .build()
                .or_raise(|| {
                    Error::new(
                        "failed to compile literal filter pattern",
                        ErrorType::FilterRegexInvalid {
                            regex: str!(pattern),
                        },
                    )
                })?;
            return Ok(normalized);
        }

        if pattern.trim().is_empty() {
            bail!(Error::new(
                "filter regex cannot be empty",
                ErrorType::FilterRegexInvalid {
                    regex: str!(pattern)
                },
            ));
        }

        let mut effective = pattern.to_owned();
        if !case_sensitive {
            effective = str!(effective.trim_start_matches("(?i)"));
            if effective.trim().is_empty() {
                bail!(Error::new(
                    "filter regex cannot be empty",
                    ErrorType::FilterRegexInvalid {
                        regex: str!(pattern)
                    },
                ));
            }
            effective.insert_str(0, "(?i)");
        }

        let _ = RegexBuilder::new(&effective)
            .size_limit(FILTER_REGEX_COMPILED_SIZE_LIMIT)
            .build()
            .or_raise(|| {
                Error::new(
                    format!("failed to compile filter regex pattern '{}'", effective),
                    ErrorType::FilterRegexInvalid {
                        regex: str!(effective),
                    },
                )
            })?;

        Ok(effective)
    }

    fn validate_public_reason(
        public_reason: Option<String>,
        match_kind: FilterMatchKind,
        severity: FilterSeverity,
    ) -> Result<Option<String>> {
        let normalized = public_reason.and_then(|reason| {
            let reason = reason.trim().to_owned();
            (!reason.is_empty()).then_some(reason)
        });
        if match_kind == FilterMatchKind::Substring
            && severity == FilterSeverity::Block
            && normalized.is_none()
        {
            bail!(Error::new(
                "literal block filters require a public reason",
                ErrorType::Filter,
            ));
        }
        Ok(normalized)
    }

    async fn check_conflicts(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
        match_kind: FilterMatchKind,
        regex: &str,
        exclude_filter_id: Option<i64>,
        action: &str,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed conflict check for filter '{}' for {:?}, cannot {}",
                    regex, site_id, action,
                ),
                ErrorType::Filter,
            )
        };

        let txn = ctx.transaction();
        let result = Filter::find()
            .filter(
                Condition::all()
                    .add(filter::Column::SiteId.eq(site_id))
                    .add(filter::Column::MatchKind.eq(match_kind))
                    .add(filter::Column::Regex.eq(regex))
                    .add(filter::Column::DeletedAt.is_null())
                    .add_option(
                        exclude_filter_id
                            .map(|filter_id| filter::Column::FilterId.ne(filter_id)),
                    ),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        match result {
            None => Ok(()),
            Some(_) => {
                error!(
                    "Filter '{}' for {:?} already exists, cannot {}",
                    regex, site_id, action,
                );
                bail!(Error::new(
                    format!(
                        "cannot {}, filter '{}' for {:?} already exists",
                        action, regex, site_id,
                    ),
                    ErrorType::FilterExists,
                ));
            }
        }
    }
}

fn is_filter_active_unique_violation(error: &sea_orm::DbErr) -> bool {
    error
        .to_string()
        .contains("filter_active_scope_pattern_unique_idx")
}

#[cfg(test)]
mod tests;
