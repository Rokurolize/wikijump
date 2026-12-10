/*
 * services/page/operations_check.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{page, page_category, site};
use crate::services::ServiceContext;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum WikiOperationKind {
    CreatePage,
    ReadPage,
    EditPage,
    MovePage,
    DeleteAndRestorePage,
    RevisionHistoryAndRollback,
    Tags,
    ParentHierarchy,
    PageLocks,
    VotingAndRating,
    FilesAndAttachments,
    WatchAndStar,
    Attributions,
    TranslationsAndInterwiki,
    DiscussionAndComments,
    MetaTags,
    Drafts,
    SearchAndQuery,
}

impl WikiOperationKind {
    pub const ALL: &'static [WikiOperationKind] = &[
        WikiOperationKind::CreatePage,
        WikiOperationKind::ReadPage,
        WikiOperationKind::EditPage,
        WikiOperationKind::MovePage,
        WikiOperationKind::DeleteAndRestorePage,
        WikiOperationKind::RevisionHistoryAndRollback,
        WikiOperationKind::Tags,
        WikiOperationKind::ParentHierarchy,
        WikiOperationKind::PageLocks,
        WikiOperationKind::VotingAndRating,
        WikiOperationKind::FilesAndAttachments,
        WikiOperationKind::WatchAndStar,
        WikiOperationKind::Attributions,
        WikiOperationKind::TranslationsAndInterwiki,
        WikiOperationKind::DiscussionAndComments,
        WikiOperationKind::MetaTags,
        WikiOperationKind::Drafts,
        WikiOperationKind::SearchAndQuery,
    ];

    pub fn rpc_methods(self) -> &'static [&'static str] {
        match self {
            WikiOperationKind::CreatePage => &["page_create"],
            WikiOperationKind::ReadPage => &["page_get", "view_page"],
            WikiOperationKind::EditPage => &["page_edit"],
            WikiOperationKind::MovePage => &["page_move"],
            WikiOperationKind::DeleteAndRestorePage => &["page_delete", "page_restore"],
            WikiOperationKind::RevisionHistoryAndRollback => {
                &["page_revision_list", "page_rollback", "page_undo"]
            }
            WikiOperationKind::Tags => &["tag_update_page", "site_tag_list"],
            WikiOperationKind::ParentHierarchy => &["parent_set", "parent_get_graph"],
            WikiOperationKind::PageLocks => &["page_lock_create", "page_lock_remove"],
            WikiOperationKind::VotingAndRating => &["vote_create", "vote_delete"],
            WikiOperationKind::FilesAndAttachments => &["file_upload", "file_list"],
            WikiOperationKind::WatchAndStar => &["page_watch_create", "page_star_create"],
            WikiOperationKind::Attributions => {
                &["page_attribution_get_page", "page_attribution_update"]
            }
            WikiOperationKind::TranslationsAndInterwiki => &[
                "page_translation_get",
                "page_translation_set",
                "page_translation_remove",
            ],
            WikiOperationKind::DiscussionAndComments => {
                &["forum_thread_get", "forum_post_create"]
            }
            WikiOperationKind::MetaTags => &["page_meta_tag_set", "page_meta_tag_list"],
            WikiOperationKind::Drafts => &["page_draft_save", "page_draft_get"],
            WikiOperationKind::SearchAndQuery => &["page_query", "search_pages"],
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WikiOperationStatus {
    Ready,
    Degraded,
    Unavailable,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikiOperationCheckResult {
    pub operation: WikiOperationKind,
    pub status: WikiOperationStatus,
    pub rpc_methods: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikiOperationsReport {
    pub site_id: i64,
    pub site_slug: String,
    pub active_page_count: u64,
    pub pages_missing_latest_revision: u64,
    pub category_count: u64,
    pub forum_enabled: bool,
    pub all_ready: bool,
    pub ready_count: usize,
    pub degraded_count: usize,
    pub unavailable_count: usize,
    pub operations: Vec<WikiOperationCheckResult>,
}

#[derive(Debug, Clone, Copy)]
pub struct SiteOperationsSnapshot {
    pub site_id: i64,
    pub active_page_count: u64,
    pub pages_missing_latest_revision: u64,
    pub category_count: u64,
    pub forum_enabled: bool,
}

pub fn evaluate_wiki_operations(
    site_slug: String,
    snapshot: SiteOperationsSnapshot,
) -> WikiOperationsReport {
    let mut operations = Vec::with_capacity(WikiOperationKind::ALL.len());
    let mut ready_count = 0;
    let mut degraded_count = 0;
    let mut unavailable_count = 0;

    for &operation in WikiOperationKind::ALL {
        let (status, detail) = match operation {
            WikiOperationKind::CreatePage if snapshot.category_count == 0 => (
                WikiOperationStatus::Unavailable,
                Some(String::from("site has no page categories configured")),
            ),
            WikiOperationKind::ReadPage
            | WikiOperationKind::RevisionHistoryAndRollback
                if snapshot.pages_missing_latest_revision > 0 =>
            {
                (
                    WikiOperationStatus::Degraded,
                    Some(format!(
                        "{} active page(s) lack a latest_revision_id",
                        snapshot.pages_missing_latest_revision
                    )),
                )
            }
            WikiOperationKind::DiscussionAndComments if !snapshot.forum_enabled => (
                WikiOperationStatus::Degraded,
                Some(String::from("site forum is currently disabled")),
            ),
            _ => (WikiOperationStatus::Ready, None),
        };

        match status {
            WikiOperationStatus::Ready => ready_count += 1,
            WikiOperationStatus::Degraded => degraded_count += 1,
            WikiOperationStatus::Unavailable => unavailable_count += 1,
        }

        operations.push(WikiOperationCheckResult {
            operation,
            status,
            rpc_methods: operation
                .rpc_methods()
                .iter()
                .map(|method| (*method).to_owned())
                .collect(),
            detail,
        });
    }

    WikiOperationsReport {
        site_id: snapshot.site_id,
        site_slug,
        active_page_count: snapshot.active_page_count,
        pages_missing_latest_revision: snapshot.pages_missing_latest_revision,
        category_count: snapshot.category_count,
        forum_enabled: snapshot.forum_enabled,
        all_ready: degraded_count == 0 && unavailable_count == 0,
        ready_count,
        degraded_count,
        unavailable_count,
        operations,
    }
}

#[derive(Debug)]
pub struct WikiOperationsCheckService;

impl WikiOperationsCheckService {
    pub async fn check_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<WikiOperationsReport> {
        let txn = ctx.transaction();
        let site_model = site::Entity::find_by_id(site_id)
            .filter(site::Column::DeletedAt.is_null())
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site for wiki operations check",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("site ID {site_id} not found"),
                    ErrorType::SiteNotFound,
                )
            })?;

        let active_page_count = page::Entity::find()
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::DeletedAt.is_null())
            .count(txn)
            .await
            .or_raise(|| {
                Error::new("failed to count active pages", ErrorType::DatabaseQuery)
            })?;

        let pages_missing_latest_revision = page::Entity::find()
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::DeletedAt.is_null())
            .filter(page::Column::LatestRevisionId.is_null())
            .count(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to count pages missing latest_revision_id",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let category_count = page_category::Entity::find()
            .filter(page_category::Column::SiteId.eq(site_id))
            .count(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to count site page categories",
                    ErrorType::DatabaseQuery,
                )
            })?;

        Ok(evaluate_wiki_operations(
            site_model.slug,
            SiteOperationsSnapshot {
                site_id,
                active_page_count,
                pages_missing_latest_revision,
                category_count,
                forum_enabled: site_model.forum_enabled,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SiteOperationsSnapshot, WikiOperationKind, WikiOperationStatus,
        evaluate_wiki_operations,
    };
    use std::collections::HashSet;

    #[test]
    fn all_stage1_operations_are_unique_and_have_rpc_methods() {
        let mut seen = HashSet::new();
        for &op in WikiOperationKind::ALL {
            assert!(seen.insert(op), "duplicate operation {op:?}");
            assert!(
                !op.rpc_methods().is_empty(),
                "operation {op:?} must list at least one RPC method"
            );
        }
        assert_eq!(WikiOperationKind::ALL.len(), 18);
    }

    #[test]
    fn healthy_site_reports_all_operations_ready() {
        let report = evaluate_wiki_operations(
            String::from("scp-wiki"),
            SiteOperationsSnapshot {
                site_id: 1,
                active_page_count: 100,
                pages_missing_latest_revision: 0,
                category_count: 3,
                forum_enabled: true,
            },
        );
        assert!(report.all_ready);
        assert_eq!(report.ready_count, WikiOperationKind::ALL.len());
        assert_eq!(report.degraded_count, 0);
        assert_eq!(report.unavailable_count, 0);
    }

    #[test]
    fn flags_missing_categories_missing_revisions_and_disabled_forum() {
        let report = evaluate_wiki_operations(
            String::from("broken-site"),
            SiteOperationsSnapshot {
                site_id: 2,
                active_page_count: 5,
                pages_missing_latest_revision: 2,
                category_count: 0,
                forum_enabled: false,
            },
        );
        assert!(!report.all_ready);
        assert_eq!(report.unavailable_count, 1);
        assert_eq!(report.degraded_count, 3);
        assert_eq!(
            report
                .operations
                .iter()
                .find(|r| r.operation == WikiOperationKind::CreatePage)
                .unwrap()
                .status,
            WikiOperationStatus::Unavailable
        );
        assert_eq!(
            report
                .operations
                .iter()
                .find(|r| r.operation == WikiOperationKind::DiscussionAndComments)
                .unwrap()
                .status,
            WikiOperationStatus::Degraded
        );
    }
}
