use super::structs::{
    AddCollaborativeEntryInput, CollaborativeModerationStatus, CollaborativeOrder,
    ConfigureCollaborativePageInput, EditCollaborativeEntryInput,
    ListCollaborativeEntriesInput, ModerateCollaborativeEntryInput,
    RemoveCollaborativeEntryInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::collaborative_entry::{
    self, Entity as CollaborativeEntry, Model as CollaborativeEntryModel,
};
use crate::models::collaborative_page_config::{
    self, Entity as CollaborativePageConfig, Model as CollaborativePageConfigModel,
};
use crate::services::ServiceContext;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, IntoActiveModel, QueryFilter,
    QueryOrder, Set,
};

/// Members with permission (or staff) may add entries to a collaborative page.
pub fn can_add_entry(allow_member_add: bool, is_member: bool, is_staff: bool) -> bool {
    is_staff || (allow_member_add && is_member)
}

/// Authors may edit their own entries; editing others' entries is controlled
/// separately by `allow_edit_others` (or staff status).
pub fn can_edit_entry(
    allow_edit_others: bool,
    entry_author_id: Option<i64>,
    actor_user_id: i64,
    is_staff: bool,
) -> bool {
    is_staff || entry_author_id == Some(actor_user_id) || allow_edit_others
}

/// Members may only remove their own entries; staff may remove any entry.
pub fn can_remove_entry(
    entry_author_id: Option<i64>,
    actor_user_id: i64,
    is_staff: bool,
) -> bool {
    is_staff || entry_author_id == Some(actor_user_id)
}

/// Applies an optional configured entry template (`%%content%%` placeholder)
/// to a new collaborative entry's wikitext.
pub fn apply_entry_template(template: Option<&str>, wikitext: &str) -> String {
    match template {
        Some(tpl) if !tpl.trim().is_empty() => {
            if tpl.contains("%%content%%") {
                tpl.replace("%%content%%", wikitext)
            } else {
                format!("{tpl}\n{wikitext}")
            }
        }
        _ => wikitext.to_owned(),
    }
}

/// Renders collaborative entries into a single ordered wikitext block suitable
/// for exposing inside a page module.
pub fn render_collaborative_entries_wikitext(
    entries: &[CollaborativeEntryModel],
    order: CollaborativeOrder,
    include_unapproved: bool,
) -> String {
    let mut filtered: Vec<&CollaborativeEntryModel> = entries
        .iter()
        .filter(|entry| {
            include_unapproved
                || entry.moderation_status
                    == CollaborativeModerationStatus::Approved.as_str()
        })
        .collect();

    filtered.sort_by(|a, b| match order {
        CollaborativeOrder::Asc => a
            .position
            .cmp(&b.position)
            .then_with(|| a.entry_id.cmp(&b.entry_id)),
        CollaborativeOrder::Desc => b
            .position
            .cmp(&a.position)
            .then_with(|| b.entry_id.cmp(&a.entry_id)),
    });

    filtered
        .into_iter()
        .map(|entry| entry.wikitext.as_str())
        .collect::<Vec<_>>()
        .join("\n\n----\n\n")
}

#[derive(Debug)]
pub struct CollaborativePageService;

impl CollaborativePageService {
    pub async fn configure(
        ctx: &ServiceContext<'_>,
        input: ConfigureCollaborativePageInput,
    ) -> Result<CollaborativePageConfigModel> {
        let txn = ctx.transaction();
        let existing = CollaborativePageConfig::find_by_id(input.page_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load collaborative page config", ErrorType::Page)
            })?;

        if let Some(existing) = existing {
            let mut active = existing.into_active_model();
            if let Some(tpl) = input.entry_template {
                active.entry_template = Set(Some(tpl));
            }
            if let Some(order) = input.default_order {
                active.default_order = Set(order.as_str().to_owned());
            }
            if let Some(allow_add) = input.allow_member_add {
                active.allow_member_add = Set(allow_add);
            }
            if let Some(allow_edit_others) = input.allow_edit_others {
                active.allow_edit_others = Set(allow_edit_others);
            }
            if let Some(require_mod) = input.require_moderation {
                active.require_moderation = Set(require_mod);
            }
            active.updated_at = Set(Some(now()));
            active.update(txn).await.or_raise(|| {
                Error::new(
                    "failed to update collaborative page config",
                    ErrorType::Page,
                )
            })
        } else {
            let active = collaborative_page_config::ActiveModel {
                page_id: Set(input.page_id),
                site_id: Set(input.site_id),
                entry_template: Set(input.entry_template),
                default_order: Set(input
                    .default_order
                    .unwrap_or_default()
                    .as_str()
                    .to_owned()),
                allow_member_add: Set(input.allow_member_add.unwrap_or(true)),
                allow_edit_others: Set(input.allow_edit_others.unwrap_or(false)),
                require_moderation: Set(input.require_moderation.unwrap_or(false)),
                ..Default::default()
            };
            active.insert(txn).await.or_raise(|| {
                Error::new(
                    "failed to create collaborative page config",
                    ErrorType::Page,
                )
            })
        }
    }

    pub async fn get_config(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Option<CollaborativePageConfigModel>> {
        let txn = ctx.transaction();
        CollaborativePageConfig::find_by_id(page_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load collaborative page config", ErrorType::Page)
            })
    }

    pub async fn add_entry(
        ctx: &ServiceContext<'_>,
        input: AddCollaborativeEntryInput,
    ) -> Result<CollaborativeEntryModel> {
        if input.wikitext.trim().is_empty() {
            return Err(Error::new(
                "collaborative entry wikitext cannot be empty",
                ErrorType::Page,
            )
            .into());
        }
        let txn = ctx.transaction();
        let config = CollaborativePageConfig::find_by_id(input.page_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load collaborative page config", ErrorType::Page)
            })?;

        let allow_member_add = config.as_ref().is_none_or(|c| c.allow_member_add);
        if !can_add_entry(allow_member_add, input.is_member, input.is_staff) {
            return Err(Error::new(
                "user does not have permission to add entries to this collaborative page",
                ErrorType::PermissionDenied,
            )
            .into());
        }

        let last_position = CollaborativeEntry::find()
            .filter(collaborative_entry::Column::PageId.eq(input.page_id))
            .order_by_desc(collaborative_entry::Column::Position)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to determine next collaborative entry position",
                    ErrorType::Page,
                )
            })?
            .map_or(0, |entry| entry.position);

        let rendered_wikitext = apply_entry_template(
            config.as_ref().and_then(|c| c.entry_template.as_deref()),
            &input.wikitext,
        );
        let status =
            if config.as_ref().is_some_and(|c| c.require_moderation) && !input.is_staff {
                CollaborativeModerationStatus::Pending
            } else {
                CollaborativeModerationStatus::Approved
            };

        let active = collaborative_entry::ActiveModel {
            page_id: Set(input.page_id),
            site_id: Set(input.site_id),
            author_id: Set(Some(input.author_id)),
            position: Set(last_position + 1),
            wikitext: Set(rendered_wikitext),
            moderation_status: Set(status.as_str().to_owned()),
            ..Default::default()
        };

        active.insert(txn).await.or_raise(|| {
            Error::new("failed to insert collaborative entry", ErrorType::Page)
        })
    }

    pub async fn edit_entry(
        ctx: &ServiceContext<'_>,
        input: EditCollaborativeEntryInput,
    ) -> Result<CollaborativeEntryModel> {
        if input.wikitext.trim().is_empty() {
            return Err(Error::new(
                "collaborative entry wikitext cannot be empty",
                ErrorType::Page,
            )
            .into());
        }
        let txn = ctx.transaction();
        let entry = CollaborativeEntry::find_by_id(input.entry_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load collaborative entry", ErrorType::Page)
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("collaborative entry {} not found", input.entry_id),
                    ErrorType::PageNotFound,
                )
            })?;

        let config = CollaborativePageConfig::find_by_id(entry.page_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load collaborative page config", ErrorType::Page)
            })?;
        let allow_edit_others = config.as_ref().is_some_and(|c| c.allow_edit_others);
        if !can_edit_entry(
            allow_edit_others,
            entry.author_id,
            input.actor_user_id,
            input.is_staff,
        ) {
            return Err(Error::new(
                "user does not have permission to edit this collaborative entry",
                ErrorType::PermissionDenied,
            )
            .into());
        }

        let mut active = entry.into_active_model();
        active.wikitext = Set(input.wikitext);
        if config.as_ref().is_some_and(|c| c.require_moderation) && !input.is_staff {
            active.moderation_status =
                Set(CollaborativeModerationStatus::Pending.as_str().to_owned());
        }
        active.updated_at = Set(Some(now()));
        active.updated_by_id = Set(Some(input.actor_user_id));
        active.update(txn).await.or_raise(|| {
            Error::new("failed to update collaborative entry", ErrorType::Page)
        })
    }

    pub async fn remove_entry(
        ctx: &ServiceContext<'_>,
        input: RemoveCollaborativeEntryInput,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let entry = CollaborativeEntry::find_by_id(input.entry_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load collaborative entry", ErrorType::Page)
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("collaborative entry {} not found", input.entry_id),
                    ErrorType::PageNotFound,
                )
            })?;

        if !can_remove_entry(entry.author_id, input.actor_user_id, input.is_staff) {
            return Err(Error::new(
                "members may only remove their own collaborative entries",
                ErrorType::PermissionDenied,
            )
            .into());
        }

        CollaborativeEntry::delete_by_id(input.entry_id)
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new("failed to delete collaborative entry", ErrorType::Page)
            })?;
        Ok(())
    }

    pub async fn moderate_entry(
        ctx: &ServiceContext<'_>,
        input: ModerateCollaborativeEntryInput,
    ) -> Result<CollaborativeEntryModel> {
        let txn = ctx.transaction();
        let entry = CollaborativeEntry::find_by_id(input.entry_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load collaborative entry", ErrorType::Page)
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("collaborative entry {} not found", input.entry_id),
                    ErrorType::PageNotFound,
                )
            })?;

        let mut active = entry.into_active_model();
        active.moderation_status = Set(input.status.as_str().to_owned());
        active.moderated_by_id = Set(Some(input.moderator_user_id));
        active.moderated_at = Set(Some(now()));
        active.moderation_note = Set(input.note);
        active.update(txn).await.or_raise(|| {
            Error::new("failed to moderate collaborative entry", ErrorType::Page)
        })
    }

    pub async fn list_entries(
        ctx: &ServiceContext<'_>,
        input: ListCollaborativeEntriesInput,
    ) -> Result<Vec<CollaborativeEntryModel>> {
        let txn = ctx.transaction();
        let order = match input.order {
            Some(order) => order,
            None => CollaborativePageConfig::find_by_id(input.page_id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load collaborative page config",
                        ErrorType::Page,
                    )
                })?
                .map_or(CollaborativeOrder::Asc, |cfg| {
                    CollaborativeOrder::parse(&cfg.default_order)
                }),
        };

        let mut cond =
            Condition::all().add(collaborative_entry::Column::PageId.eq(input.page_id));
        if !input.include_unapproved {
            cond = cond.add(
                collaborative_entry::Column::ModerationStatus
                    .eq(CollaborativeModerationStatus::Approved.as_str()),
            );
        }

        let query = CollaborativeEntry::find().filter(cond);
        let query = match order {
            CollaborativeOrder::Asc => query
                .order_by_asc(collaborative_entry::Column::Position)
                .order_by_asc(collaborative_entry::Column::EntryId),
            CollaborativeOrder::Desc => query
                .order_by_desc(collaborative_entry::Column::Position)
                .order_by_desc(collaborative_entry::Column::EntryId),
        };

        query.all(txn).await.or_raise(|| {
            Error::new("failed to list collaborative entries", ErrorType::Page)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_database::TestDatabase;
    use time::OffsetDateTime;

    fn moderated_config() -> CollaborativePageConfigModel {
        CollaborativePageConfigModel {
            page_id: 10,
            site_id: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            entry_template: Some("[[div]]%%content%%[[/div]]".to_owned()),
            default_order: " DESC ".to_owned(),
            allow_member_add: true,
            allow_edit_others: false,
            require_moderation: true,
        }
    }

    fn sample_entry(
        entry_id: i64,
        position: i64,
        wikitext: &str,
        status: &str,
    ) -> CollaborativeEntryModel {
        CollaborativeEntryModel {
            entry_id,
            page_id: 10,
            site_id: 1,
            author_id: Some(42),
            created_at: now(),
            updated_at: None,
            updated_by_id: None,
            position,
            wikitext: wikitext.to_owned(),
            moderation_status: status.to_owned(),
            moderated_by_id: None,
            moderated_at: None,
            moderation_note: None,
        }
    }

    #[test]
    fn enforces_member_add_edit_others_and_own_only_remove_rules() {
        assert!(can_add_entry(true, true, false));
        assert!(!can_add_entry(true, false, false));
        assert!(!can_add_entry(false, true, false));
        assert!(can_add_entry(false, false, true));

        assert!(can_edit_entry(false, Some(7), 7, false));
        assert!(!can_edit_entry(false, Some(7), 8, false));
        assert!(can_edit_entry(true, Some(7), 8, false));
        assert!(can_edit_entry(false, Some(7), 8, true));

        assert!(can_remove_entry(Some(7), 7, false));
        assert!(!can_remove_entry(Some(7), 8, false));
        assert!(can_remove_entry(Some(7), 8, true));
    }

    #[test]
    fn applies_entry_template_and_orders_most_recent_last_by_default() {
        assert_eq!(
            apply_entry_template(Some("**Entry:** %%content%%"), "Test log"),
            "**Entry:** Test log"
        );
        assert_eq!(apply_entry_template(None, "Plain log"), "Plain log");

        let entries = vec![
            sample_entry(2, 2, "Second", "approved"),
            sample_entry(3, 3, "Pending", "pending"),
            sample_entry(1, 1, "First", "approved"),
        ];
        assert_eq!(
            render_collaborative_entries_wikitext(
                &entries,
                CollaborativeOrder::default(),
                false,
            ),
            "First\n\n----\n\nSecond"
        );
        assert_eq!(
            render_collaborative_entries_wikitext(
                &entries,
                CollaborativeOrder::Desc,
                false,
            ),
            "Second\n\n----\n\nFirst"
        );
    }
    #[test]
    fn templates_without_a_placeholder_go_above_the_entry() {
        for (template, expected) in [("++ Log", "++ Log\nText"), ("  ", "Text")] {
            assert_eq!(apply_entry_template(Some(template), "Text"), expected);
        }
    }

    #[test]
    fn entries_at_the_same_position_are_ordered_by_id() {
        let entries = [
            sample_entry(2, 1, "Later", "approved"),
            sample_entry(1, 1, "Earlier", "rejected"),
        ];
        for (order, expected) in [
            (CollaborativeOrder::Asc, "Earlier\n\n----\n\nLater"),
            (CollaborativeOrder::Desc, "Later\n\n----\n\nEarlier"),
        ] {
            let rendered = render_collaborative_entries_wikitext(&entries, order, true);
            assert_eq!(rendered, expected);
        }
    }

    #[tokio::test]
    async fn a_page_without_a_config_gets_one_with_the_defaults() {
        let runtime = TestDatabase::new()
            .rows(
                "INSERT INTO \"collaborative_page_config\"",
                [moderated_config()],
            )
            .start()
            .await;
        let configure = async |ctx: &ServiceContext<'_>| {
            let input = ConfigureCollaborativePageInput {
                site_id: 1,
                page_id: 10,
                entry_template: None,
                default_order: None,
                allow_member_add: None,
                allow_edit_others: None,
                require_moderation: None,
            };
            CollaborativePageService::configure(ctx, input).await
        };
        let saved = configure(&runtime.ctx()).await.unwrap();
        assert_eq!(saved, moderated_config());
        let defaults = "(10, 1, NULL, 'asc', TRUE, FALSE, FALSE)";
        assert_eq!(runtime.count(["INSERT INTO", defaults]), 1);
        let failed = runtime.assert_every_failure_is_reported(configure).await;
        assert_eq!(failed, 2);
    }

    #[tokio::test]
    async fn configuring_again_changes_only_the_given_settings() {
        let runtime = TestDatabase::new()
            .rows("FROM \"collaborative_page_config\"", [moderated_config()])
            .rows("UPDATE \"collaborative_page_config\"", [moderated_config()])
            .start()
            .await;
        let unchanged = ConfigureCollaborativePageInput {
            site_id: 1,
            page_id: 10,
            entry_template: None,
            default_order: None,
            allow_member_add: None,
            allow_edit_others: None,
            require_moderation: None,
        };
        let changed = ConfigureCollaborativePageInput {
            entry_template: Some("Entry".to_owned()),
            default_order: Some(CollaborativeOrder::Desc),
            allow_member_add: Some(false),
            allow_edit_others: Some(true),
            require_moderation: Some(false),
            ..unchanged.clone()
        };
        for (input, written) in [(unchanged, 0), (changed, 1)] {
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    CollaborativePageService::configure(ctx, input.clone()).await
                })
                .await;
            assert_eq!(failed, 2);
            assert_eq!(runtime.count(["UPDATE", "\"updated_at\" = "]), 1);
            for setting in [
                "\"entry_template\" = 'Entry'",
                "\"default_order\" = 'desc'",
                "\"allow_member_add\" = FALSE",
                "\"allow_edit_others\" = TRUE",
                "\"require_moderation\" = FALSE",
            ] {
                assert_eq!(runtime.count(["UPDATE", setting]), written, "{setting}");
            }
        }
    }

    #[tokio::test]
    async fn a_page_config_is_read_by_page() {
        let runtime = TestDatabase::new()
            .rows(
                ["FROM \"collaborative_page_config\"", "\"page_id\" = 10"],
                [moderated_config()],
            )
            .start()
            .await;
        let ctx = runtime.ctx();
        for (page_id, expected) in [(10, Some(moderated_config())), (11, None)] {
            let config = CollaborativePageService::get_config(&ctx, page_id).await;
            assert_eq!(config.unwrap(), expected);
        }
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                CollaborativePageService::get_config(ctx, 10).await
            })
            .await;
        assert_eq!(failed, 1);
    }

    fn new_entry(is_member: bool, is_staff: bool) -> AddCollaborativeEntryInput {
        AddCollaborativeEntryInput {
            site_id: 1,
            page_id: 10,
            author_id: 42,
            wikitext: "Log".to_owned(),
            is_member,
            is_staff,
        }
    }

    #[tokio::test]
    async fn a_new_entry_goes_last_and_waits_for_approval_only_when_moderated() {
        let last = sample_entry(3, 4, "Last", "approved");
        let configured = Some(moderated_config());
        for (config, last, is_staff, inserted) in [
            (
                configured.clone(),
                Some(last.clone()),
                false,
                "(10, 1, 42, 5, '[[div]]Log[[/div]]', 'pending')",
            ),
            (
                configured,
                Some(last),
                true,
                "(10, 1, 42, 5, '[[div]]Log[[/div]]', 'approved')",
            ),
            (None, None, false, "(10, 1, 42, 1, 'Log', 'approved')"),
        ] {
            let saved = sample_entry(5, 5, "Saved", "approved");
            let runtime = TestDatabase::new()
                .rows("FROM \"collaborative_page_config\"", config)
                .rows("FROM \"collaborative_entry\"", last)
                .rows("INSERT INTO \"collaborative_entry\"", [saved.clone()])
                .start()
                .await;
            let add = async |ctx: &ServiceContext<'_>| {
                let input = new_entry(true, is_staff);
                CollaborativePageService::add_entry(ctx, input).await
            };
            assert_eq!(add(&runtime.ctx()).await.unwrap(), saved);
            assert_eq!(runtime.count(["INSERT INTO", inserted]), 1, "{inserted}");
            let newest = ["\"page_id\" = 10", "\"position\" DESC"];
            assert_eq!(runtime.count(newest), 1);
            assert_eq!(runtime.assert_every_failure_is_reported(add).await, 3);
        }
    }

    #[tokio::test]
    async fn blank_entries_and_entries_by_outsiders_are_refused() {
        let blank = AddCollaborativeEntryInput {
            wikitext: " \n".to_owned(),
            ..new_entry(true, true)
        };
        for (input, expected) in [
            (blank, ErrorType::Page),
            (new_entry(false, false), ErrorType::PermissionDenied),
        ] {
            let runtime = TestDatabase::new().start().await;
            let added = CollaborativePageService::add_entry(&runtime.ctx(), input).await;
            assert_eq!(added.unwrap_err().error_type, expected);
            assert_eq!(runtime.count("INSERT INTO"), 0);
        }
    }

    fn database_with_an_entry() -> TestDatabase {
        let entry = || sample_entry(2, 1, "Text", "approved");
        TestDatabase::new()
            .rows(
                ["SELECT", "FROM \"collaborative_entry\"", "\"entry_id\" = 2"],
                [entry()],
            )
            .rows("UPDATE \"collaborative_entry\"", [entry()])
            .affects("DELETE FROM \"collaborative_entry\"", 1)
    }

    fn edit(
        entry_id: i64,
        actor_user_id: i64,
        text: &str,
    ) -> EditCollaborativeEntryInput {
        EditCollaborativeEntryInput {
            entry_id,
            actor_user_id,
            wikitext: text.to_owned(),
            is_staff: false,
        }
    }

    #[tokio::test]
    async fn an_author_edits_their_own_entry() {
        let runtime = database_with_an_entry().start().await;
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                CollaborativePageService::edit_entry(ctx, edit(2, 42, "Edited")).await
            })
            .await;
        assert_eq!(failed, 3);
        let update = [
            "UPDATE \"collaborative_entry\"",
            "\"wikitext\" = 'Edited'",
            "\"updated_by_id\" = 42",
            "\"entry_id\" = 2",
        ];
        assert_eq!(runtime.count(update), 1);
    }

    #[tokio::test]
    async fn editing_a_moderated_entry_resets_non_staff_edits_to_pending() {
        let entry = sample_entry(2, 1, "Text", "approved");
        for (config, is_staff, pending) in [
            (Some(moderated_config()), false, true),
            (Some(moderated_config()), true, false),
            (None, false, false),
        ] {
            let runtime = TestDatabase::new()
                .rows(
                    ["SELECT", "FROM \"collaborative_entry\"", "\"entry_id\" = 2"],
                    [entry.clone()],
                )
                .rows("FROM \"collaborative_page_config\"", config)
                .rows("UPDATE \"collaborative_entry\"", [entry.clone()])
                .start()
                .await;
            let mut input = edit(2, 42, "Edited");
            input.is_staff = is_staff;
            CollaborativePageService::edit_entry(&runtime.ctx(), input)
                .await
                .unwrap();
            assert_eq!(
                runtime.count([
                    "UPDATE \"collaborative_entry\"",
                    "\"moderation_status\" = 'pending'",
                ]),
                usize::from(pending),
            );
        }
    }

    #[tokio::test]
    async fn an_edit_that_is_blank_misplaced_or_by_someone_else_is_refused() {
        for (input, expected) in [
            (edit(2, 42, " "), ErrorType::Page),
            (edit(3, 42, "Edited"), ErrorType::PageNotFound),
            (edit(2, 43, "Edited"), ErrorType::PermissionDenied),
        ] {
            let runtime = database_with_an_entry().start().await;
            let ctx = runtime.ctx();
            let edited = CollaborativePageService::edit_entry(&ctx, input).await;
            assert_eq!(edited.unwrap_err().error_type, expected);
            assert_eq!(runtime.count("UPDATE"), 0);
        }
    }

    #[tokio::test]
    async fn only_the_author_or_staff_removes_an_entry() {
        let remove = |entry_id, actor_user_id, is_staff| RemoveCollaborativeEntryInput {
            entry_id,
            actor_user_id,
            is_staff,
        };
        let deleted = ["DELETE FROM \"collaborative_entry\"", "\"entry_id\" = 2"];
        for input in [remove(2, 42, false), remove(2, 43, true)] {
            let runtime = database_with_an_entry().start().await;
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    CollaborativePageService::remove_entry(ctx, input.clone()).await
                })
                .await;
            assert_eq!(failed, 2);
            assert_eq!(runtime.count(deleted), 1);
        }
        for (input, expected) in [
            (remove(3, 42, false), ErrorType::PageNotFound),
            (remove(2, 43, false), ErrorType::PermissionDenied),
        ] {
            let runtime = database_with_an_entry().start().await;
            let ctx = runtime.ctx();
            let removed = CollaborativePageService::remove_entry(&ctx, input).await;
            assert_eq!(removed.unwrap_err().error_type, expected);
            assert_eq!(runtime.count("DELETE"), 0);
        }
    }

    #[tokio::test]
    async fn moderating_records_the_decision_and_who_made_it() {
        let moderate = |entry_id| ModerateCollaborativeEntryInput {
            entry_id,
            moderator_user_id: 9,
            status: CollaborativeModerationStatus::Rejected,
            note: Some("Off topic".to_owned()),
        };
        let runtime = database_with_an_entry().start().await;
        let missing =
            CollaborativePageService::moderate_entry(&runtime.ctx(), moderate(3)).await;
        assert_eq!(missing.unwrap_err().error_type, ErrorType::PageNotFound);

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                CollaborativePageService::moderate_entry(ctx, moderate(2)).await
            })
            .await;
        assert_eq!(failed, 2);
        let update = [
            "UPDATE \"collaborative_entry\"",
            "\"moderation_status\" = 'rejected'",
            "\"moderated_by_id\" = 9",
            "\"moderation_note\" = 'Off topic'",
        ];
        assert_eq!(runtime.count(update), 1);
    }

    #[tokio::test]
    async fn listing_uses_the_asked_order_then_the_configured_one() {
        let approved_only = "\"moderation_status\" = 'approved'";
        let ascending = CollaborativePageConfigModel {
            default_order: "asc".to_owned(),
            ..moderated_config()
        };
        for (config, order, include_unapproved, direction, statements) in [
            (None, None, false, "ASC", 2),
            (Some(moderated_config()), None, true, "DESC", 2),
            (Some(ascending), None, true, "ASC", 2),
            (None, Some(CollaborativeOrder::Desc), false, "DESC", 1),
            (None, Some(CollaborativeOrder::Asc), true, "ASC", 1),
        ] {
            let entry = sample_entry(2, 1, "Text", "approved");
            let runtime = TestDatabase::new()
                .rows("FROM \"collaborative_page_config\"", config)
                .rows("FROM \"collaborative_entry\"", [entry.clone()])
                .start()
                .await;
            let list = async |ctx: &ServiceContext<'_>| {
                let input = ListCollaborativeEntriesInput {
                    page_id: 10,
                    order,
                    include_unapproved,
                };
                CollaborativePageService::list_entries(ctx, input).await
            };
            assert_eq!(list(&runtime.ctx()).await.unwrap(), [entry]);
            let position = format!("\"position\" {direction}");
            let id = format!("\"entry_id\" {direction}");
            assert_eq!(runtime.count([position.as_str(), id.as_str()]), 1);
            let filtered = runtime.count(approved_only);
            assert_eq!(filtered, usize::from(!include_unapproved));
            let failed = runtime.assert_every_failure_is_reported(list).await;
            assert_eq!(failed, statements);
        }
    }
}
