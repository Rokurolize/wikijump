use super::structs::{
    LinkTranslationInput, ListOutdatedTranslationsInput, ListTranslationsForSourceInput,
    MarkTranslationSyncedInput, NotifyTranslationChangeInput, OutdatedTranslationSummary,
    TranslationChangeKind, TranslationLinkSummary, UnlinkTranslationInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::Entity as PageRevision;
use crate::models::page_translation_link::{
    self, ActiveModel as TranslationLinkActiveModel, Entity as PageTranslationLink,
    Model as TranslationLinkModel,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::notification::{
    CreateNotification, NotificationKind, NotificationService,
};
use crate::utils::now;
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, EntityTrait, QueryFilter, QueryOrder,
};
use std::net::{IpAddr, Ipv4Addr};

#[derive(Debug)]
pub struct TranslationService;

pub fn is_translation_outdated(
    synced_source_revision_id: Option<i64>,
    current_source_revision_id: Option<i64>,
) -> bool {
    match (synced_source_revision_id, current_source_revision_id) {
        (Some(synced), Some(current)) => current != synced,
        (None, Some(_)) => true,
        (_, None) => false,
    }
}

pub fn translation_change_notification_title(
    source_page_slug: &str,
    change_kind: TranslationChangeKind,
) -> String {
    match change_kind {
        TranslationChangeKind::Edited => {
            format!("Translated source page updated: {source_page_slug}")
        }
        TranslationChangeKind::Moved => {
            format!("Translated source page moved: {source_page_slug}")
        }
        TranslationChangeKind::Deleted => {
            format!("Translated source page deleted: {source_page_slug}")
        }
    }
}

pub fn translation_change_notification_body(
    source_page_slug: &str,
    target_page_slug: &str,
    source_revision_id: Option<i64>,
    change_kind: TranslationChangeKind,
) -> String {
    let action = match change_kind {
        TranslationChangeKind::Edited => "was edited",
        TranslationChangeKind::Moved => "was moved",
        TranslationChangeKind::Deleted => "was deleted",
    };
    match source_revision_id {
        Some(rev) => format!(
            "Source page '{source_page_slug}' {action} (revision {rev}). Translation '{target_page_slug}' may need review."
        ),
        None => format!(
            "Source page '{source_page_slug}' {action}. Translation '{target_page_slug}' may need review."
        ),
    }
}

impl From<TranslationLinkModel> for TranslationLinkSummary {
    fn from(model: TranslationLinkModel) -> Self {
        Self {
            translation_link_id: model.translation_link_id,
            source_site_id: model.source_site_id,
            source_page_id: model.source_page_id,
            target_site_id: model.target_site_id,
            target_page_id: model.target_page_id,
            synced_source_revision_id: model.synced_source_revision_id,
            last_source_change_at: model.last_source_change_at,
            last_notified_at: model.last_notified_at,
            created_at: model.created_at,
        }
    }
}

impl TranslationService {
    pub async fn link_translation(
        ctx: &ServiceContext<'_>,
        input: LinkTranslationInput,
    ) -> Result<TranslationLinkSummary> {
        if input.source_page_id == input.target_page_id {
            return Err(Error::new(
                "a page cannot be linked as a translation of itself",
                ErrorType::Request,
            )
            .into());
        }

        let source_page = Page::find_by_id(input.source_page_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up source page", ErrorType::DatabaseQuery)
            })?
            .ok_or_else(|| {
                Error::new("source page not found", ErrorType::PageNotFound)
            })?;

        let synced_rev = input
            .synced_source_revision_id
            .or(source_page.latest_revision_id);

        let active = TranslationLinkActiveModel {
            translation_link_id: ActiveValue::NotSet,
            source_site_id: ActiveValue::Set(input.source_site_id),
            source_page_id: ActiveValue::Set(input.source_page_id),
            target_site_id: ActiveValue::Set(input.target_site_id),
            target_page_id: ActiveValue::Set(input.target_page_id),
            synced_source_revision_id: ActiveValue::Set(synced_rev),
            last_source_change_at: ActiveValue::Set(None),
            last_notified_at: ActiveValue::Set(None),
            created_at: ActiveValue::Set(now()),
        };

        PageTranslationLink::insert(active)
            .on_conflict(
                OnConflict::columns([
                    page_translation_link::Column::SourcePageId,
                    page_translation_link::Column::TargetPageId,
                ])
                .update_columns([
                    page_translation_link::Column::SourceSiteId,
                    page_translation_link::Column::TargetSiteId,
                    page_translation_link::Column::SyncedSourceRevisionId,
                ])
                .to_owned(),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to upsert translation link",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let model = PageTranslationLink::find()
            .filter(page_translation_link::Column::SourcePageId.eq(input.source_page_id))
            .filter(page_translation_link::Column::TargetPageId.eq(input.target_page_id))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to reload translation link",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    "translation link missing after upsert",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(model.into())
    }

    pub async fn unlink_translation(
        ctx: &ServiceContext<'_>,
        input: UnlinkTranslationInput,
    ) -> Result<bool> {
        let result = PageTranslationLink::delete_many()
            .filter(page_translation_link::Column::SourcePageId.eq(input.source_page_id))
            .filter(page_translation_link::Column::TargetPageId.eq(input.target_page_id))
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to unlink translation", ErrorType::DatabaseQuery)
            })?;
        Ok(result.rows_affected > 0)
    }

    pub async fn list_translations_for_source(
        ctx: &ServiceContext<'_>,
        input: ListTranslationsForSourceInput,
    ) -> Result<Vec<TranslationLinkSummary>> {
        let rows = PageTranslationLink::find()
            .filter(page_translation_link::Column::SourcePageId.eq(input.source_page_id))
            .order_by_asc(page_translation_link::Column::TranslationLinkId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to list translation links", ErrorType::DatabaseQuery)
            })?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn list_outdated_translations(
        ctx: &ServiceContext<'_>,
        input: ListOutdatedTranslationsInput,
    ) -> Result<Vec<OutdatedTranslationSummary>> {
        let links = PageTranslationLink::find()
            .filter(page_translation_link::Column::TargetSiteId.eq(input.target_site_id))
            .order_by_desc(page_translation_link::Column::LastSourceChangeAt)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list target site translation links",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let mut results = Vec::new();
        for link in links {
            let source_page = Page::find_by_id(link.source_page_id)
                .one(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new("failed to load source page", ErrorType::DatabaseQuery)
                })?;
            let target_page = Page::find_by_id(link.target_page_id)
                .one(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new("failed to load target page", ErrorType::DatabaseQuery)
                })?;
            let (Some(source_page), Some(target_page)) = (source_page, target_page)
            else {
                continue;
            };
            let outdated = is_translation_outdated(
                link.synced_source_revision_id,
                source_page.latest_revision_id,
            );
            if outdated {
                results.push(OutdatedTranslationSummary {
                    translation_link_id: link.translation_link_id,
                    source_site_id: link.source_site_id,
                    source_page_id: link.source_page_id,
                    source_page_slug: source_page.slug,
                    target_site_id: link.target_site_id,
                    target_page_id: link.target_page_id,
                    target_page_slug: target_page.slug,
                    synced_source_revision_id: link.synced_source_revision_id,
                    current_source_revision_id: source_page.latest_revision_id,
                    is_outdated: true,
                    last_source_change_at: link.last_source_change_at,
                    last_notified_at: link.last_notified_at,
                });
            }
        }

        Ok(results)
    }

    pub async fn mark_translation_synced(
        ctx: &ServiceContext<'_>,
        input: MarkTranslationSyncedInput,
    ) -> Result<TranslationLinkSummary> {
        let existing = PageTranslationLink::find_by_id(input.translation_link_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load translation link", ErrorType::DatabaseQuery)
            })?
            .ok_or_else(|| {
                Error::new("translation link not found", ErrorType::PageNotFound)
            })?;

        let mut active: TranslationLinkActiveModel = existing.into();
        active.synced_source_revision_id =
            ActiveValue::Set(Some(input.synced_source_revision_id));
        let updated = active.update(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to update translation sync state",
                ErrorType::DatabaseQuery,
            )
        })?;
        Ok(updated.into())
    }

    pub async fn notify_source_changed(
        ctx: &ServiceContext<'_>,
        input: NotifyTranslationChangeInput,
    ) -> Result<usize> {
        let links = PageTranslationLink::find()
            .filter(page_translation_link::Column::SourcePageId.eq(input.source_page_id))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query translation links for changed source page",
                    ErrorType::DatabaseQuery,
                )
            })?;

        if links.is_empty() {
            return Ok(0);
        }

        let timestamp = now();
        let mut notified_count = 0;

        for link in links {
            let target_page = Page::find()
                .filter(page::Column::PageId.eq(link.target_page_id))
                .one(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load target translation page",
                        ErrorType::DatabaseQuery,
                    )
                })?;

            let target_slug = target_page
                .as_ref()
                .map(|p| p.slug.clone())
                .unwrap_or_else(|| format!("page-{}", link.target_page_id));

            let mut active: TranslationLinkActiveModel = link.clone().into();
            active.last_source_change_at = ActiveValue::Set(Some(timestamp));
            active.last_notified_at = ActiveValue::Set(Some(timestamp));
            active.update(ctx.transaction()).await.or_raise(|| {
                Error::new(
                    "failed to stamp translation notification",
                    ErrorType::DatabaseQuery,
                )
            })?;

            AuditService::log(
                ctx,
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                AuditEvent::TranslationSourceChanged {
                    user_id: input.actor_user_id,
                    source_site_id: input.source_site_id,
                    source_page_id: input.source_page_id,
                    target_site_id: link.target_site_id,
                    target_page_id: link.target_page_id,
                    source_revision_id: input.source_revision_id,
                    change_kind: input.change_kind.as_str(),
                },
            )
            .await?;

            let recipient_user_id = match target_page
                .as_ref()
                .and_then(|page| page.latest_revision_id)
            {
                Some(rev_id) => PageRevision::find_by_id(rev_id)
                    .one(ctx.transaction())
                    .await
                    .ok()
                    .flatten()
                    .map(|rev| rev.user_id),
                None => None,
            };

            if let Some(recipient_user_id) = recipient_user_id {
                let _ = NotificationService::create(
                    ctx,
                    CreateNotification {
                        user_id: recipient_user_id,
                        site_id: Some(link.target_site_id),
                        kind: NotificationKind::TranslationSourceChanged,
                        title: translation_change_notification_title(
                            &input.source_page_slug,
                            input.change_kind,
                        ),
                        body: translation_change_notification_body(
                            &input.source_page_slug,
                            &target_slug,
                            input.source_revision_id,
                            input.change_kind,
                        ),
                        url: Some(format!("/{target_slug}")),
                        actor_user_id: input.actor_user_id,
                        forum_thread_id: None,
                        forum_post_id: None,
                    },
                )
                .await;
            }

            notified_count += 1;
        }

        Ok(notified_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_outdated_translations() {
        assert!(!is_translation_outdated(Some(10), Some(10)));
        assert!(is_translation_outdated(Some(10), Some(11)));
        assert!(is_translation_outdated(None, Some(1)));
        assert!(!is_translation_outdated(Some(10), None));
        assert!(!is_translation_outdated(None, None));
    }

    #[test]
    fn formats_translation_change_notifications() {
        assert_eq!(
            translation_change_notification_title(
                "scp-173",
                TranslationChangeKind::Edited
            ),
            "Translated source page updated: scp-173"
        );
        assert_eq!(
            translation_change_notification_title(
                "scp-173",
                TranslationChangeKind::Moved
            ),
            "Translated source page moved: scp-173"
        );
        assert_eq!(
            translation_change_notification_title(
                "scp-173",
                TranslationChangeKind::Deleted
            ),
            "Translated source page deleted: scp-173"
        );
        assert_eq!(
            translation_change_notification_body(
                "scp-173",
                "scp-173-jp",
                Some(42),
                TranslationChangeKind::Edited
            ),
            "Source page 'scp-173' was edited (revision 42). Translation 'scp-173-jp' may need review."
        );
        assert_eq!(
            translation_change_notification_body(
                "scp-173",
                "scp-173-jp",
                None,
                TranslationChangeKind::Deleted
            ),
            "Source page 'scp-173' was deleted. Translation 'scp-173-jp' may need review."
        );
    }
}
