/*
 * services/import/watchers.rs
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

use super::ImportService;
use super::discussion_structs::DiscussionActor;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{page, site, user, wikidot_user};
use crate::services::ServiceContext;
use crate::services::relation::{
    CreatePageWatch, CreateSiteWatch, RelationService, RemovePageWatch, RemoveSiteWatch,
};
use ftml::data::UserInfo;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseBackend, EntityTrait, IntoActiveModel,
    Set, Statement, Value,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

pub const DEFAULT_WATCHER_ROSTER_LIMIT: usize = 200;
pub const MAX_WATCHER_ROSTER_LIMIT: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WatcherScope {
    Site,
    Page { page_id: i64 },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ImportWatchers {
    pub site_id: i64,
    pub scope: WatcherScope,
    #[serde(with = "time::serde::rfc3339")]
    pub observed_at: OffsetDateTime,
    pub reference: String,
    pub watchers: Vec<DiscussionActor>,
    #[serde(default)]
    pub reconcile_removals: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ImportWatchersOutput {
    pub site_id: i64,
    pub scope: WatcherScope,
    pub watchers_added: usize,
    pub watchers_existing: usize,
    pub watchers_removed: usize,
    #[serde(with = "time::serde::rfc3339")]
    pub observed_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatcherRosterStatus {
    Available,
    Unimported,
}

#[derive(Clone, Debug, Serialize)]
pub struct PageWatchersRosterOutput {
    pub status: WatcherRosterStatus,
    pub watchers: Vec<UserInfo<'static>>,
    pub total_count: usize,
    pub has_more: bool,
    pub limit: usize,
    pub offset: usize,
}

fn invalid(message: impl Into<String>) -> crate::error::ExnError {
    Error::new(message, ErrorType::DatabaseImport).into()
}

fn valid_source_id(id: i64) -> bool {
    (1..=i64::from(i32::MAX)).contains(&id)
}

pub fn validate_watchers_import(input: &ImportWatchers) -> Result<Vec<DiscussionActor>> {
    if input.reference.trim().is_empty() {
        return Err(invalid("watcher import requires a non-empty reference"));
    }
    let mut unique = BTreeMap::new();
    for actor in &input.watchers {
        if !valid_source_id(actor.id)
            || actor.name.is_empty()
            || actor.slug.is_empty()
            || !actor
                .slug
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        {
            return Err(invalid("invalid source watcher identity"));
        }
        unique.entry(actor.id).or_insert_with(|| actor.clone());
    }
    Ok(unique.into_values().collect())
}

pub fn determine_watcher_roster_status(
    page_from_wikidot: bool,
    page_watchers_imported_at: Option<OffsetDateTime>,
    site_watchers_imported_at: Option<OffsetDateTime>,
    visible_watcher_count: usize,
) -> WatcherRosterStatus {
    if page_from_wikidot
        && page_watchers_imported_at.is_none()
        && site_watchers_imported_at.is_none()
        && visible_watcher_count == 0
    {
        WatcherRosterStatus::Unimported
    } else {
        WatcherRosterStatus::Available
    }
}

pub fn build_watcher_roster_page(
    mut identities: Vec<UserInfo<'static>>,
    offset: usize,
    requested_limit: Option<usize>,
    status: WatcherRosterStatus,
) -> PageWatchersRosterOutput {
    let limit = requested_limit
        .unwrap_or(DEFAULT_WATCHER_ROSTER_LIMIT)
        .clamp(1, MAX_WATCHER_ROSTER_LIMIT);
    identities.sort_by_key(|identity| {
        (
            identity.user_name.to_lowercase(),
            identity.user_slug.to_lowercase(),
            identity.user_id,
        )
    });
    identities.dedup_by_key(|identity| identity.user_id);
    let total_count = identities.len();
    let page_slice: Vec<UserInfo<'static>> =
        identities.into_iter().skip(offset).take(limit).collect();
    let has_more = offset.saturating_add(page_slice.len()) < total_count;
    PageWatchersRosterOutput {
        status,
        watchers: page_slice,
        total_count,
        has_more,
        limit,
        offset,
    }
}

async fn execute_sql(
    ctx: &ServiceContext<'_>,
    sql: &str,
    values: Vec<Value>,
) -> Result<()> {
    ctx.transaction()
        .execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            sql,
            values,
        ))
        .await
        .or_raise(|| {
            Error::new(
                "failed to execute watcher import statement",
                ErrorType::DatabaseImport,
            )
        })?;
    Ok(())
}

impl ImportService {
    pub async fn sync_watchers(
        ctx: &ServiceContext<'_>,
        input: ImportWatchers,
        importing_user_id: i64,
    ) -> Result<ImportWatchersOutput> {
        let watchers = validate_watchers_import(&input)?;
        let txn = ctx.transaction();

        let manifest_bytes = serde_json::to_vec(&input)
            .map_err(|_| invalid("cannot hash watcher import provenance"))?;
        let manifest_hash = Sha256::digest(&manifest_bytes).to_vec();

        for actor in &watchers {
            let profile = wikidot_user::Entity::find_by_id(actor.id as i32)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("cannot inspect watcher actor", ErrorType::DatabaseImport)
                })?;
            let local =
                user::Entity::find_by_id(actor.id)
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "cannot inspect watcher ID collision",
                            ErrorType::DatabaseImport,
                        )
                    })?;
            if local.is_some() && profile.is_none() {
                return Err(invalid(format!(
                    "source watcher ID {} collides with a local account",
                    actor.id
                )));
            }
            execute_sql(
                ctx,
                "INSERT INTO known_user(user_id) VALUES($1) ON CONFLICT DO NOTHING",
                vec![actor.id.into()],
            )
            .await?;
            execute_sql(
                ctx,
                "INSERT INTO wikidot_identity_observation(user_id,source_sha256,observed_at,name,slug,source_reference) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING",
                vec![
                    actor.id.into(),
                    manifest_hash.clone().into(),
                    input.observed_at.into(),
                    actor.name.clone().into(),
                    actor.slug.clone().into(),
                    input.reference.clone().into(),
                ],
            )
            .await?;
        }

        let desired_ids: BTreeSet<i64> = watchers.iter().map(|w| w.id).collect();
        let mut watchers_added = 0usize;
        let mut watchers_existing = 0usize;
        let mut watchers_removed = 0usize;

        match input.scope {
            WatcherScope::Site => {
                let site_model = site::Entity::find_by_id(input.site_id)
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "cannot load site for watcher import",
                            ErrorType::DatabaseImport,
                        )
                    })?
                    .filter(|s| s.from_wikidot)
                    .ok_or_else(|| {
                        invalid("site watcher import target is not an imported site")
                    })?;

                let existing_ids: BTreeSet<i64> =
                    RelationService::get_all_active_site_watcher_ids(ctx, input.site_id)
                        .await?
                        .into_iter()
                        .collect();

                for &user_id in &desired_ids {
                    if existing_ids.contains(&user_id) {
                        watchers_existing += 1;
                    } else {
                        RelationService::create_site_watch(
                            ctx,
                            CreateSiteWatch {
                                site_id: input.site_id,
                                user_id,
                                created_by: importing_user_id,
                            },
                        )
                        .await?;
                        watchers_added += 1;
                    }
                }

                if input.reconcile_removals {
                    for &existing_id in &existing_ids {
                        if !desired_ids.contains(&existing_id)
                            && valid_source_id(existing_id)
                        {
                            RelationService::remove_site_watch(
                                ctx,
                                RemoveSiteWatch {
                                    site_id: input.site_id,
                                    user_id: existing_id,
                                    removed_by: importing_user_id,
                                },
                            )
                            .await?;
                            watchers_removed += 1;
                        }
                    }
                }

                let mut active_site = site_model.into_active_model();
                active_site.watchers_imported_at = Set(Some(input.observed_at));
                active_site.update(txn).await.or_raise(|| {
                    Error::new(
                        "cannot update site watcher import timestamp",
                        ErrorType::DatabaseImport,
                    )
                })?;
            }
            WatcherScope::Page { page_id } => {
                let page_model = page::Entity::find_by_id(page_id)
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new("cannot load page for watcher import", ErrorType::DatabaseImport)
                    })?
                    .filter(|p| p.site_id == input.site_id && p.from_wikidot)
                    .ok_or_else(|| {
                        invalid("page watcher import target is not an imported page of this site")
                    })?;

                let existing_ids: BTreeSet<i64> =
                    RelationService::get_all_active_page_watcher_ids(ctx, page_id)
                        .await?
                        .into_iter()
                        .collect();

                for &user_id in &desired_ids {
                    if existing_ids.contains(&user_id) {
                        watchers_existing += 1;
                    } else {
                        RelationService::create_page_watch(
                            ctx,
                            CreatePageWatch {
                                page_id,
                                user_id,
                                created_by: importing_user_id,
                            },
                        )
                        .await?;
                        watchers_added += 1;
                    }
                }

                if input.reconcile_removals {
                    for &existing_id in &existing_ids {
                        if !desired_ids.contains(&existing_id)
                            && valid_source_id(existing_id)
                        {
                            RelationService::remove_page_watch(
                                ctx,
                                RemovePageWatch {
                                    page_id,
                                    user_id: existing_id,
                                    removed_by: importing_user_id,
                                },
                            )
                            .await?;
                            watchers_removed += 1;
                        }
                    }
                }

                let mut active_page = page_model.into_active_model();
                active_page.watchers_imported_at = Set(Some(input.observed_at));
                active_page.update(txn).await.or_raise(|| {
                    Error::new(
                        "cannot update page watcher import timestamp",
                        ErrorType::DatabaseImport,
                    )
                })?;
            }
        }

        Ok(ImportWatchersOutput {
            site_id: input.site_id,
            scope: input.scope,
            watchers_added,
            watchers_existing,
            watchers_removed,
            observed_at: input.observed_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    fn user_info(id: i64, name: &str, slug: &str) -> UserInfo<'static> {
        UserInfo {
            user_id: id,
            user_name: Cow::Owned(name.to_owned()),
            user_slug: Cow::Owned(slug.to_owned()),
            user_karma: ftml::data::KarmaLevel::new(0).unwrap(),
            user_avatar_data: Cow::Borrowed(""),
            user_profile_url: Cow::Borrowed(""),
        }
    }

    #[test]
    fn roster_status_distinguishes_unimported_from_known_empty() {
        let ts = OffsetDateTime::UNIX_EPOCH;
        assert_eq!(
            determine_watcher_roster_status(true, None, None, 0),
            WatcherRosterStatus::Unimported,
        );
        assert_eq!(
            determine_watcher_roster_status(true, Some(ts), None, 0),
            WatcherRosterStatus::Available,
        );
        assert_eq!(
            determine_watcher_roster_status(true, None, Some(ts), 0),
            WatcherRosterStatus::Available,
        );
        assert_eq!(
            determine_watcher_roster_status(false, None, None, 0),
            WatcherRosterStatus::Available,
        );
    }

    #[test]
    fn build_watcher_roster_page_deduplicates_sorts_and_paginates() {
        let identities = vec![
            user_info(3, "zeta", "zeta"),
            user_info(1, "Alpha", "alpha"),
            user_info(2, "beta", "beta"),
            user_info(1, "Alpha", "alpha"),
        ];
        let page1 = build_watcher_roster_page(
            identities.clone(),
            0,
            Some(2),
            WatcherRosterStatus::Available,
        );
        assert_eq!(page1.total_count, 3);
        assert_eq!(page1.watchers.len(), 2);
        assert!(page1.has_more);
        assert_eq!(page1.watchers[0].user_id, 1);
        assert_eq!(page1.watchers[1].user_id, 2);

        let page2 = build_watcher_roster_page(
            identities,
            2,
            Some(2),
            WatcherRosterStatus::Available,
        );
        assert_eq!(page2.total_count, 3);
        assert_eq!(page2.watchers.len(), 1);
        assert!(!page2.has_more);
        assert_eq!(page2.watchers[0].user_id, 3);
    }

    #[test]
    fn validate_watchers_import_deduplicates_and_rejects_bad_slugs() {
        let input = ImportWatchers {
            site_id: 1,
            scope: WatcherScope::Site,
            observed_at: OffsetDateTime::UNIX_EPOCH,
            reference: String::from("https://scp-wiki.wikidot.com/scp-3352"),
            watchers: vec![
                DiscussionActor {
                    id: 100,
                    name: String::from("Melbertron"),
                    slug: String::from("melbertron"),
                },
                DiscussionActor {
                    id: 100,
                    name: String::from("Melbertron"),
                    slug: String::from("melbertron"),
                },
            ],
            reconcile_removals: false,
        };
        let deduped = validate_watchers_import(&input).unwrap();
        assert_eq!(deduped.len(), 1);

        let mut invalid_slug = input;
        invalid_slug.watchers[0].slug = String::from("Bad Slug!");
        assert!(validate_watchers_import(&invalid_slug).is_err());
    }
}
