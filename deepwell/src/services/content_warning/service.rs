use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user_content_warning_tag::{self, Entity as UserContentWarningTag};
use crate::services::ServiceContext;
use crate::types::UserContentWarningMode;
use sea_orm::sea_query::ArrayType;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, PaginatorTrait,
    QueryFilter, QueryOrder, Statement, Value,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

pub const MAX_CONTENT_WARNING_TAGS_PER_USER: usize = 256;
pub const MAX_CONTENT_WARNING_TAG_BYTES: usize = 256;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct UserContentWarningTagPreference {
    pub tag: String,
    pub mode: UserContentWarningMode,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct ContentWarningPageMatches {
    pub warned_tags: Vec<String>,
    pub hidden_tags: Vec<String>,
}

impl ContentWarningPageMatches {
    pub fn is_empty(&self) -> bool {
        self.warned_tags.is_empty() && self.hidden_tags.is_empty()
    }
}

pub fn normalize_content_warning_tag(input: &str) -> Result<String> {
    let tag = input.trim().to_ascii_lowercase();
    if tag.is_empty() {
        return Err(Error::new(
            "content-warning tag cannot be empty",
            ErrorType::BadRequest,
        )
        .into());
    }
    if tag.len() > MAX_CONTENT_WARNING_TAG_BYTES {
        return Err(Error::new(
            format!("content-warning tag exceeds {MAX_CONTENT_WARNING_TAG_BYTES} bytes"),
            ErrorType::BadRequest,
        )
        .into());
    }
    Ok(tag)
}

#[derive(Debug)]
pub struct ContentWarningPreferenceService;

impl ContentWarningPreferenceService {
    pub async fn list(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<UserContentWarningTagPreference>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to list content-warning preferences for user ID {user_id}"
                ),
                ErrorType::User,
            )
        };
        let rows = UserContentWarningTag::find()
            .filter(user_content_warning_tag::Column::UserId.eq(user_id))
            .order_by_asc(user_content_warning_tag::Column::Tag)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(rows.into_iter().map(preference_output).collect())
    }

    pub async fn set(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        tag: &str,
        mode: UserContentWarningMode,
    ) -> Result<UserContentWarningTagPreference> {
        let tag = normalize_content_warning_tag(tag)?;
        let make_error = || {
            Error::new(
                format!("failed to set content-warning preference for user ID {user_id}"),
                ErrorType::User,
            )
        };
        let count = UserContentWarningTag::find()
            .filter(user_content_warning_tag::Column::UserId.eq(user_id))
            .count(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let exists = UserContentWarningTag::find_by_id((user_id, tag.clone()))
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .is_some();
        if !exists && count >= MAX_CONTENT_WARNING_TAGS_PER_USER as u64 {
            return Err(Error::new(
                format!("users may save at most {MAX_CONTENT_WARNING_TAGS_PER_USER} content-warning tags"),
                ErrorType::BadRequest,
            )
            .into());
        }

        let statement = Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            "INSERT INTO user_content_warning_tag (user_id, tag, mode, created_at, updated_at) \
             VALUES ($1, $2, $3, NOW(), NOW()) \
             ON CONFLICT (user_id, tag) DO UPDATE SET mode = EXCLUDED.mode, updated_at = NOW() \
             RETURNING created_at, updated_at",
            [
                Value::from(user_id),
                Value::from(tag.clone()),
                Value::from(mode.as_str()),
            ],
        );
        #[derive(Debug, FromQueryResult)]
        struct PreferenceTimestamps {
            created_at: OffsetDateTime,
            updated_at: OffsetDateTime,
        }
        let timestamps = PreferenceTimestamps::find_by_statement(statement)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new(
                    "content-warning preference upsert returned no row",
                    ErrorType::User,
                )
            })?;
        Ok(UserContentWarningTagPreference {
            tag,
            mode,
            created_at: timestamps.created_at,
            updated_at: timestamps.updated_at,
        })
    }

    pub async fn remove(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        tag: &str,
    ) -> Result<bool> {
        let tag = normalize_content_warning_tag(tag)?;
        let result = UserContentWarningTag::delete_many()
            .filter(user_content_warning_tag::Column::UserId.eq(user_id))
            .filter(user_content_warning_tag::Column::Tag.eq(tag))
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to remove content-warning preference for user ID {user_id}"),
                    ErrorType::User,
                )
            })?;
        Ok(result.rows_affected > 0)
    }

    async fn preferences_map(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<BTreeMap<String, UserContentWarningMode>> {
        Ok(Self::list(ctx, user_id)
            .await?
            .into_iter()
            .map(|preference| (preference.tag, preference.mode))
            .collect())
    }

    pub async fn hidden_tags(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
    ) -> Result<BTreeSet<String>> {
        let Some(user_id) = user_id else {
            return Ok(BTreeSet::new());
        };
        Ok(Self::preferences_map(ctx, user_id)
            .await?
            .into_iter()
            .filter_map(|(tag, mode)| {
                (mode == UserContentWarningMode::Hide).then_some(tag)
            })
            .collect())
    }

    pub async fn page_matches(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        page_tags: &[String],
    ) -> Result<ContentWarningPageMatches> {
        let Some(user_id) = user_id else {
            return Ok(ContentWarningPageMatches::default());
        };
        let preferences = Self::preferences_map(ctx, user_id).await?;
        let mut matches = ContentWarningPageMatches::default();
        for tag in page_tags {
            let tag = tag.to_ascii_lowercase();
            match preferences.get(&tag) {
                Some(UserContentWarningMode::Warn)
                    if !matches.warned_tags.contains(&tag) =>
                {
                    matches.warned_tags.push(tag)
                }
                Some(UserContentWarningMode::Hide)
                    if !matches.hidden_tags.contains(&tag) =>
                {
                    matches.hidden_tags.push(tag)
                }
                _ => {}
            }
        }
        Ok(matches)
    }

    pub async fn hidden_page_ids(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        page_ids: &[i64],
    ) -> Result<BTreeSet<i64>> {
        let hidden_tags = Self::hidden_tags(ctx, user_id).await?;
        if hidden_tags.is_empty() || page_ids.is_empty() {
            return Ok(BTreeSet::new());
        }
        #[derive(Debug, FromQueryResult)]
        struct PageTagRow {
            page_id: i64,
            tags: Option<Vec<String>>,
        }
        let values = page_ids
            .iter()
            .copied()
            .map(Value::from)
            .collect::<Vec<_>>();
        let rows = PageTagRow::find_by_statement(Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            "SELECT page.page_id, revision.tags \
             FROM page JOIN page_revision revision \
               ON revision.revision_id = page.latest_revision_id \
             WHERE page.page_id = ANY($1::BIGINT[])",
            [Value::Array(ArrayType::BigInt, Some(Box::new(values)))],
        ))
        .all(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to match content-warning hidden pages",
                ErrorType::User,
            )
        })?;
        Ok(rows
            .into_iter()
            .filter(|row| {
                row.tags.as_ref().is_some_and(|tags| {
                    tags.iter()
                        .any(|tag| hidden_tags.contains(&tag.to_ascii_lowercase()))
                })
            })
            .map(|row| row.page_id)
            .collect())
    }

    pub async fn page_is_hidden(
        ctx: &ServiceContext<'_>,
        user_id: Option<i64>,
        page_id: i64,
    ) -> Result<bool> {
        Ok(Self::hidden_page_ids(ctx, user_id, &[page_id])
            .await?
            .contains(&page_id))
    }
}

fn preference_output(
    row: user_content_warning_tag::Model,
) -> UserContentWarningTagPreference {
    UserContentWarningTagPreference {
        tag: row.tag,
        mode: row.mode,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

#[cfg(test)]
mod tests;
