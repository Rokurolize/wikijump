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
}
