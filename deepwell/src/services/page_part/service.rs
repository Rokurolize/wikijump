use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use std::collections::HashSet;
use wikidot_normalize::normalize;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_part::{self, Entity as PagePart, Model as PagePartModel};
use crate::services::{PageService, ServiceContext};
use crate::types::Reference;
use crate::utils::now;

use super::structs::{
    CreatePagePartInput, PagePartListOutput, PagePartSelector, PagePartSummary,
    PagePartView, UpdatePagePartInput,
};

pub fn validate_part_slug(raw: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut slug = trimmed.to_string();
    normalize(&mut slug);
    if slug.is_empty() || slug.contains(':') {
        bail!(Error::new(
            format!("invalid page part slug '{raw}'"),
            ErrorType::BadRequest,
        ));
    }
    Ok(Some(slug))
}

pub fn resolve_part_selector<'a>(
    parts: &'a [PagePartModel],
    selector: &PagePartSelector,
) -> Option<&'a PagePartModel> {
    match selector {
        PagePartSelector::Index(idx) => {
            if *idx < 0 {
                return None;
            }
            parts.iter().find(|part| part.part_index == *idx)
        }
        PagePartSelector::Slug(raw_slug) => {
            let mut target = raw_slug.trim().to_string();
            normalize(&mut target);
            if target.is_empty() {
                return None;
            }
            parts
                .iter()
                .find(|part| part.part_slug.as_deref() == Some(target.as_str()))
        }
    }
}

pub fn validate_reorder_plan(
    existing_ids: &[i64],
    requested_order: &[i64],
) -> Result<()> {
    if existing_ids.len() != requested_order.len() {
        bail!(Error::new(
            format!(
                "reorder plan must include all {} parts, received {}",
                existing_ids.len(),
                requested_order.len()
            ),
            ErrorType::BadRequest,
        ));
    }

    let existing_set: HashSet<i64> = existing_ids.iter().copied().collect();
    let mut seen = HashSet::with_capacity(requested_order.len());
    for &id in requested_order {
        if !existing_set.contains(&id) {
            bail!(Error::new(
                format!("page part ID {id} does not belong to this page"),
                ErrorType::PagePartNotFound,
            ));
        }
        if !seen.insert(id) {
            bail!(Error::new(
                format!("duplicate page part ID {id} in reorder plan"),
                ErrorType::BadRequest,
            ));
        }
    }
    Ok(())
}

fn to_summary(model: &PagePartModel) -> PagePartSummary {
    PagePartSummary {
        page_part_id: model.page_part_id,
        page_id: model.page_id,
        part_index: model.part_index,
        part_slug: model.part_slug.clone(),
        title: model.title.clone(),
        created_at: model.created_at,
        updated_at: model.updated_at,
    }
}

fn to_view(model: &PagePartModel, total_parts: usize) -> PagePartView {
    let previous_part_index = (model.part_index > 0).then_some(model.part_index - 1);
    let next_part_index =
        ((model.part_index as usize) + 1 < total_parts).then_some(model.part_index + 1);

    PagePartView {
        page_part_id: model.page_part_id,
        page_id: model.page_id,
        part_index: model.part_index,
        total_parts,
        part_slug: model.part_slug.clone(),
        title: model.title.clone(),
        wikitext: model.wikitext.clone(),
        previous_part_index,
        next_part_index,
        created_at: model.created_at,
        updated_at: model.updated_at,
    }
}

#[derive(Debug, Clone)]
pub struct PagePartService;

impl PagePartService {
    async fn load_ordered_parts(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Vec<PagePartModel>> {
        let txn = ctx.transaction();
        PagePart::find()
            .filter(page_part::Column::PageId.eq(page_id))
            .order_by_asc(page_part::Column::PartIndex)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load parts for page ID {page_id}"),
                    ErrorType::PagePart,
                )
            })
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
    ) -> Result<PagePartListOutput> {
        let page = PageService::get(ctx, site_id, page_ref).await?;
        let parts = Self::load_ordered_parts(ctx, page.page_id).await?;
        let summaries: Vec<PagePartSummary> = parts.iter().map(to_summary).collect();
        let total_parts = summaries.len();
        Ok(PagePartListOutput {
            page_id: page.page_id,
            total_parts,
            parts: summaries,
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        selector: &PagePartSelector,
    ) -> Result<PagePartView> {
        let page = PageService::get(ctx, site_id, page_ref).await?;
        let parts = Self::load_ordered_parts(ctx, page.page_id).await?;
        let selected = resolve_part_selector(&parts, selector).ok_or_else(|| {
            Error::new(
                format!(
                    "page part {selector:?} not found for page ID {}",
                    page.page_id
                ),
                ErrorType::PagePartNotFound,
            )
        })?;
        Ok(to_view(selected, parts.len()))
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        input: CreatePagePartInput<'_>,
    ) -> Result<PagePartView> {
        let txn = ctx.transaction();
        let page = PageService::get(ctx, site_id, input.page).await?;
        let part_slug = validate_part_slug(input.part_slug.as_deref())?;
        let existing = Self::load_ordered_parts(ctx, page.page_id).await?;

        if let Some(slug) = &part_slug
            && existing
                .iter()
                .any(|p| p.part_slug.as_deref() == Some(slug.as_str()))
        {
            bail!(Error::new(
                format!(
                    "page part slug '{slug}' already exists on page ID {}",
                    page.page_id
                ),
                ErrorType::PagePartExists,
            ));
        }

        let next_index = existing.last().map(|last| last.part_index + 1).unwrap_or(0);

        let model = page_part::ActiveModel {
            page_id: Set(page.page_id),
            part_index: Set(next_index),
            part_slug: Set(part_slug),
            title: Set(input.title.trim().to_string()),
            wikitext: Set(input.wikitext),
            created_at: Set(now()),
            ..Default::default()
        };

        let inserted = model.insert(txn).await.or_raise(|| {
            Error::new(
                format!("failed to create part for page ID {}", page.page_id),
                ErrorType::PagePart,
            )
        })?;

        Ok(to_view(&inserted, existing.len() + 1))
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        input: UpdatePagePartInput<'_>,
    ) -> Result<PagePartView> {
        let txn = ctx.transaction();
        let page = PageService::get(ctx, site_id, input.page).await?;
        let parts = Self::load_ordered_parts(ctx, page.page_id).await?;
        let target = parts
            .iter()
            .find(|part| part.page_part_id == input.page_part_id)
            .cloned()
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "page part ID {} not found for page ID {}",
                        input.page_part_id, page.page_id
                    ),
                    ErrorType::PagePartNotFound,
                )
            })?;

        let mut active: page_part::ActiveModel = target.into();
        if let Some(raw_slug_opt) = input.part_slug {
            let validated = validate_part_slug(raw_slug_opt.as_deref())?;
            if let Some(slug) = &validated
                && parts.iter().any(|p| {
                    p.page_part_id != input.page_part_id
                        && p.part_slug.as_deref() == Some(slug.as_str())
                })
            {
                bail!(Error::new(
                    format!(
                        "page part slug '{slug}' already exists on page ID {}",
                        page.page_id
                    ),
                    ErrorType::PagePartExists,
                ));
            }
            active.part_slug = Set(validated);
        }
        if let Some(title) = input.title {
            active.title = Set(title.trim().to_string());
        }
        if let Some(wikitext) = input.wikitext {
            active.wikitext = Set(wikitext);
        }
        active.updated_at = Set(Some(now()));

        let updated = active.update(txn).await.or_raise(|| {
            Error::new(
                format!("failed to update page part ID {}", input.page_part_id),
                ErrorType::PagePart,
            )
        })?;

        Ok(to_view(&updated, parts.len()))
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        page_part_id: i64,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let page = PageService::get(ctx, site_id, page_ref).await?;
        let target = PagePart::find()
            .filter(
                Condition::all()
                    .add(page_part::Column::PageId.eq(page.page_id))
                    .add(page_part::Column::PagePartId.eq(page_part_id)),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load page part for deletion", ErrorType::PagePart)
            })?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "page part ID {page_part_id} not found on page ID {}",
                        page.page_id
                    ),
                    ErrorType::PagePartNotFound,
                )
            })?;

        let active: page_part::ActiveModel = target.into();
        active
            .delete(txn)
            .await
            .or_raise(|| Error::new("failed to delete page part", ErrorType::PagePart))?;

        // Compact remaining part indices to keep 0..N contiguous.
        let remaining = Self::load_ordered_parts(ctx, page.page_id).await?;
        for (new_idx, part) in remaining.into_iter().enumerate() {
            let new_idx = new_idx as i32;
            if part.part_index != new_idx {
                let mut active: page_part::ActiveModel = part.into();
                active.part_index = Set(new_idx);
                active.updated_at = Set(Some(now()));
                active.update(txn).await.or_raise(|| {
                    Error::new("failed to compact page part indices", ErrorType::PagePart)
                })?;
            }
        }

        Ok(())
    }

    pub async fn reorder(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        ordered_part_ids: &[i64],
    ) -> Result<PagePartListOutput> {
        let txn = ctx.transaction();
        let page = PageService::get(ctx, site_id, page_ref).await?;
        let existing = Self::load_ordered_parts(ctx, page.page_id).await?;
        let existing_ids: Vec<i64> = existing.iter().map(|p| p.page_part_id).collect();
        validate_reorder_plan(&existing_ids, ordered_part_ids)?;

        // Two-phase index shift avoids unique (page_id, part_index) collisions during swap.
        let offset = (existing.len() as i32) + 1000;
        let timestamp = now();
        for (idx, part) in existing.into_iter().enumerate() {
            let mut active: page_part::ActiveModel = part.into();
            active.part_index = Set(offset + (idx as i32));
            active.updated_at = Set(Some(timestamp));
            active.update(txn).await.or_raise(|| {
                Error::new("failed to stage page part reorder", ErrorType::PagePart)
            })?;
        }

        for (new_idx, &part_id) in ordered_part_ids.iter().enumerate() {
            let part = PagePart::find_by_id(part_id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to reload page part during reorder",
                        ErrorType::PagePart,
                    )
                })?
                .ok_or_else(|| {
                    Error::new(
                        format!("page part ID {part_id} not found during reorder"),
                        ErrorType::PagePartNotFound,
                    )
                })?;
            let mut active: page_part::ActiveModel = part.into();
            active.part_index = Set(new_idx as i32);
            active.updated_at = Set(Some(timestamp));
            active.update(txn).await.or_raise(|| {
                Error::new("failed to commit page part reorder", ErrorType::PagePart)
            })?;
        }

        Self::list(ctx, site_id, Reference::Id(page.page_id)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    fn sample_part(id: i64, index: i32, slug: Option<&str>) -> PagePartModel {
        PagePartModel {
            page_part_id: id,
            page_id: 42,
            part_index: index,
            part_slug: slug.map(str::to_string),
            title: format!("Part {}", index + 1),
            wikitext: format!("Body {index}"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
        }
    }

    #[test]
    fn validate_part_slug_normalizes_and_rejects_category_colons() {
        assert_eq!(
            validate_part_slug(Some(" Part 1 ")).unwrap(),
            Some("part-1".to_string())
        );
        assert_eq!(validate_part_slug(Some("   ")).unwrap(), None);
        assert_eq!(validate_part_slug(None).unwrap(), None);
        assert!(validate_part_slug(Some("cat:part")).is_err());
    }

    #[test]
    fn resolve_part_selector_supports_index_and_slug() {
        let parts = vec![
            sample_part(1, 0, Some("prologue")),
            sample_part(2, 1, Some("epilogue")),
        ];
        assert_eq!(
            resolve_part_selector(&parts, &PagePartSelector::Index(1))
                .map(|p| p.page_part_id),
            Some(2)
        );
        assert!(resolve_part_selector(&parts, &PagePartSelector::Index(-1)).is_none());
        assert!(resolve_part_selector(&parts, &PagePartSelector::Index(5)).is_none());
        assert_eq!(
            resolve_part_selector(
                &parts,
                &PagePartSelector::Slug("Prologue".to_string())
            )
            .map(|p| p.page_part_id),
            Some(1)
        );
    }

    #[test]
    fn to_view_computes_prev_and_next_navigation() {
        let first = to_view(&sample_part(1, 0, None), 3);
        assert_eq!(first.previous_part_index, None);
        assert_eq!(first.next_part_index, Some(1));

        let middle = to_view(&sample_part(2, 1, None), 3);
        assert_eq!(middle.previous_part_index, Some(0));
        assert_eq!(middle.next_part_index, Some(2));

        let last = to_view(&sample_part(3, 2, None), 3);
        assert_eq!(last.previous_part_index, Some(1));
        assert_eq!(last.next_part_index, None);
    }

    #[test]
    fn validate_reorder_plan_enforces_exact_permutation() {
        assert!(validate_reorder_plan(&[1, 2, 3], &[3, 1, 2]).is_ok());
        assert!(validate_reorder_plan(&[1, 2, 3], &[1, 2]).is_err());
        assert!(validate_reorder_plan(&[1, 2, 3], &[1, 1, 2]).is_err());
        assert!(validate_reorder_plan(&[1, 2, 3], &[1, 2, 99]).is_err());
    }
}
