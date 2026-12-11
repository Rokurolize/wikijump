use super::structs::{
    CreatePageInRandomSlot, CreateSlotRange, PickRandomSlotOutput, UpdateSlotRange,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site_slot_range::{
    self, Entity as SiteSlotRange, Model as SiteSlotRangeModel,
};
use crate::services::ServiceContext;
use crate::services::page::{CreatePage, CreatePageOutput, PageService};
use crate::types::Maybe;
use crate::utils::now;
use rand::RngExt;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult,
    QueryFilter, QueryOrder, Set, Statement, Value,
};
use std::collections::HashSet;

pub const MAX_SLOT_RANGE_SPAN: i32 = 100_000;
pub const MAX_ZERO_PAD_WIDTH: i16 = 12;

const OCCUPIED_SLOT_SLUGS_SQL: &str = "SELECT LOWER(pr.slug) AS slug \
     FROM page p \
     JOIN page_revision pr ON pr.revision_id = p.latest_revision_id \
     WHERE p.site_id = $1 AND p.deleted_at IS NULL \
     UNION \
     SELECT LOWER(sq.slug) AS slug \
     FROM slug_quarantine sq \
     WHERE sq.site_id = $1 AND sq.entity_type = 'page' AND sq.status = 'pending'";

#[derive(Debug)]
pub struct SlotRangeService;

pub fn validate_slot_range_bounds(
    name: &str,
    start_number: i32,
    end_number: i32,
    zero_pad_width: i16,
) -> Result<()> {
    if name.trim().is_empty() {
        bail!(Error::new(
            "slot range name cannot be empty",
            ErrorType::BadRequest,
        ));
    }
    if start_number < 0 || end_number < start_number {
        bail!(Error::new(
            format!("invalid slot range bounds: {start_number}..={end_number}"),
            ErrorType::BadRequest,
        ));
    }
    if end_number - start_number > MAX_SLOT_RANGE_SPAN {
        bail!(Error::new(
            format!("slot range span exceeds maximum of {MAX_SLOT_RANGE_SPAN}"),
            ErrorType::BadRequest,
        ));
    }
    if !(0..=MAX_ZERO_PAD_WIDTH).contains(&zero_pad_width) {
        bail!(Error::new(
            format!("zero_pad_width must be between 0 and {MAX_ZERO_PAD_WIDTH}"),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

pub fn format_slot_slug(
    category_slug: &str,
    slug_prefix: &str,
    slug_suffix: &str,
    number: i32,
    zero_pad_width: i16,
) -> String {
    let width = usize::try_from(zero_pad_width).unwrap_or(0);
    let formatted_number = if width > 0 {
        format!("{number:0width$}")
    } else {
        number.to_string()
    };
    let page_part = format!(
        "{}{}{}",
        slug_prefix.trim().to_ascii_lowercase(),
        formatted_number,
        slug_suffix.trim().to_ascii_lowercase()
    );
    let category = category_slug.trim().to_ascii_lowercase();
    if category.is_empty() || category == "_default" {
        page_part
    } else {
        format!("{category}:{page_part}")
    }
}

pub fn pick_random_available_slot(
    range: &SiteSlotRangeModel,
    occupied_slugs: &HashSet<String>,
    rng: &mut impl RngExt,
) -> Result<(i32, String, usize)> {
    if !range.enabled {
        bail!(Error::new(
            format!("slot range '{}' is disabled", range.name),
            ErrorType::NoAvailableSlotInRange,
        ));
    }

    let mut available = Vec::new();
    for number in range.start_number..=range.end_number {
        let slug = format_slot_slug(
            &range.category_slug,
            &range.slug_prefix,
            &range.slug_suffix,
            number,
            range.zero_pad_width,
        );
        if !occupied_slugs.contains(&slug) {
            available.push((number, slug));
        }
    }

    if available.is_empty() {
        bail!(Error::new(
            format!("no available slots remain in range '{}'", range.name),
            ErrorType::NoAvailableSlotInRange,
        ));
    }

    let remaining = available.len();
    let index = rng.random_range(0..remaining);
    let (number, slug) = available.swap_remove(index);
    Ok((number, slug, remaining))
}

impl SlotRangeService {
    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        only_enabled: bool,
    ) -> Result<Vec<SiteSlotRangeModel>> {
        let mut query = SiteSlotRange::find()
            .filter(site_slot_range::Column::SiteId.eq(site_id))
            .order_by_asc(site_slot_range::Column::StartNumber)
            .order_by_asc(site_slot_range::Column::SlotRangeId);
        if only_enabled {
            query = query.filter(site_slot_range::Column::Enabled.eq(true));
        }
        query.all(ctx.transaction()).await.or_raise(|| {
            Error::new(
                format!("failed to list slot ranges for site ID {site_id}"),
                ErrorType::SlotRange,
            )
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        slot_range_id: i64,
    ) -> Result<SiteSlotRangeModel> {
        SiteSlotRange::find_by_id(slot_range_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load slot range ID {slot_range_id}"),
                    ErrorType::SlotRange,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("slot range ID {slot_range_id} not found"),
                    ErrorType::SlotRangeNotFound,
                )
                .into()
            })
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateSlotRange,
    ) -> Result<SiteSlotRangeModel> {
        validate_slot_range_bounds(
            &input.name,
            input.start_number,
            input.end_number,
            input.zero_pad_width,
        )?;
        let category_slug = {
            let trimmed = input.category_slug.trim().to_ascii_lowercase();
            if trimmed.is_empty() {
                String::from("_default")
            } else {
                trimmed
            }
        };
        let active = site_slot_range::ActiveModel {
            site_id: Set(input.site_id),
            name: Set(input.name.trim().to_owned()),
            category_slug: Set(category_slug),
            slug_prefix: Set(input.slug_prefix.trim().to_ascii_lowercase()),
            slug_suffix: Set(input.slug_suffix.trim().to_ascii_lowercase()),
            start_number: Set(input.start_number),
            end_number: Set(input.end_number),
            zero_pad_width: Set(input.zero_pad_width),
            enabled: Set(input.enabled),
            ..Default::default()
        };
        active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new(
                format!("failed to create slot range for site ID {}", input.site_id),
                ErrorType::SlotRange,
            )
        })
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        slot_range_id: i64,
        input: UpdateSlotRange,
    ) -> Result<SiteSlotRangeModel> {
        let current = Self::get(ctx, slot_range_id).await?;
        let name = match input.name {
            Maybe::Set(v) => v.trim().to_owned(),
            Maybe::Unset => current.name.clone(),
        };
        let start_number = match input.start_number {
            Maybe::Set(v) => v,
            Maybe::Unset => current.start_number,
        };
        let end_number = match input.end_number {
            Maybe::Set(v) => v,
            Maybe::Unset => current.end_number,
        };
        let zero_pad_width = match input.zero_pad_width {
            Maybe::Set(v) => v,
            Maybe::Unset => current.zero_pad_width,
        };
        validate_slot_range_bounds(&name, start_number, end_number, zero_pad_width)?;

        let mut active: site_slot_range::ActiveModel = current.into();
        active.name = Set(name);
        active.start_number = Set(start_number);
        active.end_number = Set(end_number);
        active.zero_pad_width = Set(zero_pad_width);
        if let Maybe::Set(category_slug) = input.category_slug {
            let trimmed = category_slug.trim().to_ascii_lowercase();
            active.category_slug = Set(if trimmed.is_empty() {
                String::from("_default")
            } else {
                trimmed
            });
        }
        if let Maybe::Set(prefix) = input.slug_prefix {
            active.slug_prefix = Set(prefix.trim().to_ascii_lowercase());
        }
        if let Maybe::Set(suffix) = input.slug_suffix {
            active.slug_suffix = Set(suffix.trim().to_ascii_lowercase());
        }
        if let Maybe::Set(enabled) = input.enabled {
            active.enabled = Set(enabled);
        }
        active.updated_at = Set(Some(now()));

        active.update(ctx.transaction()).await.or_raise(|| {
            Error::new(
                format!("failed to update slot range ID {slot_range_id}"),
                ErrorType::SlotRange,
            )
        })
    }

    pub async fn delete(ctx: &ServiceContext<'_>, slot_range_id: i64) -> Result<bool> {
        let result = SiteSlotRange::delete_by_id(slot_range_id)
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to delete slot range ID {slot_range_id}"),
                    ErrorType::SlotRange,
                )
            })?;
        Ok(result.rows_affected > 0)
    }

    pub async fn pick_random_slot(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        slot_range_id: i64,
    ) -> Result<PickRandomSlotOutput> {
        let range = Self::get(ctx, slot_range_id).await?;
        if range.site_id != site_id {
            bail!(Error::new(
                format!(
                    "slot range ID {slot_range_id} does not belong to site ID {site_id}"
                ),
                ErrorType::SlotRangeNotFound,
            ));
        }

        #[derive(Debug, FromQueryResult)]
        struct SlugRow {
            slug: String,
        }

        let occupied_rows = SlugRow::find_by_statement(Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            OCCUPIED_SLOT_SLUGS_SQL,
            [Value::from(site_id)],
        ))
        .all(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to query occupied slugs for site ID {site_id}"),
                ErrorType::SlotRange,
            )
        })?;

        let occupied: HashSet<String> =
            occupied_rows.into_iter().map(|row| row.slug).collect();
        let mut rng = rand::rng();
        let (number, slug, remaining_slots) =
            pick_random_available_slot(&range, &occupied, &mut rng)?;

        Ok(PickRandomSlotOutput {
            slot_range_id: range.slot_range_id,
            range_name: range.name,
            number,
            slug,
            remaining_slots,
        })
    }

    pub async fn create_page_in_random_slot(
        ctx: &ServiceContext<'_>,
        input: CreatePageInRandomSlot,
    ) -> Result<CreatePageOutput> {
        let picked =
            Self::pick_random_slot(ctx, input.site_id, input.slot_range_id).await?;
        PageService::create(
            ctx,
            CreatePage {
                site_id: input.site_id,
                wikitext: input.wikitext,
                title: input.title,
                alt_title: input.alt_title,
                secondary_title: input.secondary_title,
                tags: input.tags,
                slug: picked.slug,
                layout: input.layout,
                revision_comments: input.revision_comments,
                user_id: input.user_id,
                bypass_filter: input.bypass_filter,
                confirm_redirect: input.confirm_redirect,
                ip_address: input.ip_address,
            },
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::SmallRng;

    fn sample_range() -> SiteSlotRangeModel {
        SiteSlotRangeModel {
            slot_range_id: 1,
            site_id: 1,
            name: String::from("Series I"),
            category_slug: String::from("_default"),
            slug_prefix: String::from("scp-"),
            slug_suffix: String::new(),
            start_number: 2,
            end_number: 5,
            zero_pad_width: 3,
            enabled: true,
            created_at: now(),
            updated_at: None,
        }
    }

    #[test]
    fn formats_slot_slugs_with_padding_category_and_suffix() {
        assert_eq!(format_slot_slug("_default", "scp-", "", 42, 3), "scp-042");
        assert_eq!(
            format_slot_slug("adult", "scp-", "-jp", 7, 3),
            "adult:scp-007-jp"
        );
        assert_eq!(
            format_slot_slug("_default", "scp-", "", 8000, 0),
            "scp-8000"
        );
    }

    #[test]
    fn picks_only_unoccupied_slots_and_errors_when_full() {
        let range = sample_range();
        let mut occupied = HashSet::from([
            String::from("scp-002"),
            String::from("scp-003"),
            String::from("scp-005"),
        ]);
        let mut rng = SmallRng::seed_from_u64(42);
        let (num, slug, remaining) =
            pick_random_available_slot(&range, &occupied, &mut rng).unwrap();
        assert_eq!(num, 4);
        assert_eq!(slug, "scp-004");
        assert_eq!(remaining, 1);

        occupied.insert(String::from("scp-004"));
        let err = pick_random_available_slot(&range, &occupied, &mut rng)
            .expect_err("full range should error");
        assert_eq!(err.error_type, ErrorType::NoAvailableSlotInRange);
    }

    #[test]
    fn validates_range_bounds() {
        assert!(validate_slot_range_bounds("Series X", 9000, 9999, 4).is_ok());
        assert!(validate_slot_range_bounds("   ", 1, 10, 3).is_err());
        assert!(validate_slot_range_bounds("Bad", 10, 5, 3).is_err());
        assert!(validate_slot_range_bounds("Huge", 0, 200_000, 3).is_err());
    }

    #[test]
    fn occupied_slot_slugs_sql_uses_valid_slug_quarantine_schema_columns() {
        assert!(!OCCUPIED_SLOT_SLUGS_SQL.contains("expires_at"));
        assert!(OCCUPIED_SLOT_SLUGS_SQL.contains("sq.entity_type = 'page'"));
        assert!(OCCUPIED_SLOT_SLUGS_SQL.contains("sq.status = 'pending'"));
    }
}
