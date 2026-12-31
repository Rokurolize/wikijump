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
    use crate::error::exn_any_error;
    use crate::services::context::test_database::{TestDatabase, row};
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_site,
    };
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
        for zero_pad_width in [-1, MAX_ZERO_PAD_WIDTH + 1] {
            let error =
                validate_slot_range_bounds("Wide", 1, 10, zero_pad_width).unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
        }
    }

    #[test]
    fn occupied_slot_slugs_sql_uses_valid_slug_quarantine_schema_columns() {
        assert!(!OCCUPIED_SLOT_SLUGS_SQL.contains("expires_at"));
        assert!(OCCUPIED_SLOT_SLUGS_SQL.contains("sq.entity_type = 'page'"));
        assert!(OCCUPIED_SLOT_SLUGS_SQL.contains("sq.status = 'pending'"));
    }

    #[tokio::test]
    async fn listing_can_leave_out_disabled_ranges() {
        for only_enabled in [false, true] {
            let runtime = TestDatabase::new()
                .rows("FROM \"site_slot_range\"", [sample_range()])
                .start()
                .await;
            let listed = SlotRangeService::list(&runtime.ctx(), 1, only_enabled)
                .await
                .unwrap();
            assert_eq!(listed.len(), 1);
            assert_eq!(listed[0].name, "Series I");
            assert_eq!(runtime.count("\"site_id\" = 1"), 1);
            assert_eq!(runtime.count("\"enabled\" ="), usize::from(only_enabled));
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    SlotRangeService::list(ctx, 1, only_enabled).await
                })
                .await;
            assert_eq!(failed, 1);
        }
    }

    #[tokio::test]
    async fn a_new_range_is_enabled_in_the_default_category_unless_told_otherwise() {
        let minimal: CreateSlotRange = serde_json::from_value(serde_json::json!({
            "site_id": 1,
            "name": " Series I ",
            "start_number": 2,
            "end_number": 5,
        }))
        .unwrap();
        assert!(minimal.enabled);
        assert_eq!(minimal.category_slug, "_default");
        let blank_category = CreateSlotRange {
            category_slug: "  ".to_owned(),
            ..minimal.clone()
        };
        let detailed = CreateSlotRange {
            category_slug: " Adult ".to_owned(),
            slug_prefix: " SCP- ".to_owned(),
            slug_suffix: " -JP ".to_owned(),
            zero_pad_width: 3,
            ..minimal.clone()
        };
        for (input, stored) in [
            (minimal, "1, 'Series I', '_default', '', '', 2, 5, 0"),
            (blank_category, "1, 'Series I', '_default', '', '', 2, 5, 0"),
            (detailed, "1, 'Series I', 'adult', 'scp-', '-jp', 2, 5, 3"),
        ] {
            let runtime = TestDatabase::new()
                .rows("INSERT INTO \"site_slot_range\"", [sample_range()])
                .start()
                .await;
            let created = SlotRangeService::create(&runtime.ctx(), input.clone())
                .await
                .unwrap();
            assert_eq!(created.slot_range_id, 1);
            assert_eq!(
                runtime.count(["INSERT INTO \"site_slot_range\"", stored]),
                1
            );
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    SlotRangeService::create(ctx, input.clone()).await
                })
                .await;
            assert_eq!(failed, 1);
        }
    }

    #[tokio::test]
    async fn an_update_changes_only_the_fields_it_sets() {
        let everything = UpdateSlotRange {
            name: Maybe::Set(" Series X ".to_owned()),
            category_slug: Maybe::Set(" Adult ".to_owned()),
            slug_prefix: Maybe::Set(" SCP- ".to_owned()),
            slug_suffix: Maybe::Set(" -JP ".to_owned()),
            start_number: Maybe::Set(9000),
            end_number: Maybe::Set(9999),
            zero_pad_width: Maybe::Set(4),
            enabled: Maybe::Set(false),
        };
        let blank_category = UpdateSlotRange {
            category_slug: Maybe::Set("  ".to_owned()),
            ..Default::default()
        };
        for (input, stored, assigns_category) in [
            (
                everything,
                [
                    "\"name\" = 'Series X'",
                    "\"category_slug\" = 'adult'",
                    "\"slug_prefix\" = 'scp-'",
                    "\"slug_suffix\" = '-jp'",
                    "\"start_number\" = 9000",
                    "\"end_number\" = 9999",
                    "\"zero_pad_width\" = 4",
                    "\"enabled\" =",
                ]
                .as_slice(),
                1,
            ),
            (
                blank_category,
                ["\"category_slug\" = '_default'"].as_slice(),
                1,
            ),
            (
                UpdateSlotRange::default(),
                [
                    "\"name\" = 'Series I'",
                    "\"start_number\" = 2",
                    "\"end_number\" = 5",
                    "\"zero_pad_width\" = 3",
                ]
                .as_slice(),
                0,
            ),
        ] {
            let runtime = TestDatabase::new()
                .rows("UPDATE \"site_slot_range\"", [sample_range()])
                .rows("\"slot_range_id\" = 1", [sample_range()])
                .start()
                .await;
            SlotRangeService::update(&runtime.ctx(), 1, input.clone())
                .await
                .unwrap();
            for &assignment in stored {
                assert_eq!(runtime.count(["UPDATE \"site_slot_range\"", assignment]), 1);
            }
            assert_eq!(runtime.count("\"category_slug\" ="), assigns_category);
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    SlotRangeService::update(ctx, 1, input.clone()).await
                })
                .await;
            assert_eq!(failed, 2);
        }
    }

    #[tokio::test]
    async fn an_update_that_would_invert_the_bounds_or_misses_its_range_is_refused() {
        let runtime = TestDatabase::new()
            .rows("\"slot_range_id\" = 1", [sample_range()])
            .start()
            .await;
        for (slot_range_id, expected) in [
            (1, ErrorType::BadRequest),
            (2, ErrorType::SlotRangeNotFound),
        ] {
            let input = UpdateSlotRange {
                start_number: Maybe::Set(6),
                ..Default::default()
            };
            let error = SlotRangeService::update(&runtime.ctx(), slot_range_id, input)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, expected);
        }
        assert_eq!(runtime.count("UPDATE"), 0);
    }

    #[tokio::test]
    async fn deleting_reports_whether_a_range_was_removed() {
        let runtime = TestDatabase::new()
            .affects(
                ["DELETE FROM \"site_slot_range\"", "\"slot_range_id\" = 1"],
                1,
            )
            .start()
            .await;
        assert!(SlotRangeService::delete(&runtime.ctx(), 1).await.unwrap());
        assert!(!SlotRangeService::delete(&runtime.ctx(), 2).await.unwrap());
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                SlotRangeService::delete(ctx, 1).await
            })
            .await;
        assert_eq!(failed, 1);
    }

    fn all_but_slot_four() -> TestDatabase {
        TestDatabase::new()
            .rows("\"slot_range_id\" = 1", [sample_range()])
            .rows(
                "SELECT LOWER(pr.slug) AS slug",
                ["scp-002", "scp-003", "scp-005"]
                    .map(|slug| row([("slug", Value::from(slug))])),
            )
    }

    #[tokio::test]
    async fn the_only_free_slot_is_picked() {
        let runtime = all_but_slot_four().start().await;
        let picked = SlotRangeService::pick_random_slot(&runtime.ctx(), 1, 1)
            .await
            .unwrap();
        assert_eq!(
            picked,
            PickRandomSlotOutput {
                slot_range_id: 1,
                range_name: "Series I".to_owned(),
                number: 4,
                slug: "scp-004".to_owned(),
                remaining_slots: 1,
            }
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                SlotRangeService::pick_random_slot(ctx, 1, 1).await
            })
            .await;
        assert_eq!(failed, 2);
    }

    #[tokio::test]
    async fn slots_of_another_site_or_a_disabled_range_are_not_picked() {
        let disabled = SiteSlotRangeModel {
            enabled: false,
            ..sample_range()
        };
        for (range, site_id, expected) in [
            (sample_range(), 2, ErrorType::SlotRangeNotFound),
            (disabled, 1, ErrorType::NoAvailableSlotInRange),
        ] {
            let runtime = TestDatabase::new()
                .rows("FROM \"site_slot_range\"", [range])
                .start()
                .await;
            let error = SlotRangeService::pick_random_slot(&runtime.ctx(), site_id, 1)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, expected);
        }
    }

    fn page_for_slot() -> CreatePageInRandomSlot {
        CreatePageInRandomSlot {
            site_id: 1,
            slot_range_id: 1,
            wikitext: "Contents".to_owned(),
            title: "New entry".to_owned(),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            layout: None,
            revision_comments: String::new(),
            user_id: 1,
            bypass_filter: false,
            confirm_redirect: false,
            ip_address: std::net::Ipv4Addr::LOCALHOST.into(),
        }
    }

    #[tokio::test]
    async fn a_page_is_created_under_the_picked_slug() {
        let runtime = all_but_slot_four()
            .rows("FROM \"site\"", [sample_site()])
            .rows("FROM \"page_category\"", [sample_category("_default")])
            .fails("INSERT INTO \"page\"")
            .start()
            .await;
        let error =
            SlotRangeService::create_page_in_random_slot(&runtime.ctx(), page_for_slot())
                .await
                .unwrap_err();
        assert_eq!(error.error_type, ErrorType::Page);
        assert_eq!(runtime.count(["INSERT INTO \"page\"", "'scp-004'"]), 1);
    }

    #[tokio::test]
    async fn a_slot_taken_since_it_was_picked_is_not_overwritten() {
        let runtime = all_but_slot_four()
            .rows("FROM \"page_category\"", [sample_category("_default")])
            .rows(["FROM \"page\"", "\"slug\" = 'scp-004'"], [sample_page()])
            .start()
            .await;
        let error =
            SlotRangeService::create_page_in_random_slot(&runtime.ctx(), page_for_slot())
                .await
                .unwrap_err();
        assert!(exn_any_error(&error, |error| {
            error.error_type == ErrorType::PageExists
        }));
        assert_eq!(runtime.count("INSERT INTO \"page\""), 0);
    }
}
