/*
 * services/site/clone.rs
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

use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::file::{self, Entity as File};
use crate::models::file_revision::{self, Entity as FileRevision};
use crate::models::filter::{self, Entity as Filter};
use crate::models::forum_category::{self, Entity as ForumCategory};
use crate::models::forum_group::{self, Entity as ForumGroup};
use crate::models::forum_post::{self, Entity as ForumPost};
use crate::models::forum_post_lock::{self, Entity as ForumPostLock};
use crate::models::forum_post_revision::{self, Entity as ForumPostRevision};
use crate::models::forum_thread::{self, Entity as ForumThread};
use crate::models::forum_thread_lock::{self, Entity as ForumThreadLock};
use crate::models::page::{self, Entity as Page};
use crate::models::page_category::{self, Entity as PageCategory};
use crate::models::page_connection::{self, Entity as PageConnection};
use crate::models::page_connection_missing::{self, Entity as PageConnectionMissing};
use crate::models::page_draft::{self, Entity as PageDraft};
use crate::models::page_file_missing::{self, Entity as PageFileMissing};
use crate::models::page_link::{self, Entity as PageLink};
use crate::models::page_meta_tag::{self, Entity as PageMetaTag};
use crate::models::page_parent::{self, Entity as PageParent};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::page_vote::{self, Entity as PageVote};
use crate::models::relation::{self, Entity as Relation};
use crate::models::role::{self, Entity as Role};
use crate::models::role_permission::{self, Entity as RolePermission};
use crate::models::site::{self, Entity as Site};
use crate::models::site_icon::{self, Entity as SiteIcon};
use crate::services::ServiceContext;
use crate::services::permission::PermissionService;
use crate::services::relation::{
    CreateSiteMember, RelationService, SiteMemberAccepted, SiteMemberData,
};
use crate::services::role::{GrantUserRoleInput, RoleService};
use crate::services::site::{CreateSite, SiteService};
use crate::types::{AccessPolicy, Reference, RelationObjectType, RelationType};
use ftml::layout::Layout;
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ActiveValue::Set, ActiveValue::Unchanged,
    ColumnTrait, Condition, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    TransactionTrait,
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::str::FromStr;

#[derive(serde::Deserialize, Debug, Clone)]
pub struct CloneSite<'a> {
    pub source: Reference<'a>,
    pub slug: String,
    pub ip_address: IpAddr,
}

#[derive(serde::Serialize, Debug, Clone)]
pub struct CloneSiteOutput {
    pub site_id: i64,
    pub site_user_id: i64,
    pub slug: String,
    pub page_count: usize,
    pub revision_count: usize,
    pub file_count: usize,
}

#[derive(Debug, Default)]
struct CloneMaps {
    categories: HashMap<i64, i64>,
    category_templates: HashMap<i64, Option<i64>>,
    roles: HashMap<i64, i64>,
    role_parents: HashMap<i64, Option<i64>>,
    pages: HashMap<i64, i64>,
    revisions: HashMap<i64, i64>,
    files: HashMap<i64, i64>,
    groups: HashMap<i64, i64>,
    forum_categories: HashMap<i64, i64>,
    threads: HashMap<i64, i64>,
    posts: HashMap<i64, i64>,
    post_revisions: HashMap<i64, i64>,
}

impl CloneMaps {
    fn get(&self, map: &HashMap<i64, i64>, id: i64, kind: &str) -> Result<i64> {
        match map.get(&id) {
            Some(mapped) => Ok(*mapped),
            None => Err(Error::new(
                format!("clone cannot resolve {kind} ID {id}"),
                ErrorType::Site,
            )
            .into()),
        }
    }

    fn category(&self, id: i64) -> Result<i64> {
        self.get(&self.categories, id, "category")
    }

    fn role(&self, id: i64) -> Result<i64> {
        self.get(&self.roles, id, "role")
    }

    fn page(&self, id: i64) -> Result<i64> {
        self.get(&self.pages, id, "page")
    }

    /// Resolves a `page_connection.to_page_id` target during site cloning.
    /// Same-site targets are remapped to their cloned page ID, while cross-site
    /// targets (pages on other sites) are preserved as-is.
    fn connection_target_page(&self, to_page_id: i64) -> i64 {
        self.pages.get(&to_page_id).copied().unwrap_or(to_page_id)
    }

    fn revision(&self, id: i64) -> Result<i64> {
        self.get(&self.revisions, id, "revision")
    }

    fn file(&self, id: i64) -> Result<i64> {
        self.get(&self.files, id, "file")
    }

    fn group(&self, id: i64) -> Result<i64> {
        self.get(&self.groups, id, "forum group")
    }

    fn forum_category(&self, id: i64) -> Result<i64> {
        self.get(&self.forum_categories, id, "forum category")
    }

    fn thread(&self, id: i64) -> Result<i64> {
        self.get(&self.threads, id, "forum thread")
    }

    fn post(&self, id: i64) -> Result<i64> {
        self.get(&self.posts, id, "forum post")
    }

    fn post_revision(&self, id: i64) -> Result<i64> {
        self.get(&self.post_revisions, id, "forum post revision")
    }
}

/// Builds the destination `site::ActiveModel` for a cloned site by copying all
/// settings from `source` and overriding only destination identity, lifecycle
/// timestamps, and clone-specific defaults.
fn build_cloned_site_active_model(
    source: site::Model,
    dest: site::Model,
    slug: String,
    actor_user_id: i64,
) -> site::ActiveModel {
    let mut site = site::ActiveModel::from(source).reset_all();
    site.site_id = Unchanged(dest.site_id);
    site.created_at = Unchanged(dest.created_at);
    site.updated_at = Unchanged(dest.updated_at);
    site.deleted_at = Unchanged(dest.deleted_at);
    site.watchers_imported_at = Unchanged(dest.watchers_imported_at);
    site.access_policy = Set(AccessPolicy::Private);
    site.slug = Set(slug);
    site.preferred_domain = Set(None);
    site.master_admin_user_id = Set(Some(actor_user_id));
    site
}

#[derive(Debug)]
pub struct SiteCloneService;

impl SiteCloneService {
    pub async fn clone(
        ctx: &ServiceContext<'_>,
        input: CloneSite<'_>,
        source_site_id: i64,
        actor_user_id: i64,
    ) -> Result<CloneSiteOutput> {
        let make_error = || Error::new("failed to clone site", ErrorType::Site);
        let nested = ctx.transaction().begin().await.or_raise(make_error)?;
        let nested_ctx = ctx.with_transaction(&nested);

        let result =
            Self::clone_inner(&nested_ctx, input, source_site_id, actor_user_id).await;

        match result {
            Ok(output) => {
                let actions = nested_ctx
                    .drain_post_commit_actions_vec()
                    .or_raise(make_error)?;
                nested.commit().await.or_raise(make_error)?;
                ctx.absorb_post_commit_actions(actions)
                    .or_raise(make_error)?;
                Ok(output)
            }
            Err(error) => {
                nested.rollback().await.or_raise(make_error)?;
                Err(error)
            }
        }
    }

    async fn clone_inner(
        ctx: &ServiceContext<'_>,
        input: CloneSite<'_>,
        source_site_id: i64,
        actor_user_id: i64,
    ) -> Result<CloneSiteOutput> {
        let txn = ctx.transaction();
        let make_error = || Error::new("failed to clone site", ErrorType::Site);

        let source = Site::find_by_id(source_site_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(|| {
                Error::new("source site does not exist", ErrorType::SiteNotFound)
            })?;

        if source.deleted_at.is_some() {
            return Err(Error::new("cannot clone a deleted site", ErrorType::Site).into());
        }

        Self::ensure_actor_may_clone_restricted_pages(ctx, source_site_id, actor_user_id)
            .await?;

        let layout = source.layout.as_deref().map(|value| {
            Layout::from_str(value).expect("Invalid layout value found in database")
        });

        let created = SiteService::create(
            ctx,
            CreateSite {
                slug: input.slug.clone(),
                name: source.name.clone(),
                tagline: source.tagline.clone(),
                description: source.description.clone(),
                default_page: Some(source.default_page.clone()),
                layout,
                license: source.license,
                locale: source.locale.clone(),
                ip_address: input.ip_address,
                access_policy: AccessPolicy::Private,
            },
            Some(actor_user_id),
        )
        .await
        .or_raise(make_error)?;

        let site_id = created.site_id;
        let slug = created.slug.clone();
        let mut maps = CloneMaps::default();

        let dest = Site::find_by_id(site_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(make_error)?;
        let site =
            build_cloned_site_active_model(source, dest, slug.clone(), actor_user_id);
        site.update(txn).await.or_raise(make_error)?;
        ctx.invalidate_site_read_cache(site_id);

        let source_site_user_id =
            RelationService::get_site_user_id_for_site(ctx, source_site_id)
                .await
                .or_raise(make_error)?;

        Self::clone_categories(txn, source_site_id, site_id, &mut maps).await?;
        Self::clone_roles(txn, source_site_id, site_id, &mut maps).await?;

        let admin_role = RoleService::get(ctx, site_id, Reference::from("admin"))
            .await
            .or_raise(make_error)?;
        RelationService::create_site_member(
            ctx,
            CreateSiteMember {
                site_id,
                user_id: actor_user_id,
                metadata: SiteMemberData {
                    accepted: SiteMemberAccepted::CreatedSite,
                },
                created_by: actor_user_id,
            },
            input.ip_address,
        )
        .await
        .or_raise(make_error)?;
        RoleService::grant_role_to_user(
            ctx,
            GrantUserRoleInput {
                site_id,
                user_id: actor_user_id,
                role_id: admin_role.role_id,
                assigning_user_id: actor_user_id,
                expires_at: None,
                ip_address: input.ip_address,
            },
        )
        .await
        .or_raise(make_error)?;

        Self::clone_pages(txn, source_site_id, site_id, &mut maps).await?;
        let revision_count =
            Self::clone_revisions(txn, source_site_id, site_id, &mut maps).await?;
        Self::finalize_categories(txn, &maps).await?;
        ctx.invalidate_category_read_cache(site_id);
        Self::finalize_roles(txn, &maps).await?;
        ctx.invalidate_permission_read_cache(site_id);
        let file_count =
            Self::clone_files(txn, source_site_id, site_id, &mut maps).await?;
        Self::clone_forum(txn, source_site_id, site_id, &mut maps).await?;
        Self::clone_page_details(txn, source_site_id, site_id, &maps).await?;
        Self::clone_relations(
            txn,
            source_site_id,
            site_id,
            source_site_user_id,
            created.site_user_id,
            &maps,
        )
        .await?;
        ctx.invalidate_permission_read_cache(site_id);
        Self::clone_site_details(txn, source_site_id, site_id).await?;

        let page_count = maps.pages.len();

        Ok(CloneSiteOutput {
            site_id,
            site_user_id: created.site_user_id,
            slug,
            page_count,
            revision_count,
            file_count,
        })
    }

    /// A clone copies every page's wikitext and whole revision history into a
    /// site the caller administers, so the caller's source and history access
    /// must be checked against each restricted source page before anything is
    /// copied. Cloning a site that contains a source- or history-restricted
    /// page the caller cannot bypass is refused; the caller's control over the
    /// clone's permissions cannot make the copied content readable otherwise.
    async fn ensure_actor_may_clone_restricted_pages(
        ctx: &ServiceContext<'_>,
        source_site_id: i64,
        actor_user_id: i64,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                "failed to check restricted pages before cloning",
                ErrorType::Site,
            )
        };

        let restricted_pages = Page::find()
            .filter(page::Column::SiteId.eq(source_site_id))
            .filter(
                Condition::any()
                    .add(page::Column::SourceRestricted.eq(true))
                    .add(page::Column::HistoryRestricted.eq(true)),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        for page in restricted_pages {
            if page.source_restricted
                && !PermissionService::check_user_can_view_page_source(
                    ctx,
                    Some(actor_user_id),
                    &page,
                )
                .await
                .or_raise(make_error)?
            {
                return Err(Error::new(
                    format!(
                        "cannot clone site ID {source_site_id}: page ID {} has restricted source the actor cannot access",
                        page.page_id,
                    ),
                    ErrorType::PermissionDenied,
                )
                .into());
            }
            if page.history_restricted
                && !PermissionService::check_user_can_view_page_history(
                    ctx,
                    Some(actor_user_id),
                    &page,
                )
                .await
                .or_raise(make_error)?
            {
                return Err(Error::new(
                    format!(
                        "cannot clone site ID {source_site_id}: page ID {} has restricted history the actor cannot access",
                        page.page_id,
                    ),
                    ErrorType::PermissionDenied,
                )
                .into());
            }
        }

        Ok(())
    }

    async fn clone_categories(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        maps: &mut CloneMaps,
    ) -> Result<()> {
        let make_error =
            || Error::new("failed to clone site categories", ErrorType::Site);
        let categories = PageCategory::find()
            .filter(page_category::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for category in categories {
            let source_id = category.category_id;
            maps.category_templates
                .insert(source_id, category.template_page_id);
            let mut active: page_category::ActiveModel = category.into();
            active.category_id = NotSet;
            active.site_id = Set(site_id);
            active.template_page_id = Set(None);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.categories.insert(source_id, created.category_id);
        }

        Ok(())
    }

    async fn finalize_categories(
        txn: &DatabaseTransaction,
        maps: &CloneMaps,
    ) -> Result<()> {
        let make_error =
            || Error::new("failed to finalize cloned categories", ErrorType::Site);
        for (source_id, template_page_id) in &maps.category_templates {
            let template_page_id = match template_page_id {
                Some(id) => Some(maps.page(*id)?),
                None => None,
            };
            let active = page_category::ActiveModel {
                category_id: Set(maps.category(*source_id)?),
                template_page_id: Set(template_page_id),
                ..Default::default()
            };
            active.update(txn).await.or_raise(make_error)?;
        }

        Ok(())
    }

    async fn clone_roles(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        maps: &mut CloneMaps,
    ) -> Result<()> {
        let make_error = || Error::new("failed to clone site roles", ErrorType::Site);
        let roles = Role::find()
            .filter(role::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for role in roles {
            let source_id = role.role_id;
            maps.role_parents.insert(source_id, role.parent_role_id);
            let mut active: role::ActiveModel = role.into();
            active.role_id = NotSet;
            active.site_id = Set(site_id);
            active.parent_role_id = Set(None);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.roles.insert(source_id, created.role_id);
        }

        let permissions = RolePermission::find()
            .filter(role_permission::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for permission in permissions {
            let resource_category_id = match permission.resource_category_id {
                Some(id) => Some(maps.category(id)?),
                None => None,
            };
            let role_id = permission.role_id;
            let mut active: role_permission::ActiveModel = permission.into();
            active.permission_id = NotSet;
            active.role_id = Set(maps.role(role_id)?);
            active.site_id = Set(site_id);
            active.resource_category_id = Set(resource_category_id);
            active.insert(txn).await.or_raise(make_error)?;
        }

        Ok(())
    }

    async fn finalize_roles(txn: &DatabaseTransaction, maps: &CloneMaps) -> Result<()> {
        let make_error =
            || Error::new("failed to finalize cloned roles", ErrorType::Site);
        for (source_id, parent_role_id) in &maps.role_parents {
            let parent_role_id = match parent_role_id {
                Some(id) => Some(maps.role(*id)?),
                None => None,
            };
            let active = role::ActiveModel {
                role_id: Set(maps.role(*source_id)?),
                parent_role_id: Set(parent_role_id),
                ..Default::default()
            };
            active.update(txn).await.or_raise(make_error)?;
        }

        Ok(())
    }

    async fn clone_pages(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        maps: &mut CloneMaps,
    ) -> Result<()> {
        let make_error = || Error::new("failed to clone site pages", ErrorType::Site);
        let pages = Page::find()
            .filter(page::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for page in pages {
            let source_id = page.page_id;
            let category_id = maps.category(page.page_category_id)?;
            let mut active: page::ActiveModel = page.into();
            active.page_id = NotSet;
            active.site_id = Set(site_id);
            active.latest_revision_id = Set(None);
            active.page_category_id = Set(category_id);
            active.discussion_thread_id = Set(None);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.pages.insert(source_id, created.page_id);
        }

        Ok(())
    }

    async fn clone_revisions(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        maps: &mut CloneMaps,
    ) -> Result<usize> {
        let make_error = || Error::new("failed to clone page revisions", ErrorType::Site);
        let revisions = PageRevision::find()
            .filter(page_revision::Column::SiteId.eq(source_site_id))
            .order_by_asc(page_revision::Column::RevisionId)
            .all(txn)
            .await
            .or_raise(make_error)?;

        for revision in revisions {
            let source_id = revision.revision_id;
            let page_id = maps.page(revision.page_id)?;
            let mut active: page_revision::ActiveModel = revision.into();
            active.revision_id = NotSet;
            active.page_id = Set(page_id);
            active.site_id = Set(site_id);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.revisions.insert(source_id, created.revision_id);
        }

        let count = maps.revisions.len();

        let pages = Page::find()
            .filter(page::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for page in pages {
            let latest_revision_id = match page.latest_revision_id {
                Some(id) => Some(maps.revision(id)?),
                None => None,
            };
            let active = page::ActiveModel {
                page_id: Set(maps.page(page.page_id)?),
                latest_revision_id: Set(latest_revision_id),
                ..Default::default()
            };
            active.update(txn).await.or_raise(make_error)?;
        }

        Ok(count)
    }

    async fn clone_files(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        maps: &mut CloneMaps,
    ) -> Result<usize> {
        let make_error = || Error::new("failed to clone site files", ErrorType::Site);
        let files = File::find()
            .filter(file::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for file in files {
            let source_id = file.file_id;
            let page_id = file.page_id;
            let mut active: file::ActiveModel = file.into();
            active.file_id = NotSet;
            active.page_id = Set(maps.page(page_id)?);
            active.site_id = Set(site_id);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.files.insert(source_id, created.file_id);
        }

        let revisions = FileRevision::find()
            .filter(file_revision::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for revision in revisions {
            let file_id = revision.file_id;
            let page_id = revision.page_id;
            let mut active: file_revision::ActiveModel = revision.into();
            active.revision_id = NotSet;
            active.file_id = Set(maps.file(file_id)?);
            active.page_id = Set(maps.page(page_id)?);
            active.site_id = Set(site_id);
            active.insert(txn).await.or_raise(make_error)?;
        }

        Ok(maps.files.len())
    }

    async fn clone_page_details(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        maps: &CloneMaps,
    ) -> Result<()> {
        let make_error = || Error::new("failed to clone page details", ErrorType::Site);

        let parents = PageParent::find()
            .filter(page_parent::Column::ParentPageId.is_in(maps.pages.keys().copied()))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for parent in parents {
            let parent_page_id = parent.parent_page_id;
            let child_page_id = parent.child_page_id;
            let mut active: page_parent::ActiveModel = parent.into();
            active.parent_page_id = Set(maps.page(parent_page_id)?);
            active.child_page_id = Set(maps.page(child_page_id)?);
            active.insert(txn).await.or_raise(make_error)?;
        }

        let connections = PageConnection::find()
            .filter(page_connection::Column::FromPageId.is_in(maps.pages.keys().copied()))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for connection in connections {
            let from_page_id = connection.from_page_id;
            let to_page_id = connection.to_page_id;
            let mut active: page_connection::ActiveModel = connection.into();
            active.from_page_id = Set(maps.page(from_page_id)?);
            active.to_page_id = Set(maps.connection_target_page(to_page_id));
            active.insert(txn).await.or_raise(make_error)?;
        }

        let missing = PageConnectionMissing::find()
            .filter(
                page_connection_missing::Column::FromPageId
                    .is_in(maps.pages.keys().copied()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        for link in missing {
            let from_page_id = link.from_page_id;
            let to_site_id = link.to_site_id;
            let mut active: page_connection_missing::ActiveModel = link.into();
            active.from_page_id = Set(maps.page(from_page_id)?);
            active.to_site_id = Set(if to_site_id == source_site_id {
                site_id
            } else {
                to_site_id
            });
            active.insert(txn).await.or_raise(make_error)?;
        }

        let missing_files = PageFileMissing::find()
            .filter(
                page_file_missing::Column::FromPageId.is_in(maps.pages.keys().copied()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        for missing_file in missing_files {
            let from_page_id = missing_file.from_page_id;
            let to_site_id = missing_file.to_site_id;
            let mut active: page_file_missing::ActiveModel = missing_file.into();
            active.from_page_id = Set(maps.page(from_page_id)?);
            active.to_site_id = Set(if to_site_id == source_site_id {
                site_id
            } else {
                to_site_id
            });
            active.insert(txn).await.or_raise(make_error)?;
        }

        let links = PageLink::find()
            .filter(page_link::Column::PageId.is_in(maps.pages.keys().copied()))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for link in links {
            let page_id = link.page_id;
            let mut active: page_link::ActiveModel = link.into();
            active.page_id = Set(maps.page(page_id)?);
            active.insert(txn).await.or_raise(make_error)?;
        }

        let meta_tags = PageMetaTag::find()
            .filter(page_meta_tag::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for tag in meta_tags {
            let page_id = match tag.page_id {
                Some(id) => Some(maps.page(id)?),
                None => None,
            };
            let mut active: page_meta_tag::ActiveModel = tag.into();
            active.page_meta_tag_id = NotSet;
            active.site_id = Set(site_id);
            active.page_id = Set(page_id);
            active.insert(txn).await.or_raise(make_error)?;
        }

        let votes = PageVote::find()
            .filter(page_vote::Column::PageId.is_in(maps.pages.keys().copied()))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for vote in votes {
            let page_id = vote.page_id;
            let mut active: page_vote::ActiveModel = vote.into();
            active.page_vote_id = NotSet;
            active.page_id = Set(maps.page(page_id)?);
            active.insert(txn).await.or_raise(make_error)?;
        }

        let drafts = PageDraft::find()
            .filter(page_draft::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for draft in drafts {
            let page_id = match draft.page_id {
                Some(id) => Some(maps.page(id)?),
                None => None,
            };
            let mut active: page_draft::ActiveModel = draft.into();
            active.page_draft_id = NotSet;
            active.site_id = Set(site_id);
            active.page_id = Set(page_id);
            active.insert(txn).await.or_raise(make_error)?;
        }

        Ok(())
    }

    async fn clone_relations(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        source_site_user_id: i64,
        dest_site_user_id: i64,
        maps: &CloneMaps,
    ) -> Result<()> {
        let make_error = || Error::new("failed to clone site relations", ErrorType::Site);
        let relations = Relation::find()
            .filter(
                Condition::any()
                    .add(
                        Condition::all()
                            .add(relation::Column::DestType.eq(RelationObjectType::Site))
                            .add(relation::Column::DestId.eq(source_site_id)),
                    )
                    .add(
                        Condition::all()
                            .add(relation::Column::DestType.eq(RelationObjectType::Page))
                            .add(
                                relation::Column::DestId
                                    .is_in(maps.pages.keys().copied()),
                            ),
                    ),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        for rel in relations {
            if matches!(
                rel.relation_type,
                RelationType::SiteUser
                    | RelationType::SiteMember
                    | RelationType::SiteBlock
            ) || rel.from_id == source_site_user_id
                && rel.from_type == RelationObjectType::User
            {
                continue;
            }

            let dest_id = match rel.dest_type {
                RelationObjectType::Site => site_id,
                RelationObjectType::Page => maps.page(rel.dest_id)?,
                _ => {
                    return Err(Error::new(
                        "clone encountered an unsupported relation",
                        ErrorType::Site,
                    )
                    .into());
                }
            };
            let from_id = if rel.from_type == RelationObjectType::User
                && rel.from_id == source_site_user_id
            {
                dest_site_user_id
            } else {
                rel.from_id
            };

            let created_by = rel.created_by;
            let mut active: relation::ActiveModel = rel.into();
            active.relation_id = NotSet;
            active.dest_id = Set(dest_id);
            active.from_id = Set(from_id);
            active.created_by = Set(if created_by == source_site_user_id {
                dest_site_user_id
            } else {
                created_by
            });
            active.insert(txn).await.or_raise(make_error)?;
        }

        Ok(())
    }

    async fn clone_forum(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
        maps: &mut CloneMaps,
    ) -> Result<()> {
        let make_error =
            || Error::new("failed to clone forum structure", ErrorType::Site);

        let groups = ForumGroup::find()
            .filter(forum_group::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for group in groups {
            let source_id = group.forum_group_id;
            let mut active: forum_group::ActiveModel = group.into();
            active.forum_group_id = NotSet;
            active.site_id = Set(site_id);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.groups.insert(source_id, created.forum_group_id);
        }

        let categories = ForumCategory::find()
            .filter(forum_category::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for category in categories {
            let source_id = category.forum_category_id;
            let group_id = category.forum_group_id;
            let mut active: forum_category::ActiveModel = category.into();
            active.forum_category_id = NotSet;
            active.site_id = Set(site_id);
            active.forum_group_id = Set(maps.group(group_id)?);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.forum_categories
                .insert(source_id, created.forum_category_id);
        }

        let threads = ForumThread::find()
            .filter(forum_thread::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for thread in threads {
            let source_id = thread.forum_thread_id;
            let page_id = match thread.page_id {
                Some(id) => Some(maps.page(id)?),
                None => None,
            };
            let group_id = thread.forum_group_id;
            let category_id = thread.forum_category_id;
            let mut active: forum_thread::ActiveModel = thread.into();
            active.forum_thread_id = NotSet;
            active.site_id = Set(site_id);
            active.forum_group_id = Set(maps.group(group_id)?);
            active.forum_category_id = Set(maps.forum_category(category_id)?);
            active.page_id = Set(page_id);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.threads.insert(source_id, created.forum_thread_id);
        }

        let pages = Page::find()
            .filter(page::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for page in pages {
            let discussion_thread_id = match page.discussion_thread_id {
                Some(id) => Some(maps.thread(id)?),
                None => None,
            };
            let active = page::ActiveModel {
                page_id: Set(maps.page(page.page_id)?),
                discussion_thread_id: Set(discussion_thread_id),
                ..Default::default()
            };
            active.update(txn).await.or_raise(make_error)?;
        }

        let posts = ForumPost::find()
            .filter(forum_post::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for post in &posts {
            let source_id = post.forum_post_id;
            let mut active: forum_post::ActiveModel = post.clone().into();
            active.forum_post_id = NotSet;
            active.site_id = Set(site_id);
            active.parent_post_id = Set(None);
            active.latest_revision_id = Set(None);
            active.forum_group_id = Set(maps.group(post.forum_group_id)?);
            active.forum_category_id = Set(maps.forum_category(post.forum_category_id)?);
            active.forum_thread_id = Set(maps.thread(post.forum_thread_id)?);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.posts.insert(source_id, created.forum_post_id);
        }

        for post in &posts {
            let parent_post_id = match post.parent_post_id {
                Some(id) => Some(maps.post(id)?),
                None => None,
            };
            let active = forum_post::ActiveModel {
                forum_post_id: Set(maps.post(post.forum_post_id)?),
                parent_post_id: Set(parent_post_id),
                ..Default::default()
            };
            active.update(txn).await.or_raise(make_error)?;
        }

        let revisions = ForumPostRevision::find()
            .filter(forum_post_revision::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for revision in revisions {
            let source_id = revision.forum_post_revision_id;
            let post_id = revision.forum_post_id;
            let thread_id = revision.forum_thread_id;
            let category_id = revision.forum_category_id;
            let group_id = revision.forum_group_id;
            let mut active: forum_post_revision::ActiveModel = revision.into();
            active.forum_post_revision_id = NotSet;
            active.site_id = Set(site_id);
            active.forum_post_id = Set(maps.post(post_id)?);
            active.forum_thread_id = Set(maps.thread(thread_id)?);
            active.forum_category_id = Set(maps.forum_category(category_id)?);
            active.forum_group_id = Set(maps.group(group_id)?);
            let created = active.insert(txn).await.or_raise(make_error)?;
            maps.post_revisions
                .insert(source_id, created.forum_post_revision_id);
        }

        for post in &posts {
            let latest_revision_id = match post.latest_revision_id {
                Some(id) => Some(maps.post_revision(id)?),
                None => None,
            };
            let active = forum_post::ActiveModel {
                forum_post_id: Set(maps.post(post.forum_post_id)?),
                latest_revision_id: Set(latest_revision_id),
                ..Default::default()
            };
            active.update(txn).await.or_raise(make_error)?;
        }

        let post_locks = ForumPostLock::find()
            .filter(
                forum_post_lock::Column::ForumPostId.is_in(maps.posts.keys().copied()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        for lock in post_locks {
            let post_id = lock.forum_post_id;
            let mut active: forum_post_lock::ActiveModel = lock.into();
            active.forum_post_lock_id = NotSet;
            active.forum_post_id = Set(maps.post(post_id)?);
            active.insert(txn).await.or_raise(make_error)?;
        }

        let thread_locks = ForumThreadLock::find()
            .filter(
                forum_thread_lock::Column::ForumThreadId
                    .is_in(maps.threads.keys().copied()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        for lock in thread_locks {
            let thread_id = lock.forum_thread_id;
            let mut active: forum_thread_lock::ActiveModel = lock.into();
            active.forum_thread_lock_id = NotSet;
            active.forum_thread_id = Set(maps.thread(thread_id)?);
            active.insert(txn).await.or_raise(make_error)?;
        }

        Ok(())
    }

    async fn clone_site_details(
        txn: &DatabaseTransaction,
        source_site_id: i64,
        site_id: i64,
    ) -> Result<()> {
        let make_error = || Error::new("failed to clone site details", ErrorType::Site);

        let icons = SiteIcon::find()
            .filter(site_icon::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for icon in icons {
            let mut active: site_icon::ActiveModel = icon.into();
            active.site_id = Set(site_id);
            active.insert(txn).await.or_raise(make_error)?;
        }

        let filters = Filter::find()
            .filter(filter::Column::SiteId.eq(source_site_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for filter in filters {
            let mut active: filter::ActiveModel = filter.into();
            active.filter_id = NotSet;
            active.site_id = Set(Some(site_id));
            active.insert(txn).await.or_raise(make_error)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{known_user, user, user_role};
    use crate::services::context::PostCommitAction;
    use crate::services::context::test_database::{TestDatabase, row};
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_revision, sample_role, sample_user,
    };
    use crate::services::user::test_support::Script;
    use crate::types::{
        Action, ConnectionType, FileRevisionType, FilterMatchKind, FilterSeverity,
        License, Resource, UserType,
    };
    use sea_orm::MockRow;
    use serde_json::json;
    use std::net::Ipv4Addr;
    use time::OffsetDateTime;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const EPOCH: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
    const SOURCE: i64 = 1;
    const CLONE: i64 = 9;
    const ACTOR: i64 = 42;
    const SOURCE_SITE_USER: i64 = 500;
    const CLONE_SITE_USER: i64 = 77;

    fn sample_site(site_id: i64, slug: &str) -> site::Model {
        let ts = OffsetDateTime::from_unix_timestamp(1_700_000_000 + site_id)
            .expect("valid timestamp");
        site::Model {
            site_id,
            created_at: ts,
            updated_at: Some(ts),
            deleted_at: None,
            from_wikidot: false,
            access_policy: AccessPolicy::Open,
            slug: slug.to_string(),
            name: format!("Site {site_id}"),
            tagline: "Default tagline".to_string(),
            description: "Default description".to_string(),
            locale: "en".to_string(),
            default_page: "start".to_string(),
            top_bar_page: "nav:top".to_string(),
            side_bar_page: "nav:side".to_string(),
            preferred_domain: None,
            layout: None,
            license: License::CcBySa40,
            forum_max_nest_level: 3,
            favicon_source: None,
            ios_icon_source: None,
            windows_tile_source: None,
            settings_revision: 1,
            welcome_page: "system:welcome".to_string(),
            google_analytics_enabled: false,
            google_analytics_profile: None,
            show_top_toolbar: true,
            show_bottom_toolbar: true,
            promote_on_other_sites: false,
            membership_by_application: false,
            membership_by_password: false,
            ban_search_enabled: false,
            forum_enabled: true,
            mailto_enabled: false,
            forum_signatures_enabled: true,
            forum_allow_self_delete: false,
            forum_necropost_threshold_days: None,
            forum_necropost_block: false,
            forum_collapsible_word_limit: None,
            block_cross_site_includes: false,
            enable_legacy_includes: true,
            allow_ad_hoc_tags: true,
            enable_section_editing: true,
            enable_append_editing: false,
            enable_data_forms: true,
            page_tags_help_copy: None,
            initial_score: 0,
            require_deletion_message: false,
            restrict_new_category_creation: false,
            exclude_deleted_user_votes: false,
            exclude_banned_user_votes: false,
            exclude_departed_user_votes: false,
            nice_score_easter_egg: false,
            custom_js_enabled: false,
            custom_js: None,
            delete_fragments_with_parent: false,
            hide_individual_votes: false,
            karma_enabled: false,
            max_image_file_size_bytes: None,
            max_image_width: None,
            max_image_height: None,
            forum_summary_wrap_length: None,
            forum_post_wrap_length: None,
            hide_score_before_vote: false,
            self_vote_blocked_values: vec![],
            editor_layout: None,
            deny_empty_pages: false,
            drafts_enabled: true,
            draft_expiry_days: None,
            draft_require_discard_confirm: false,
            membership_password_hash: None,
            membership_application_passcode: None,
            membership_application_decline_message: None,
            membership_minimum_age: None,
            membership_application_cooldown_days: None,
            membership_application_instructions: None,
            membership_required_read_page: None,
            master_admin_user_id: Some(1),
            educational: false,
            educational_organization: None,
            educational_purpose: None,
            watchers_imported_at: None,
        }
    }

    #[test]
    fn build_cloned_site_active_model_preserves_source_settings() {
        let mut source = sample_site(10, "source-wiki");
        source.from_wikidot = true;
        source.name = "Source Wiki".to_string();
        source.tagline = "Custom tagline".to_string();
        source.description = "Custom description".to_string();
        source.locale = "ja".to_string();
        source.default_page = "main".to_string();
        source.top_bar_page = "nav:custom-top".to_string();
        source.side_bar_page = "nav:custom-side".to_string();
        source.layout = Some("wikidot".to_string());
        source.license = License::CcBy40;
        source.forum_max_nest_level = 6;
        source.favicon_source = Some("favicon.ico".to_string());
        source.ios_icon_source = Some("ios.png".to_string());
        source.windows_tile_source = Some("tile.png".to_string());
        source.settings_revision = 42;
        source.welcome_page = "welcome-home".to_string();
        source.google_analytics_enabled = true;
        source.google_analytics_profile = Some("G-TEST123".to_string());
        source.show_top_toolbar = false;
        source.show_bottom_toolbar = false;
        source.promote_on_other_sites = true;
        source.membership_by_application = true;
        source.membership_by_password = true;
        source.ban_search_enabled = true;
        source.forum_enabled = false;
        source.mailto_enabled = true;
        source.forum_signatures_enabled = false;
        source.forum_allow_self_delete = true;
        source.forum_necropost_threshold_days = Some(90);
        source.forum_necropost_block = true;
        source.forum_collapsible_word_limit = Some(250);
        source.block_cross_site_includes = true;
        source.enable_legacy_includes = false;
        source.allow_ad_hoc_tags = false;
        source.enable_section_editing = false;
        source.enable_append_editing = true;
        source.enable_data_forms = false;
        source.page_tags_help_copy = Some("Use canonical tags".to_string());
        source.initial_score = 5;
        source.require_deletion_message = true;
        source.restrict_new_category_creation = true;
        source.exclude_deleted_user_votes = true;
        source.exclude_banned_user_votes = true;
        source.exclude_departed_user_votes = true;
        source.nice_score_easter_egg = true;
        source.custom_js_enabled = true;
        source.custom_js = Some("console.log('hi');".to_string());
        source.delete_fragments_with_parent = true;
        source.hide_individual_votes = true;
        source.karma_enabled = true;
        source.max_image_file_size_bytes = Some(4_194_304);
        source.max_image_width = Some(1920);
        source.max_image_height = Some(1080);
        source.forum_summary_wrap_length = Some(120);
        source.forum_post_wrap_length = Some(80);
        source.hide_score_before_vote = true;
        source.self_vote_blocked_values = vec![-1, 1];
        source.editor_layout = Some(json!({ "toolbar": "compact" }));
        source.deny_empty_pages = true;
        source.drafts_enabled = false;
        source.draft_expiry_days = Some(14);
        source.draft_require_discard_confirm = true;
        source.membership_password_hash = Some("hash123".to_string());
        source.membership_application_passcode = Some("pass123".to_string());
        source.membership_application_decline_message = Some("No thanks".to_string());
        source.membership_minimum_age = Some(18);
        source.membership_application_cooldown_days = Some(30);
        source.membership_application_instructions = Some("Read the rules".to_string());
        source.membership_required_read_page = Some("guide-for-newbies".to_string());
        source.educational = true;
        source.educational_organization = Some("Example University".to_string());
        source.educational_purpose = Some("Research".to_string());

        let dest = sample_site(99, "cloned-wiki");
        let active = build_cloned_site_active_model(
            source.clone(),
            dest.clone(),
            "cloned-wiki".to_string(),
            777,
        );

        assert_eq!(active.from_wikidot, Set(true));
        assert_eq!(active.name, Set("Source Wiki".to_string()));
        assert_eq!(active.tagline, Set("Custom tagline".to_string()));
        assert_eq!(active.description, Set("Custom description".to_string()));
        assert_eq!(active.locale, Set("ja".to_string()));
        assert_eq!(active.default_page, Set("main".to_string()));
        assert_eq!(active.layout, Set(Some("wikidot".to_string())));
        assert_eq!(active.license, Set(License::CcBy40));
        assert_eq!(active.forum_max_nest_level, Set(6));
        assert_eq!(active.settings_revision, Set(42));
        assert_eq!(active.google_analytics_enabled, Set(true));
        assert_eq!(
            active.google_analytics_profile,
            Set(Some("G-TEST123".to_string()))
        );
        assert_eq!(active.forum_necropost_threshold_days, Set(Some(90)));
        assert_eq!(
            active.page_tags_help_copy,
            Set(Some("Use canonical tags".to_string()))
        );
        assert_eq!(active.initial_score, Set(5));
        assert_eq!(active.custom_js_enabled, Set(true));
        assert_eq!(
            active.custom_js,
            Set(Some("console.log('hi');".to_string()))
        );
        assert_eq!(active.max_image_file_size_bytes, Set(Some(4_194_304)));
        assert_eq!(active.self_vote_blocked_values, Set(vec![-1, 1]));
        assert_eq!(
            active.editor_layout,
            Set(Some(json!({ "toolbar": "compact" })))
        );
        assert_eq!(active.draft_expiry_days, Set(Some(14)));
        assert_eq!(active.membership_minimum_age, Set(Some(18)));
        assert_eq!(active.educational, Set(true));
        assert_eq!(
            active.educational_organization,
            Set(Some("Example University".to_string()))
        );
        assert_eq!(
            active.educational_purpose,
            Set(Some("Research".to_string()))
        );
    }

    #[test]
    fn build_cloned_site_active_model_overrides_identity_and_clone_defaults() {
        let mut source = sample_site(10, "source-wiki");
        source.access_policy = AccessPolicy::Open;
        source.preferred_domain = Some("source.example.org".to_string());
        source.master_admin_user_id = Some(42);
        source.watchers_imported_at = Some(
            OffsetDateTime::from_unix_timestamp(1_700_000_500).expect("valid timestamp"),
        );

        let dest = sample_site(99, "cloned-wiki");
        let active = build_cloned_site_active_model(
            source,
            dest.clone(),
            "cloned-wiki".to_string(),
            777,
        );

        assert_eq!(active.site_id, Unchanged(99));
        assert_eq!(active.created_at, Unchanged(dest.created_at));
        assert_eq!(active.updated_at, Unchanged(dest.updated_at));
        assert_eq!(active.deleted_at, Unchanged(dest.deleted_at));
        assert_eq!(
            active.watchers_imported_at,
            Unchanged(dest.watchers_imported_at)
        );
        assert_eq!(active.access_policy, Set(AccessPolicy::Private));
        assert_eq!(active.slug, Set("cloned-wiki".to_string()));
        assert_eq!(active.preferred_domain, Set(None));
        assert_eq!(active.master_admin_user_id, Set(Some(777)));
    }

    #[test]
    fn connection_target_page_remaps_same_site_and_preserves_cross_site_targets() {
        let mut maps = CloneMaps::default();
        maps.pages.insert(101, 501);
        maps.pages.insert(102, 502);

        assert_eq!(maps.connection_target_page(101), 501);
        assert_eq!(maps.connection_target_page(102), 502);
        // Cross-site target page ID is not in source site's page map and must be preserved.
        assert_eq!(maps.connection_target_page(9999), 9999);
    }

    #[test]
    fn unmapped_ids_are_refused_by_name() {
        let maps = CloneMaps::default();
        for (mapped, kind) in [
            (maps.category(3), "category"),
            (maps.role(3), "role"),
            (maps.page(3), "page"),
            (maps.revision(3), "revision"),
            (maps.file(3), "file"),
            (maps.group(3), "forum group"),
            (maps.forum_category(3), "forum category"),
            (maps.thread(3), "forum thread"),
            (maps.post(3), "forum post"),
            (maps.post_revision(3), "forum post revision"),
        ] {
            let error = mapped.unwrap_err();
            assert_eq!(error.error_type, ErrorType::Site);
            assert_eq!(error.message, format!("clone cannot resolve {kind} ID 3"));
        }
    }

    fn site_user() -> user::Model {
        user::Model {
            user_type: UserType::Site,
            name: str!("site:my-clone"),
            slug: str!("site-my-clone"),
            email: String::new(),
            email_verified_at: None,
            ..sample_user(CLONE_SITE_USER)
        }
    }

    fn category(
        category_id: i64,
        slug: &str,
        template_page_id: Option<i64>,
    ) -> page_category::Model {
        page_category::Model {
            category_id,
            template_page_id,
            ..sample_category(slug)
        }
    }

    fn role(
        role_id: i64,
        site_id: i64,
        name: &str,
        parent_role_id: Option<i64>,
    ) -> role::Model {
        role::Model {
            role_id,
            site_id,
            name: str!(name),
            parent_role_id,
            ..sample_role()
        }
    }

    fn permission(resource_category_id: Option<i64>) -> role_permission::Model {
        role_permission::Model {
            permission_id: 1,
            role_id: 7,
            site_id: SOURCE,
            resource_type: Resource::Page,
            resource_category_id,
            action: Action::View,
        }
    }

    fn page(
        page_id: i64,
        page_category_id: i64,
        slug: &str,
        latest_revision_id: Option<i64>,
        discussion_thread_id: Option<i64>,
    ) -> page::Model {
        page::Model {
            page_id,
            page_category_id,
            slug: str!(slug),
            latest_revision_id,
            discussion_thread_id,
            ..sample_page()
        }
    }

    fn file(file_id: i64) -> file::Model {
        file::Model {
            file_id,
            created_at: EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            name: str!("a.png"),
            description: None,
            license: None,
            license_note: None,
            license_other: None,
            author_attribution: None,
            source_url: None,
            alt_text: None,
            custom_metadata: json!({}),
            page_id: 10,
            site_id: SOURCE,
        }
    }

    fn file_revision() -> file_revision::Model {
        file_revision::Model {
            revision_id: 31,
            revision_type: FileRevisionType::Create,
            created_at: EPOCH,
            revision_number: 0,
            file_id: 30,
            page_id: 10,
            site_id: SOURCE,
            user_id: ACTOR,
            name: str!("a.png"),
            s3_hash: vec![0xab; 64],
            mime: str!("image/png"),
            size: 3,
            content_type_label: None,
            content_type_description: None,
            changes: Vec::new(),
            comments: String::new(),
            hidden: Vec::new(),
        }
    }

    fn forum_group(forum_group_id: i64) -> forum_group::Model {
        forum_group::Model {
            forum_group_id,
            site_id: SOURCE,
            created_by: ACTOR,
            created_at: EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            name: str!("Group"),
            description: String::new(),
            visible: true,
            sort_index: 0,
            from_wikidot: false,
        }
    }

    fn forum_category(forum_category_id: i64) -> forum_category::Model {
        forum_category::Model {
            forum_category_id,
            forum_group_id: 40,
            site_id: SOURCE,
            created_by: ACTOR,
            created_at: EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            name: str!("Category"),
            description: String::new(),
            sort_index: 0,
            from_wikidot: false,
            max_nest_level: None,
            per_page_discussion: None,
            layout: None,
        }
    }

    fn forum_thread(forum_thread_id: i64, page_id: Option<i64>) -> forum_thread::Model {
        forum_thread::Model {
            forum_thread_id,
            forum_category_id: 41,
            forum_group_id: 40,
            site_id: SOURCE,
            page_id,
            created_by: ACTOR,
            created_at: EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            title: str!("Thread"),
            description: String::new(),
            from_wikidot: false,
            sticky: false,
            pinned_author_post_id: None,
        }
    }

    fn forum_post(
        forum_post_id: i64,
        parent_post_id: Option<i64>,
        latest_revision_id: Option<i64>,
    ) -> forum_post::Model {
        forum_post::Model {
            forum_post_id,
            parent_post_id,
            forum_thread_id: 50,
            forum_category_id: 41,
            forum_group_id: 40,
            site_id: SOURCE,
            user_id: ACTOR,
            created_at: EPOCH,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            from_wikidot: false,
            latest_revision_id,
            guest_name: None,
            guest_email_md5: None,
            is_staff_post: false,
            staff_reply_status: str!("none"),
        }
    }

    fn forum_post_revision(forum_post_revision_id: i64) -> forum_post_revision::Model {
        forum_post_revision::Model {
            forum_post_revision_id,
            forum_post_id: 60,
            forum_thread_id: 50,
            forum_category_id: 41,
            forum_group_id: 40,
            site_id: SOURCE,
            user_id: ACTOR,
            created_at: EPOCH,
            updated_at: None,
            revision_number: 0,
            from_wikidot: false,
            title: str!("Post"),
            wikitext_hash: vec![1; 16],
            compiled_html_hash: vec![2; 16],
            compiled_at: EPOCH,
            compiled_generator: str!("test"),
            comments: String::new(),
        }
    }

    fn forum_post_lock() -> forum_post_lock::Model {
        forum_post_lock::Model {
            forum_post_lock_id: 80,
            created_at: EPOCH,
            updated_at: None,
            deleted_at: None,
            expires_at: None,
            forum_post_id: 60,
            user_id: ACTOR,
            reason: str!("spam"),
            lock_type: str!("staff"),
            cascading: false,
        }
    }

    fn forum_thread_lock() -> forum_thread_lock::Model {
        forum_thread_lock::Model {
            forum_thread_lock_id: 81,
            created_at: EPOCH,
            updated_at: None,
            deleted_at: None,
            expires_at: None,
            from_wikidot: false,
            forum_thread_id: 50,
            user_id: ACTOR,
            reason: str!("heated"),
            lock_type: str!("staff"),
            allow_new_posts: false,
            allow_post_edits: false,
            allow_post_deletions: false,
        }
    }

    fn page_connection(to_page_id: i64) -> page_connection::Model {
        page_connection::Model {
            from_page_id: 10,
            to_page_id,
            connection_type: ConnectionType::Link,
            created_at: EPOCH,
            updated_at: None,
            count: 1,
        }
    }

    fn missing_connection(to_site_id: i64) -> page_connection_missing::Model {
        page_connection_missing::Model {
            from_page_id: 10,
            to_site_id,
            to_page_slug: str!("nowhere"),
            connection_type: ConnectionType::Link,
            created_at: EPOCH,
            updated_at: None,
            count: 1,
        }
    }

    fn missing_file(to_site_id: i64) -> page_file_missing::Model {
        page_file_missing::Model {
            from_page_id: 10,
            to_site_id,
            to_page_slug: str!("nowhere"),
            file_name: str!("gone.png"),
            created_at: EPOCH,
            updated_at: None,
            count: 1,
        }
    }

    fn page_parent() -> page_parent::Model {
        page_parent::Model {
            parent_page_id: 10,
            child_page_id: 11,
            created_at: EPOCH,
        }
    }

    fn page_link() -> page_link::Model {
        page_link::Model {
            page_id: 10,
            url: str!("https://example.com"),
            created_at: EPOCH,
            updated_at: None,
            count: 1,
        }
    }

    fn page_meta_tag(page_id: Option<i64>, name: &str) -> page_meta_tag::Model {
        page_meta_tag::Model {
            page_meta_tag_id: 82,
            site_id: SOURCE,
            page_id,
            name: str!(name),
            content: String::new(),
            all_pages: page_id.is_none(),
        }
    }

    fn page_vote() -> page_vote::Model {
        page_vote::Model {
            page_vote_id: 83,
            created_at: EPOCH,
            deleted_at: None,
            disabled_at: None,
            disabled_by: None,
            disabled_reason: None,
            from_wikidot: false,
            page_id: 10,
            user_id: ACTOR,
            rating_system: str!("points"),
            value: 1,
        }
    }

    fn page_draft(page_id: Option<i64>, slug: &str) -> page_draft::Model {
        page_draft::Model {
            page_draft_id: 84,
            created_at: EPOCH,
            updated_at: None,
            site_id: SOURCE,
            page_id,
            user_id: ACTOR,
            slug: str!(slug),
            title: String::new(),
            wikitext: String::new(),
            comments: String::new(),
            author_note: String::new(),
            is_suggestion: false,
            expires_at: None,
        }
    }

    fn site_icon() -> site_icon::Model {
        site_icon::Model {
            site_id: SOURCE,
            kind: str!("favicon"),
            mime: str!("image/png"),
            bytes: vec![1, 2, 3],
            sha256_hex: str!("ab"),
            updated_at: EPOCH,
        }
    }

    fn site_filter() -> filter::Model {
        filter::Model {
            filter_id: 85,
            created_at: EPOCH,
            updated_at: None,
            deleted_at: None,
            site_id: Some(SOURCE),
            affects_user: false,
            affects_email: false,
            affects_page: true,
            affects_file: false,
            affects_forum: false,
            affects_message: false,
            match_kind: FilterMatchKind::Regex,
            severity: FilterSeverity::Block,
            public_reason: None,
            regex: str!("bad"),
            description: String::new(),
        }
    }

    fn relation(
        relation_type: RelationType,
        (dest_type, dest_id): (RelationObjectType, i64),
        from_id: i64,
    ) -> relation::Model {
        relation::Model {
            relation_id: 90,
            relation_type,
            dest_type,
            dest_id,
            from_type: RelationObjectType::User,
            from_id,
            metadata: json!({}),
            created_by: 43,
            created_at: EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    fn membership() -> relation::Model {
        relation(
            RelationType::SiteMember,
            (RelationObjectType::Site, CLONE),
            ACTOR,
        )
    }

    fn with_new_site(database: TestDatabase) -> TestDatabase {
        let source = site::Model {
            layout: Some(str!("wikidot")),
            ..sample_site(SOURCE, "source-wiki")
        };
        let site_user_relation = relation(
            RelationType::SiteUser,
            (RelationObjectType::Site, SOURCE),
            SOURCE_SITE_USER,
        );
        database
            .rows::<MockRow>("AS num_items", [])
            .rows(r#"INSERT INTO "site" ("#, [sample_site(CLONE, "my-clone")])
            .rows(r#"UPDATE "site" SET"#, [sample_site(CLONE, "my-clone")])
            .rows([r#"FROM "site""#, r#""site"."site_id" = 1"#], [source])
            .rows(
                [r#"FROM "site""#, r#""site"."site_id" = 9"#],
                [sample_site(CLONE, "my-clone")],
            )
            .rows(
                r#"INSERT INTO "known_user""#,
                [known_user::Model {
                    user_id: CLONE_SITE_USER,
                }],
            )
            .rows(
                r#"INSERT INTO "user" ("#,
                [row([("user_id", CLONE_SITE_USER.into())])],
            )
            .rows(r#"UPDATE "user" SET"#, [site_user()])
            .rows(
                [r#"FROM "user""#, r#""user"."user_id" = 77"#],
                [site_user()],
            )
            .rows(
                r#"INSERT INTO "audit_log""#,
                [row([("event_id", 1_i64.into())])],
            )
            .rows(
                [
                    r#"FROM "relation""#,
                    "'site-user'",
                    r#""relation"."dest_id" = 1"#,
                ],
                [site_user_relation],
            )
            .rows_once::<relation::Model>([r#"FROM "relation""#, "'site-member'"], [])
            .rows([r#"FROM "relation""#, "'site-member'"], [membership()])
            .rows(r#"INSERT INTO "relation" ("#, [membership()])
            .rows(
                r#"INSERT INTO "user_role" ("#,
                [user_role::Model {
                    user_id: ACTOR,
                    role_id: 107,
                    site_id: CLONE,
                    assigned_at: EPOCH,
                    assigned_by: ACTOR,
                    expires_at: None,
                    deleted_at: None,
                }],
            )
    }

    fn with_categories_and_roles(database: TestDatabase) -> TestDatabase {
        database
            .rows_once(
                r#"INSERT INTO "page_category" ("#,
                [category(105, "_default", None)],
            )
            .rows(
                r#"INSERT INTO "page_category" ("#,
                [category(106, "system", None)],
            )
            .rows(
                r#"UPDATE "page_category" SET"#,
                [category(105, "_default", None)],
            )
            .rows(
                r#"FROM "page_category""#,
                [
                    category(5, "_default", Some(10)),
                    category(6, "system", None),
                ],
            )
            .rows_once(r#"INSERT INTO "role" ("#, [role(107, CLONE, "admin", None)])
            .rows(
                r#"INSERT INTO "role" ("#,
                [role(108, CLONE, "editor", None)],
            )
            .rows(r#"UPDATE "role" SET"#, [role(107, CLONE, "admin", None)])
            .rows(r#"INSERT INTO "role_permission" ("#, [permission(None)])
            .rows(
                r#"FROM "role_permission""#,
                [permission(Some(5)), permission(None)],
            )
            .rows(
                [r#"FROM "role""#, r#""role"."site_id" = 1"#],
                [
                    role(7, SOURCE, "admin", None),
                    role(8, SOURCE, "editor", Some(7)),
                ],
            )
            .rows(r#"FROM "role""#, [role(107, CLONE, "admin", None)])
    }

    fn with_pages_and_files(database: TestDatabase) -> TestDatabase {
        database
            .rows_once(
                r#"INSERT INTO "page" ("#,
                [page(110, 105, "sample", None, None)],
            )
            .rows(
                r#"INSERT INTO "page" ("#,
                [page(111, 106, "system:empty", None, None)],
            )
            .rows(
                r#"UPDATE "page" SET"#,
                [page(110, 105, "sample", Some(120), None)],
            )
            .rows::<page::Model>(
                [r#"FROM "page""#, r#""page"."source_restricted" = TRUE"#],
                [],
            )
            .rows(
                r#"FROM "page""#,
                [
                    page(10, 5, "sample", Some(20), Some(50)),
                    page(11, 6, "system:empty", None, None),
                ],
            )
            .rows(
                r#"INSERT INTO "page_revision" ("#,
                [page_revision::Model {
                    revision_id: 120,
                    ..sample_revision()
                }],
            )
            .rows(r#"FROM "page_revision""#, [sample_revision()])
            .rows(r#"INSERT INTO "file" ("#, [file(130)])
            .rows(r#"FROM "file""#, [file(30)])
            .rows(r#"INSERT INTO "file_revision" ("#, [file_revision()])
            .rows(r#"FROM "file_revision""#, [file_revision()])
    }

    fn with_forum(database: TestDatabase) -> TestDatabase {
        database
            .rows(r#"INSERT INTO "forum_group" ("#, [forum_group(140)])
            .rows(r#"FROM "forum_group""#, [forum_group(40)])
            .rows(r#"INSERT INTO "forum_category" ("#, [forum_category(141)])
            .rows(r#"FROM "forum_category""#, [forum_category(41)])
            .rows_once(r#"INSERT INTO "forum_thread" ("#, [forum_thread(150, None)])
            .rows(r#"INSERT INTO "forum_thread" ("#, [forum_thread(151, None)])
            .rows(
                r#"FROM "forum_thread""#,
                [forum_thread(50, Some(10)), forum_thread(51, None)],
            )
            .rows_once(
                r#"INSERT INTO "forum_post" ("#,
                [forum_post(160, None, None)],
            )
            .rows(
                r#"INSERT INTO "forum_post" ("#,
                [forum_post(161, None, None)],
            )
            .rows(r#"UPDATE "forum_post" SET"#, [forum_post(160, None, None)])
            .rows(
                r#"FROM "forum_post""#,
                [
                    forum_post(60, None, Some(70)),
                    forum_post(61, Some(60), None),
                ],
            )
            .rows(
                r#"INSERT INTO "forum_post_revision" ("#,
                [forum_post_revision(170)],
            )
            .rows(r#"FROM "forum_post_revision""#, [forum_post_revision(70)])
            .rows(r#"INSERT INTO "forum_post_lock" ("#, [forum_post_lock()])
            .rows(r#"FROM "forum_post_lock""#, [forum_post_lock()])
            .rows(
                r#"INSERT INTO "forum_thread_lock" ("#,
                [forum_thread_lock()],
            )
            .rows(r#"FROM "forum_thread_lock""#, [forum_thread_lock()])
    }

    fn with_details(database: TestDatabase) -> TestDatabase {
        database
            .rows(r#"INSERT INTO "page_parent" ("#, [page_parent()])
            .rows(r#"FROM "page_parent""#, [page_parent()])
            .rows(r#"INSERT INTO "page_connection" ("#, [page_connection(11)])
            .rows(
                r#"FROM "page_connection""#,
                [page_connection(11), page_connection(999)],
            )
            .rows(
                r#"INSERT INTO "page_connection_missing" ("#,
                [missing_connection(SOURCE)],
            )
            .rows(
                r#"FROM "page_connection_missing""#,
                [missing_connection(SOURCE), missing_connection(2)],
            )
            .rows(
                r#"INSERT INTO "page_file_missing" ("#,
                [missing_file(SOURCE)],
            )
            .rows(
                r#"FROM "page_file_missing""#,
                [missing_file(SOURCE), missing_file(2)],
            )
            .rows(r#"INSERT INTO "page_link" ("#, [page_link()])
            .rows(r#"FROM "page_link""#, [page_link()])
            .rows(
                r#"INSERT INTO "page_meta_tag" ("#,
                [page_meta_tag(None, "robots")],
            )
            .rows(
                r#"FROM "page_meta_tag""#,
                [
                    page_meta_tag(Some(10), "description"),
                    page_meta_tag(None, "robots"),
                ],
            )
            .rows(r#"INSERT INTO "page_vote" ("#, [page_vote()])
            .rows(r#"FROM "page_vote""#, [page_vote()])
            .rows(r#"INSERT INTO "page_draft" ("#, [page_draft(None, "new")])
            .rows(
                r#"FROM "page_draft""#,
                [page_draft(Some(10), "sample"), page_draft(None, "new")],
            )
            .rows(
                [r#"FROM "relation""#, r#""relation"."dest_type" = 'page'"#],
                [relation(
                    RelationType::PageWatch,
                    (RelationObjectType::Page, 10),
                    44,
                )],
            )
            .rows(r#"INSERT INTO "site_icon" ("#, [site_icon()])
            .rows(r#"FROM "site_icon""#, [site_icon()])
            .rows(r#"INSERT INTO "filter" ("#, [site_filter()])
            .rows(r#"FROM "filter""#, [site_filter()])
    }

    /// Completes `database`, whose own rules win, with a site that has at least one row in every cloned table.
    fn clonable(database: TestDatabase) -> TestDatabase {
        let database = with_categories_and_roles(with_new_site(database));
        with_details(with_forum(with_pages_and_files(database)))
    }

    async fn clone_site(ctx: &ServiceContext<'_>) -> Result<CloneSiteOutput> {
        let input = CloneSite {
            source: Reference::Id(SOURCE),
            slug: str!("My Clone"),
            ip_address: IP,
        };
        SiteCloneService::clone(ctx, input, SOURCE, ACTOR).await
    }

    #[tokio::test]
    async fn clone_copies_every_table_with_references_to_the_new_rows() {
        let runtime = clonable(TestDatabase::new()).start().await;
        let ctx = runtime.ctx();
        let output = clone_site(&ctx).await.unwrap();
        assert_eq!(output.site_id, CLONE);
        assert_eq!(output.site_user_id, CLONE_SITE_USER);
        assert_eq!(output.slug, "my-clone");
        assert_eq!(output.page_count, 2);
        assert_eq!(output.revision_count, 1);
        assert_eq!(output.file_count, 1);

        let statements = runtime.statements();
        assert_eq!(statements.last().unwrap(), "COMMIT");
        for (table, values) in [
            ("page_category", "NULL, 9, '_default'"),
            ("role", "VALUES (9, 'editor'"),
            ("role_permission", "VALUES (107, 9, 'page', 105, "),
            ("role_permission", "VALUES (107, 9, 'page', NULL, "),
            ("user_role", "VALUES (42, 107, 9, "),
            ("page", "FALSE, 9, NULL, 105, 'sample', NULL"),
            ("page", "FALSE, 9, NULL, 106, 'system:empty', NULL"),
            ("page_revision", "NULL, 0, 110, 9, 1, "),
            ("file", ", 110, 9)"),
            ("file_revision", "0, 130, 110, 9, 42, 'a.png'"),
            ("forum_group", "VALUES (9, 42, "),
            ("forum_category", "VALUES (140, 9, 42, "),
            ("forum_thread", "VALUES (141, 140, 9, 110, 42, "),
            ("forum_thread", "VALUES (141, 140, 9, NULL, 42, "),
            ("forum_post_revision", "VALUES (160, 150, 141, 140, 9, 42, "),
            ("forum_post_lock", "160, 42, 'spam'"),
            ("forum_thread_lock", "FALSE, 150, 42, 'heated'"),
            ("page_parent", "VALUES (110, 111, "),
            ("page_connection", "VALUES (110, 111, "),
            ("page_connection", "VALUES (110, 999, "),
            ("page_connection_missing", "VALUES (110, 9, 'nowhere'"),
            ("page_connection_missing", "VALUES (110, 2, 'nowhere'"),
            ("page_file_missing", "VALUES (110, 9, 'nowhere', 'gone.png'"),
            ("page_file_missing", "VALUES (110, 2, 'nowhere', 'gone.png'"),
            ("page_link", "VALUES (110, 'https://example.com'"),
            ("page_meta_tag", "VALUES (9, 110, 'description'"),
            ("page_meta_tag", "VALUES (9, NULL, 'robots'"),
            ("page_vote", "FALSE, 110, 42, 'points', 1)"),
            ("page_draft", "NULL, 9, 110, 42, 'sample'"),
            ("page_draft", "NULL, 9, NULL, 42, 'new'"),
            ("relation", "'page', 110, 'user', 44, "),
            ("site_icon", "VALUES (9, 'favicon'"),
            ("filter", "NULL, NULL, 9, "),
        ] {
            let insert = format!(r#"INSERT INTO "{table}" ("#);
            assert_eq!(
                runtime.count([insert.as_str(), values]),
                1,
                "{insert}{values}"
            );
        }
        let posts = [
            r#"INSERT INTO "forum_post" ("#,
            "VALUES (NULL, 150, 141, 140, 9, 42, ",
        ];
        assert_eq!(runtime.count(posts), 2);
        for update in [
            r#"UPDATE "page_category" SET "template_page_id" = 110 WHERE "page_category"."category_id" = 105"#,
            r#"UPDATE "page_category" SET "template_page_id" = NULL WHERE "page_category"."category_id" = 106"#,
            r#"UPDATE "role" SET "parent_role_id" = NULL WHERE "role"."role_id" = 107"#,
            r#"UPDATE "role" SET "parent_role_id" = 107 WHERE "role"."role_id" = 108"#,
            r#"UPDATE "page" SET "latest_revision_id" = 120 WHERE "page"."page_id" = 110"#,
            r#"UPDATE "page" SET "latest_revision_id" = NULL WHERE "page"."page_id" = 111"#,
            r#"UPDATE "page" SET "discussion_thread_id" = 150 WHERE "page"."page_id" = 110"#,
            r#"UPDATE "page" SET "discussion_thread_id" = NULL WHERE "page"."page_id" = 111"#,
            r#"UPDATE "forum_post" SET "parent_post_id" = NULL WHERE "forum_post"."forum_post_id" = 160"#,
            r#"UPDATE "forum_post" SET "parent_post_id" = 160 WHERE "forum_post"."forum_post_id" = 161"#,
            r#"UPDATE "forum_post" SET "latest_revision_id" = 170 WHERE "forum_post"."forum_post_id" = 160"#,
            r#"UPDATE "forum_post" SET "latest_revision_id" = NULL WHERE "forum_post"."forum_post_id" = 161"#,
        ] {
            assert_eq!(runtime.count(update), 1, "{update}");
        }

        let site = statements
            .iter()
            .find(|sql| sql.starts_with(r#"UPDATE "site" SET"#))
            .unwrap();
        for setting in [
            r#""access_policy" = 'private'"#,
            r#""slug" = 'my-clone'"#,
            r#""master_admin_user_id" = 42"#,
            r#""layout" = 'wikidot'"#,
            r#""site"."site_id" = 9"#,
        ] {
            assert!(site.contains(setting), "{setting}: {site}");
        }

        let actions = ctx.drain_post_commit_actions_vec().unwrap();
        assert!(actions.iter().any(|action| matches!(
            action,
            PostCommitAction::PermissionUser {
                site_id: CLONE,
                user_id: ACTOR,
            }
        )));
    }

    #[tokio::test]
    async fn clone_that_fails_at_the_last_step_leaves_nothing_behind() {
        let database = TestDatabase::new().fails(r#"INSERT INTO "filter""#);
        let runtime = clonable(database).start().await;
        let ctx = runtime.ctx();
        let error = clone_site(&ctx).await.unwrap_err();
        assert_eq!(error.error_type, ErrorType::Site);
        assert_eq!(error.message, "failed to clone site details");
        assert_eq!(runtime.statements().last().unwrap(), "ROLLBACK");
        assert_eq!(runtime.count("COMMIT"), 0);
        assert!(ctx.drain_post_commit_actions_vec().unwrap().is_empty());
    }

    #[tokio::test]
    async fn clone_reports_a_database_failure_at_every_statement() {
        let runtime = clonable(TestDatabase::new()).start().await;
        let failures = runtime.assert_every_failure_is_reported(clone_site).await;
        // The last repetition ran without a failure between its own BEGIN and COMMIT.
        assert_eq!(runtime.statements().len(), failures + 2);
    }

    #[tokio::test]
    async fn missing_and_deleted_sites_cannot_be_cloned() {
        let deleted = site::Model {
            deleted_at: Some(EPOCH),
            ..sample_site(SOURCE, "source-wiki")
        };
        for (sites, expected) in [
            (Vec::new(), ErrorType::SiteNotFound),
            (vec![deleted], ErrorType::Site),
        ] {
            let runtime = TestDatabase::new()
                .rows(r#"FROM "site""#, sites)
                .start()
                .await;
            let error = clone_site(&runtime.ctx()).await.unwrap_err();
            assert_eq!(error.error_type, expected);
            assert_eq!(runtime.count("INSERT"), 0);
            assert_eq!(runtime.statements().last().unwrap(), "ROLLBACK");
        }
    }

    fn restricted_page(
        source_restricted: bool,
        history_restricted: bool,
    ) -> TestDatabase {
        let restricted = page::Model {
            source_restricted,
            history_restricted,
            ..sample_page()
        };
        TestDatabase::new()
            .rows(
                [r#"FROM "page""#, r#""page"."history_restricted" = TRUE"#],
                [restricted],
            )
            .rows(
                [r#"FROM "site""#, r#""site"."site_id" = 1"#],
                [sample_site(SOURCE, "source-wiki")],
            )
    }

    #[tokio::test]
    async fn restricted_pages_the_actor_cannot_read_stop_the_clone() {
        for (source, history, hidden) in [
            (true, false, "restricted source"),
            (false, true, "restricted history"),
            (true, true, "restricted source"),
        ] {
            let runtime = restricted_page(source, history).start().await;
            let error = clone_site(&runtime.ctx()).await.unwrap_err();
            assert_eq!(error.error_type, ErrorType::PermissionDenied);
            assert!(error.message.contains("page ID 10"), "{}", error.message);
            assert!(error.message.contains(hidden), "{}", error.message);
            assert_eq!(runtime.count("INSERT"), 0);
            assert_eq!(runtime.statements().last().unwrap(), "ROLLBACK");
        }
    }

    async fn check_restricted_pages(ctx: &ServiceContext<'_>) -> Result<()> {
        SiteCloneService::ensure_actor_may_clone_restricted_pages(ctx, SOURCE, ACTOR)
            .await
    }

    #[tokio::test]
    async fn restricted_pages_may_be_cloned_by_an_actor_who_can_read_them() {
        for (source, history) in [(true, false), (false, true), (true, true)] {
            let runtime = restricted_page(source, history)
                .grants([(Resource::Page, Action::BypassLock)])
                .start()
                .await;
            check_restricted_pages(&runtime.ctx()).await.unwrap();
            assert_eq!(
                runtime.count(r#"WHERE "page"."site_id" = 1 AND ("page"."source_restricted" = TRUE OR "page"."history_restricted" = TRUE)"#),
                1
            );
            let failures = runtime
                .assert_every_failure_is_reported(check_restricted_pages)
                .await;
            assert!(failures > 1, "permission lookups are part of the check");
        }
    }

    async fn clone_relations(ctx: &ServiceContext<'_>) -> Result<()> {
        let mut maps = CloneMaps::default();
        maps.pages.insert(10, 110);
        SiteCloneService::clone_relations(
            ctx.transaction(),
            SOURCE,
            CLONE,
            SOURCE_SITE_USER,
            CLONE_SITE_USER,
            &maps,
        )
        .await
    }

    #[tokio::test]
    async fn relations_move_to_the_clone_except_identity_and_membership() {
        let site = (RelationObjectType::Site, SOURCE);
        let page = (RelationObjectType::Page, 10);
        let ban_by_the_site = relation::Model {
            created_by: SOURCE_SITE_USER,
            ..relation(RelationType::SiteBan, site, 43)
        };
        let script = Script::default()
            .rows([
                relation(RelationType::SiteUser, site, SOURCE_SITE_USER),
                relation(RelationType::SiteMember, site, ACTOR),
                relation(RelationType::SiteBlock, site, ACTOR),
                relation(RelationType::PageStar, page, SOURCE_SITE_USER),
                ban_by_the_site,
                relation(RelationType::PageWatch, page, 44),
            ])
            .rows([membership()])
            .rows([membership()]);
        let (output, sql) = script.run(clone_relations).await;
        output.unwrap();
        assert!(
            sql[0].contains(
                r#""relation"."dest_type" = 'site' AND "relation"."dest_id" = 1"#
            )
        );
        assert!(sql[0].contains(
            r#""relation"."dest_type" = 'page' AND "relation"."dest_id" IN (10)"#
        ));
        assert!(
            sql[1].contains("'ban', 'site', 9, 'user', 43, '{}', 77, "),
            "{}",
            sql[1]
        );
        assert!(
            sql[2].contains("'watch', 'page', 110, 'user', 44, '{}', 43, "),
            "{}",
            sql[2]
        );
        script
            .assert_failures_surface(ErrorType::Site, clone_relations)
            .await;
    }

    #[tokio::test]
    async fn ended_relations_keep_who_ended_them() {
        let page = (RelationObjectType::Page, 10);
        let overwritten = relation::Model {
            overwritten_by: Some(45),
            overwritten_at: Some(EPOCH),
            ..relation(RelationType::PageStar, page, ACTOR)
        };
        let deleted = relation::Model {
            deleted_by: Some(46),
            deleted_at: Some(EPOCH),
            ..relation(RelationType::PageWatch, page, ACTOR)
        };
        let (output, sql) = Script::default()
            .rows([overwritten, deleted])
            .rows([membership()])
            .rows([membership()])
            .run(clone_relations)
            .await;
        output.unwrap();
        // The database refuses a row that has only one half of either pair.
        assert!(sql[1].contains("', 45, '"), "{}", sql[1]);
        assert!(sql[1].contains("', NULL, NULL)"), "{}", sql[1]);
        assert!(sql[2].contains("', NULL, NULL, 46, '"), "{}", sql[2]);
    }

    #[tokio::test]
    async fn relations_that_cannot_be_moved_stop_the_clone() {
        for (dest, message) in [
            (
                (RelationObjectType::User, 43),
                "clone encountered an unsupported relation",
            ),
            (
                (RelationObjectType::Page, 12),
                "clone cannot resolve page ID 12",
            ),
        ] {
            let (output, _) = Script::default()
                .rows([relation(RelationType::PageWatch, dest, ACTOR)])
                .run(clone_relations)
                .await;
            let error = output.unwrap_err();
            assert_eq!(error.error_type, ErrorType::Site);
            assert_eq!(error.message, message);
        }
    }
}
