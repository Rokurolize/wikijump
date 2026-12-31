/*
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

use super::{DeletePageMetaTag, PageMetaTag, SetPageMetaTag};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_meta_tag::{self, Entity as PageMetaTagTable};
use crate::services::ServiceContext;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use std::collections::BTreeSet;

const MAX_META_TAGS_PER_SCOPE: usize = 128;
const META_TAG_QUERY_LIMIT: u64 = MAX_META_TAGS_PER_SCOPE as u64 + 1;
const MAX_META_TAG_NAME_CHARS: usize = 255;
const MAX_META_TAG_CONTENT_CHARS: usize = 4096;

pub const DEFAULT_VIEWPORT_META_NAME: &str = "viewport";
pub const DEFAULT_VIEWPORT_META_CONTENT: &str = "width=device-width, initial-scale=1.0";

#[derive(Debug)]
pub struct PageMetaTagService;

impl PageMetaTagService {
    /// Ensures the default `<meta name="viewport" content="width=device-width, initial-scale=1.0"/>`
    /// tag is present unless explicitly overridden by a site-wide or page-level
    /// `viewport` tag.
    pub fn with_default_viewport(mut tags: Vec<PageMetaTag>) -> Vec<PageMetaTag> {
        let has_viewport = tags
            .iter()
            .any(|tag| tag.name.eq_ignore_ascii_case(DEFAULT_VIEWPORT_META_NAME));
        if !has_viewport {
            tags.insert(
                0,
                PageMetaTag {
                    name: DEFAULT_VIEWPORT_META_NAME.to_owned(),
                    content: DEFAULT_VIEWPORT_META_CONTENT.to_owned(),
                    all_pages: true,
                },
            );
        }
        tags
    }

    pub async fn site_tags(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<PageMetaTag>> {
        let rows = Self::scope_rows(ctx, site_id, None).await?;
        let tags = rows
            .into_iter()
            .map(|model| PageMetaTag {
                name: model.name,
                content: model.content,
                all_pages: true,
            })
            .collect();
        Ok(Self::with_default_viewport(tags))
    }

    pub async fn set_site_tag(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        name: String,
        content: String,
    ) -> Result<()> {
        Self::set(
            ctx,
            SetPageMetaTag {
                site_id,
                page_id: 0,
                name,
                content,
                all_pages: true,
            },
        )
        .await
    }

    pub async fn delete_site_tag(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        name: String,
    ) -> Result<()> {
        Self::delete(
            ctx,
            DeletePageMetaTag {
                site_id,
                page_id: 0,
                name,
                all_pages: true,
            },
        )
        .await
    }

    pub async fn effective(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<Vec<PageMetaTag>> {
        let rows = PageMetaTagTable::find()
            .filter(
                Condition::any()
                    .add(Self::scope_filter(site_id, None))
                    .add(Self::scope_filter(site_id, Some(page_id))),
            )
            .order_by_asc(page_meta_tag::Column::Name)
            .order_by_asc(page_meta_tag::Column::PageMetaTagId)
            .limit(2 * META_TAG_QUERY_LIMIT)
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        let (site_tags, page_tags): (Vec<_>, Vec<_>) =
            rows.into_iter().partition(|model| model.all_pages);
        Self::check_scope_bound(&site_tags)?;
        Self::check_scope_bound(&page_tags)?;
        let page_names = page_tags
            .iter()
            .map(|model| model.name.clone())
            .collect::<BTreeSet<_>>();

        let effective = site_tags
            .into_iter()
            .filter(|model| !page_names.contains(&model.name))
            .chain(page_tags)
            .map(|model| PageMetaTag {
                name: model.name,
                content: model.content,
                all_pages: model.all_pages,
            })
            .collect();
        Ok(Self::with_default_viewport(effective))
    }

    /// Store one (name, content) pair in a scope. Meta tags are
    /// multi-valued: a scope may hold several rows with the same name and
    /// different content (for example repeated `og:locale:alternate`
    /// values in a page head), so storing a pair never overwrites a
    /// different value held under the same name. Storing a pair that is
    /// already present is a no-op, which keeps re-imports idempotent.
    pub async fn set(ctx: &ServiceContext<'_>, input: SetPageMetaTag) -> Result<()> {
        Self::validate_name(&input.name)?;
        Self::validate_content(&input.content)?;

        let page_id = (!input.all_pages).then_some(input.page_id);
        let existing = PageMetaTagTable::find()
            .filter(Self::scope_filter(input.site_id, page_id))
            .filter(page_meta_tag::Column::Name.eq(input.name.clone()))
            .filter(page_meta_tag::Column::Content.eq(input.content.clone()))
            .one(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

        if existing.is_some() {
            return Ok(());
        }

        let count = PageMetaTagTable::find()
            .filter(Self::scope_filter(input.site_id, page_id))
            .count(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;
        if count >= MAX_META_TAGS_PER_SCOPE as u64 {
            return Err(Error::new(
                "metadata tag scope reached its safe bound",
                ErrorType::Page,
            )
            .into());
        }

        page_meta_tag::ActiveModel {
            site_id: Set(input.site_id),
            page_id: Set(page_id),
            name: Set(input.name),
            content: Set(input.content),
            all_pages: Set(input.all_pages),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(Self::make_error)?;

        ctx.defer_public_content_cache_invalidate_site(input.site_id)
            .or_raise(Self::make_error)
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        input: DeletePageMetaTag,
    ) -> Result<()> {
        Self::validate_name(&input.name)?;
        let page_id = (!input.all_pages).then_some(input.page_id);
        let deleted = PageMetaTagTable::delete_many()
            .filter(Self::scope_filter(input.site_id, page_id))
            .filter(page_meta_tag::Column::Name.eq(input.name))
            .exec(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

        if deleted.rows_affected > 0 {
            ctx.defer_public_content_cache_invalidate_site(input.site_id)
                .or_raise(Self::make_error)?;
        }
        Ok(())
    }

    /// Remove one exact (name, content) pair from a scope, leaving any
    /// other values stored under the same name in place. Replace-style
    /// imports use this to converge a scope to an authoritative pair set
    /// without churning pairs that remain in the set.
    pub async fn delete_pair(
        ctx: &ServiceContext<'_>,
        input: SetPageMetaTag,
    ) -> Result<()> {
        Self::validate_name(&input.name)?;
        Self::validate_content(&input.content)?;
        let page_id = (!input.all_pages).then_some(input.page_id);
        let deleted = PageMetaTagTable::delete_many()
            .filter(Self::scope_filter(input.site_id, page_id))
            .filter(page_meta_tag::Column::Name.eq(input.name))
            .filter(page_meta_tag::Column::Content.eq(input.content))
            .exec(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

        if deleted.rows_affected > 0 {
            ctx.defer_public_content_cache_invalidate_site(input.site_id)
                .or_raise(Self::make_error)?;
        }
        Ok(())
    }

    async fn scope_rows(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: Option<i64>,
    ) -> Result<Vec<page_meta_tag::Model>> {
        let rows = PageMetaTagTable::find()
            .filter(Self::scope_filter(site_id, page_id))
            .order_by_asc(page_meta_tag::Column::Name)
            .order_by_asc(page_meta_tag::Column::PageMetaTagId)
            .limit(META_TAG_QUERY_LIMIT)
            .all(ctx.transaction())
            .await
            .or_raise(Self::make_error)?;

        Self::check_scope_bound(&rows)?;
        Ok(rows)
    }

    fn check_scope_bound(rows: &[page_meta_tag::Model]) -> Result<()> {
        if rows.len() > MAX_META_TAGS_PER_SCOPE {
            return Err(Error::new(
                "metadata tag scope exceeded its safe bound",
                ErrorType::Page,
            )
            .into());
        }
        Ok(())
    }

    fn scope_filter(site_id: i64, page_id: Option<i64>) -> Condition {
        let condition = Condition::all().add(page_meta_tag::Column::SiteId.eq(site_id));
        match page_id {
            Some(page_id) => condition
                .add(page_meta_tag::Column::AllPages.eq(false))
                .add(page_meta_tag::Column::PageId.eq(page_id)),
            None => condition
                .add(page_meta_tag::Column::AllPages.eq(true))
                .add(page_meta_tag::Column::PageId.is_null()),
        }
    }

    fn validate_name(name: &str) -> Result<()> {
        let mut chars = name.chars();
        let valid = name.chars().count() <= MAX_META_TAG_NAME_CHARS
            && chars
                .next()
                .is_some_and(|character| character.is_ascii_alphabetic())
            && chars.all(|character| {
                character.is_ascii_alphanumeric()
                    || matches!(character, '-' | '_' | '.' | ':')
            });
        if !valid {
            return Err(
                Error::new("invalid metadata tag name", ErrorType::BadRequest).into(),
            );
        }
        Ok(())
    }

    fn validate_content(content: &str) -> Result<()> {
        let valid = !content.trim().is_empty()
            && content.chars().count() <= MAX_META_TAG_CONTENT_CHARS
            && content.chars().all(|character| !character.is_control());
        if !valid {
            return Err(Error::new(
                "invalid metadata tag content",
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(())
    }

    fn make_error() -> Error {
        Error::new("failed to access metadata tags", ErrorType::Page)
    }
}

#[cfg(test)]
mod write_tests;

#[cfg(test)]
mod tests {
    use super::{MAX_META_TAGS_PER_SCOPE, PageMetaTagService};
    use crate::error::ErrorType;
    use crate::models::page_meta_tag::Model;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{DatabaseBackend, DbErr, MockDatabase, TransactionTrait};

    #[test]
    fn metadata_names_accept_standard_and_namespaced_tokens() {
        for name in ["description", "robots", "twitter:card", "DC.title"] {
            PageMetaTagService::validate_name(name).expect("name should be valid");
        }
    }

    #[test]
    fn malformed_metadata_values_are_rejected() {
        for name in ["", "1robots", "bad name", "bad\"name", "bad<name"] {
            assert!(PageMetaTagService::validate_name(name).is_err());
        }
        for content in ["", "   ", "bad\0content", "bad\ncontent"] {
            assert!(PageMetaTagService::validate_content(content).is_err());
        }
    }

    #[test]
    fn default_viewport_meta_tag_is_injected_unless_overridden() {
        let defaulted = PageMetaTagService::with_default_viewport(Vec::new());
        assert_eq!(defaulted.len(), 1);
        assert_eq!(defaulted[0].name, "viewport");
        assert_eq!(
            defaulted[0].content,
            "width=device-width, initial-scale=1.0"
        );
        assert!(defaulted[0].all_pages);

        let custom = vec![super::PageMetaTag {
            name: "viewport".to_owned(),
            content: "width=1024".to_owned(),
            all_pages: true,
        }];
        let preserved = PageMetaTagService::with_default_viewport(custom);
        assert_eq!(preserved.len(), 1);
        assert_eq!(preserved[0].content, "width=1024");
    }

    fn tag(page_meta_tag_id: i64, name: &str, page_id: Option<i64>) -> Model {
        Model {
            page_meta_tag_id,
            site_id: 1,
            page_id,
            name: name.to_owned(),
            content: format!("content {page_meta_tag_id}"),
            all_pages: page_id.is_none(),
        }
    }

    #[tokio::test]
    async fn effective_tags_of_both_scopes_come_from_one_query() {
        let too_many = |page_id| {
            (0..=MAX_META_TAGS_PER_SCOPE as i64)
                .map(|id| tag(id, "robots", page_id))
                .collect::<Vec<_>>()
        };
        let database = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([
                vec![tag(4, "viewport", None)],
                vec![
                    tag(1, "author", None),
                    tag(2, "description", None),
                    tag(3, "description", Some(10)),
                    tag(4, "viewport", None),
                ],
                too_many(None),
                too_many(Some(10)),
            ])
            .append_query_errors([DbErr::Custom("tag query failed".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let site_tags = PageMetaTagService::site_tags(&ctx, 1).await.unwrap();
        assert_eq!(site_tags.len(), 1);
        assert_eq!(site_tags[0].content, "content 4");
        let effective = PageMetaTagService::effective(&ctx, 1, 10).await.unwrap();
        assert_eq!(
            effective
                .iter()
                .map(|tag| tag.content.as_str())
                .collect::<Vec<_>>(),
            ["content 1", "content 4", "content 3"],
        );
        for case in ["site scope", "page scope", "failed query"] {
            let error = PageMetaTagService::effective(&ctx, 1, 10)
                .await
                .expect_err(case);
            assert_eq!(error.error_type, ErrorType::Page, "{case}");
        }
    }
}
