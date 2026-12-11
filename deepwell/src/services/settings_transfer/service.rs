/*
 * services/settings_transfer/service.rs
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

use super::structs::{
    BanSettingsDocument, CATEGORY_BANS, CATEGORY_FORUM_STRUCTURE, CATEGORY_GENERAL,
    CATEGORY_MEMBERSHIP, CATEGORY_PAGE_CATEGORIES, CATEGORY_ROLES,
    ForumCategorySettingsDocument, ForumGroupSettingsDocument,
    ForumStructureSettingsDocument, GeneralSettingsDocument, MembershipCategoryDocument,
    MembershipInvitationDocument, MembershipRecordDocument, MembershipSettingsDocument,
    PageCategorySettingsDocument, RoleSettingsDocument, SITE_SETTINGS_TRANSFER_FORMAT,
    SITE_SETTINGS_TRANSFER_VERSION, SUPPORTED_CATEGORIES, SiteSettingsDocument,
    SiteSettingsImportOutput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_category::{
    self, Entity as ForumCategory, Model as ForumCategoryModel,
};
use crate::models::forum_group::{self, Entity as ForumGroup, Model as ForumGroupModel};
use crate::models::page::Entity as Page;
use crate::models::page_category::Model as PageCategoryModel;
use crate::models::relation;
use crate::models::site::Model as SiteModel;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::category::UpdateCategoryBody;
use crate::services::permission::PermissionService;
use crate::services::permission::resolve_category_slug;
use crate::services::relation::{
    CreateSiteBan, CreateSiteMember, RelationDirection, RelationObject,
    RelationReference, SiteBanData, SiteMemberAccepted, SiteMemberData,
};
use crate::services::role::{
    InternalCreateRoleInput, RoleService, UpdateRoleInput, UpdateRolePermissionsInput,
    is_reserved_role_name, normalize_role_name_for_reservation,
};
use crate::services::site::UpdateSiteBody;
use crate::services::user::User as AccountUser;
use crate::services::{
    CategoryService, ForumService, PageService, RelationService, ServiceContext,
    SiteService, UserService,
};
use crate::types::{Bytes, Maybe, Permission, Reference, RelationType};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, Set, Statement, TransactionTrait, Value,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

#[derive(Debug)]
pub struct SettingsTransferService;

struct ImportFailure {
    category: String,
    field: Option<String>,
    message: String,
}

impl ImportFailure {
    fn new(
        category: impl Into<String>,
        field: Option<&str>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            category: category.into(),
            field: field.map(str::to_owned),
            message: message.into(),
        }
    }
}

#[derive(Debug, FromQueryResult)]
struct MembershipInvitationExportRow {
    sender_user_id: i64,
    email: String,
    recipient_name: String,
    message: String,
    to_contacts: bool,
    delivered: bool,
    attempts: i16,
    created_at: time::OffsetDateTime,
}

struct ResolvedMembershipRecord {
    user_id: i64,
    metadata: SiteMemberData,
    joined_at: Option<time::OffsetDateTime>,
}

struct ResolvedMembershipInvitation {
    email: String,
    sender_user_id: i64,
    recipient_name: String,
    message: String,
    to_contacts: bool,
    delivered: bool,
    attempts: i16,
    created_at: time::OffsetDateTime,
}

impl SettingsTransferService {
    pub async fn export(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        requested_categories: Option<Vec<String>>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<(Bytes<'static>, Vec<String>)> {
        let make_error = || {
            Error::new(
                format!("failed to export site settings for site ID {site_id}"),
                ErrorType::Site,
            )
        };

        let categories =
            Self::resolve_categories(requested_categories).or_raise(make_error)?;
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let document = Self::build_document(ctx, &site, &categories)
            .await
            .or_raise(make_error)?;
        let toml = Self::serialize_document(&document).or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteSettingsExport {
                site_id,
                user_id: actor_user_id,
                categories: categories.clone(),
            },
        )
        .await
        .or_raise(make_error)?;

        Ok((Bytes::from(toml.into_bytes()), categories))
    }

    pub async fn import(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        document_bytes: Bytes<'static>,
        requested_categories: Option<Vec<String>>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<SiteSettingsImportOutput> {
        let make_error = || {
            Error::new(
                format!("failed to import site settings for site ID {site_id}"),
                ErrorType::Site,
            )
        };

        let document_text =
            std::str::from_utf8(document_bytes.as_ref()).map_err(|_| {
                Error::new(
                    "settings transfer document must be valid UTF-8 TOML",
                    ErrorType::BadRequest,
                )
            })?;
        let document = Self::parse_document(document_text)?;

        let categories =
            Self::resolve_import_categories(requested_categories, &document)?;
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(make_error)?;
        let snapshot_document = Self::build_document(ctx, &site, &categories)
            .await
            .or_raise(make_error)?;
        let snapshot =
            Self::serialize_document(&snapshot_document).or_raise(make_error)?;

        let nested = ctx.transaction().begin().await.or_raise(make_error)?;
        let nested_ctx = ctx.with_transaction(&nested);
        let apply_result = Self::apply_document(
            &nested_ctx,
            site_id,
            &document,
            &categories,
            actor_user_id,
            ip_address,
        )
        .await;

        match apply_result {
            Ok(()) => {
                let post_commit_actions = nested_ctx
                    .drain_post_commit_actions_vec()
                    .or_raise(make_error)?;
                nested.commit().await.or_raise(make_error)?;
                ctx.absorb_post_commit_actions(post_commit_actions)
                    .or_raise(make_error)?;
                if categories.iter().any(|c| c == CATEGORY_GENERAL) {
                    ctx.invalidate_site_read_cache(site_id);
                }
                if categories.iter().any(|c| c == CATEGORY_PAGE_CATEGORIES) {
                    ctx.invalidate_category_read_cache(site_id);
                }
                AuditService::log(
                    ctx,
                    ip_address,
                    AuditEvent::SiteSettingsImport {
                        site_id,
                        user_id: actor_user_id,
                        categories: categories.clone(),
                    },
                )
                .await
                .or_raise(make_error)?;
                Ok(SiteSettingsImportOutput {
                    snapshot: Bytes::from(snapshot.into_bytes()),
                    applied_categories: categories,
                    failed_category: None,
                    failed_field: None,
                    error: None,
                })
            }
            Err(failure) => {
                nested.rollback().await.or_raise(make_error)?;
                Ok(SiteSettingsImportOutput {
                    snapshot: Bytes::from(snapshot.into_bytes()),
                    applied_categories: Vec::new(),
                    failed_category: Some(failure.category),
                    failed_field: failure.field,
                    error: Some(failure.message),
                })
            }
        }
    }

    fn resolve_categories(requested: Option<Vec<String>>) -> Result<Vec<String>> {
        let Some(requested) = requested else {
            return Ok(SUPPORTED_CATEGORIES
                .iter()
                .map(|value| (*value).to_string())
                .collect());
        };
        if requested.is_empty() {
            return Err(Error::new(
                "at least one settings category must be selected",
                ErrorType::BadRequest,
            )
            .into());
        }
        let mut seen = BTreeSet::new();
        let mut categories = Vec::new();
        for category in requested {
            let key = category.trim();
            if key.is_empty() {
                return Err(Error::new(
                    "settings category name cannot be empty",
                    ErrorType::BadRequest,
                )
                .into());
            }
            if !SUPPORTED_CATEGORIES.contains(&key) {
                return Err(Error::new(
                    format!("unsupported settings category '{key}'"),
                    ErrorType::BadRequest,
                )
                .into());
            }
            if seen.insert(key.to_string()) {
                categories.push(key.to_string());
            }
        }
        Ok(categories)
    }

    fn resolve_import_categories(
        requested: Option<Vec<String>>,
        document: &SiteSettingsDocument,
    ) -> Result<Vec<String>> {
        let requested = Self::resolve_categories(requested)?;
        let mut categories = Vec::new();
        for category in requested {
            let present = match category.as_str() {
                CATEGORY_GENERAL => document.general.is_some(),
                CATEGORY_PAGE_CATEGORIES => document.page_categories.is_some(),
                CATEGORY_BANS => document.bans.is_some(),
                CATEGORY_ROLES => document.roles.is_some(),
                CATEGORY_FORUM_STRUCTURE => document.forum_structure.is_some(),
                CATEGORY_MEMBERSHIP => document.membership.is_some(),
                _ => false,
            };
            if present {
                categories.push(category);
            }
        }
        if categories.is_empty() {
            return Err(Error::new(
                "settings transfer document does not contain any selected category",
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(categories)
    }

    fn parse_document(text: &str) -> Result<SiteSettingsDocument> {
        let document: SiteSettingsDocument = toml::from_str(text).map_err(|err| {
            Error::new(
                format!("invalid settings transfer TOML: {err}"),
                ErrorType::BadRequest,
            )
        })?;
        if document.format != SITE_SETTINGS_TRANSFER_FORMAT {
            return Err(Error::new(
                format!("unsupported settings transfer format '{}'", document.format),
                ErrorType::BadRequest,
            )
            .into());
        }
        if document.version != SITE_SETTINGS_TRANSFER_VERSION {
            return Err(Error::new(
                format!("unsupported settings transfer version {}", document.version),
                ErrorType::BadRequest,
            )
            .into());
        }
        Ok(document)
    }

    fn serialize_document(document: &SiteSettingsDocument) -> Result<String> {
        toml::to_string_pretty(document).map_err(|err| {
            Error::new(
                format!("failed to serialize settings transfer document: {err}"),
                ErrorType::Site,
            )
            .into()
        })
    }

    async fn build_document(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        categories: &[String],
    ) -> Result<SiteSettingsDocument> {
        let exported_at = time::OffsetDateTime::now_utc().format(&Rfc3339).ok();
        let mut document = SiteSettingsDocument {
            format: SITE_SETTINGS_TRANSFER_FORMAT.to_string(),
            version: SITE_SETTINGS_TRANSFER_VERSION,
            exported_at,
            general: None,
            page_categories: None,
            bans: None,
            roles: None,
            forum_structure: None,
            membership: None,
        };

        for category in categories {
            match category.as_str() {
                CATEGORY_GENERAL => {
                    document.general = Some(Self::export_general(site));
                }
                CATEGORY_PAGE_CATEGORIES => {
                    let page_categories =
                        CategoryService::get_all(ctx, site.site_id).await?;
                    document.page_categories = Some(
                        Self::export_page_categories(ctx, site.site_id, page_categories)
                            .await?,
                    );
                }
                CATEGORY_BANS => {
                    document.bans = Some(Self::export_bans(ctx, site.site_id).await?);
                }
                CATEGORY_ROLES => {
                    document.roles = Some(Self::export_roles(ctx, site.site_id).await?);
                }
                CATEGORY_FORUM_STRUCTURE => {
                    document.forum_structure =
                        Some(Self::export_forum_structure(ctx, site.site_id).await?);
                }
                CATEGORY_MEMBERSHIP => {
                    document.membership =
                        Some(Self::export_membership(ctx, site.site_id).await?);
                }
                _ => {}
            }
        }

        Ok(document)
    }

    fn export_general(site: &SiteModel) -> GeneralSettingsDocument {
        GeneralSettingsDocument {
            name: site.name.clone(),
            tagline: site.tagline.clone(),
            description: site.description.clone(),
            default_page: site.default_page.clone(),
            welcome_page: site.welcome_page.clone(),
            locale: site.locale.clone(),
            access_policy: site.access_policy,
            layout: site
                .layout
                .as_deref()
                .and_then(|value| crate::types::parse_layout(value).ok()),
            license: site.license,
            top_bar_page: site.top_bar_page.clone(),
            side_bar_page: site.side_bar_page.clone(),
            preferred_domain: site.preferred_domain.clone(),
            forum_max_nest_level: site.forum_max_nest_level,
            favicon_source: site.favicon_source.clone(),
            ios_icon_source: site.ios_icon_source.clone(),
            windows_tile_source: site.windows_tile_source.clone(),
            google_analytics: crate::services::settings::GoogleAnalyticsSettings {
                enabled: site.google_analytics_enabled,
                profile: site.google_analytics_profile.clone(),
            },
            toolbars: crate::services::settings::ToolbarSettings {
                top: site.show_top_toolbar,
                bottom: site.show_bottom_toolbar,
                promote: site.promote_on_other_sites,
            },
            membership: MembershipSettingsDocument {
                application_enabled: site.membership_by_application,
                password_enabled: site.membership_by_password,
                application_decline_message: site
                    .membership_application_decline_message
                    .clone(),
                minimum_age: site.membership_minimum_age,
                application_cooldown_days: site.membership_application_cooldown_days,
                application_instructions: site
                    .membership_application_instructions
                    .clone(),
                required_read_page: site.membership_required_read_page.clone(),
            },
            ban_search_enabled: site.ban_search_enabled,
            forum_enabled: site.forum_enabled,
            mailto_enabled: site.mailto_enabled,
            forum_signatures_enabled: site.forum_signatures_enabled,
            forum_allow_self_delete: site.forum_allow_self_delete,
            forum_necropost_threshold_days: site.forum_necropost_threshold_days,
            forum_necropost_block: site.forum_necropost_block,
            forum_collapsible_word_limit: site.forum_collapsible_word_limit,
            block_cross_site_includes: site.block_cross_site_includes,
            enable_legacy_includes: site.enable_legacy_includes,
            allow_ad_hoc_tags: site.allow_ad_hoc_tags,
            enable_section_editing: site.enable_section_editing,
            enable_append_editing: site.enable_append_editing,
            enable_data_forms: site.enable_data_forms,
            page_tags_help_copy: site.page_tags_help_copy.clone(),
            initial_score: site.initial_score,
            require_deletion_message: site.require_deletion_message,
            restrict_new_category_creation: site.restrict_new_category_creation,
            exclude_deleted_user_votes: site.exclude_deleted_user_votes,
            exclude_banned_user_votes: site.exclude_banned_user_votes,
            exclude_departed_user_votes: site.exclude_departed_user_votes,
            nice_score_easter_egg: site.nice_score_easter_egg,
            delete_fragments_with_parent: site.delete_fragments_with_parent,
            hide_individual_votes: site.hide_individual_votes,
            karma_enabled: site.karma_enabled,
            max_image_file_size_bytes: site.max_image_file_size_bytes,
            max_image_width: site.max_image_width,
            max_image_height: site.max_image_height,
            forum_summary_wrap_length: site.forum_summary_wrap_length,
            forum_post_wrap_length: site.forum_post_wrap_length,
            hide_score_before_vote: site.hide_score_before_vote,
            self_vote_blocked_values: site.self_vote_blocked_values.clone(),
            editor_layout: site
                .editor_layout
                .as_ref()
                .and_then(crate::services::settings::EditorLayoutConfig::from_json),
            deny_empty_pages: site.deny_empty_pages,
            drafts_enabled: site.drafts_enabled,
            draft_expiry_days: site.draft_expiry_days,
            draft_require_discard_confirm: site.draft_require_discard_confirm,
        }
    }

    async fn export_page_categories(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        categories: Vec<PageCategoryModel>,
    ) -> Result<Vec<PageCategorySettingsDocument>> {
        let mut exported = Vec::with_capacity(categories.len());
        for category in categories {
            let template_page = match category.template_page_id {
                Some(page_id) => {
                    let page =
                        PageService::get_optional(ctx, site_id, Reference::Id(page_id))
                            .await?;
                    page.map(|p| p.slug)
                }
                None => None,
            };
            let theme = Self::theme_from_storage(
                &category.theme_kind,
                category.theme_builtin_id,
                category.theme_external_url.as_deref(),
                category.theme_custom_css.as_deref(),
            );
            exported.push(PageCategorySettingsDocument {
                slug: category.slug.clone(),
                top_bar_page: category.top_bar_page.clone(),
                side_bar_page: category.side_bar_page.clone(),
                template_page,
                license: category.license.clone(),
                license_other: category.license_other.clone(),
                rating_enabled: category.rating_enabled,
                rating_permission: category.rating_permission.as_deref().and_then(
                    crate::services::settings::PageRatingPermission::from_storage,
                ),
                rating_visibility: category.rating_visibility.as_deref().and_then(
                    crate::services::settings::PageRatingVisibility::from_storage,
                ),
                rating_type: category
                    .rating_type
                    .as_deref()
                    .and_then(crate::services::settings::PageRatingType::from_storage),
                rating_hide_duration_seconds: category.rating_hide_duration_seconds,
                hide_score_before_vote: category.hide_score_before_vote,
                self_vote_blocked_values: category.self_vote_blocked_values.clone(),
                per_page_discussion: category.per_page_discussion,
                theme,
                autonumber_enabled: category.autonumber_enabled,
                pull_requests_enabled: category.pull_requests_enabled,
            });
        }
        Ok(exported)
    }

    async fn export_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<BanSettingsDocument>> {
        let relations = RelationService::get_site_ban_entries(
            ctx,
            RelationObject::Site(site_id),
            RelationDirection::Dest,
        )
        .await?;

        let mut bans = Vec::with_capacity(relations.len());
        for relation in relations {
            let metadata: SiteBanData =
                serde_json::from_value(relation.metadata.clone()).map_err(|err| {
                    Error::new(
                        format!(
                            "failed to deserialize ban metadata for relation ID {}: {err}",
                            relation.relation_id,
                        ),
                        ErrorType::Site,
                    )
                })?;

            let user = UserService::get(ctx, Reference::Id(relation.from_id)).await?;
            let user_slug = user.slug().ok_or_else(|| {
                Error::new(
                    format!(
                        "cannot export ban for user ID {}: user has no portable slug",
                        relation.from_id,
                    ),
                    ErrorType::BadRequest,
                )
            })?;

            let created_at = relation.created_at.format(&Rfc3339).ok();
            bans.push(BanSettingsDocument {
                user_slug: user_slug.to_string(),
                public_reason: metadata.public_reason,
                private_reason: metadata.private_reason,
                banned_until: metadata.banned_until,
                created_at,
            });
        }

        bans.sort_by(|a, b| a.user_slug.cmp(&b.user_slug));
        Ok(bans)
    }

    async fn export_roles(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<RoleSettingsDocument>> {
        let roles = RoleService::get_all_roles_for_site(ctx, site_id).await?;
        let role_name_by_id: BTreeMap<i64, String> =
            roles.iter().map(|r| (r.role_id, r.name.clone())).collect();

        let mut exported = Vec::with_capacity(roles.len());
        for role in &roles {
            let permissions = PermissionService::get_permissions_for_role(
                ctx,
                crate::services::role::GetRolePermissionsInput {
                    site_id,
                    role_reference: Reference::Id(role.role_id),
                    human_readable_categories: false,
                },
            )
            .await?;

            let mut permission_strings = Vec::with_capacity(permissions.len());
            for perm in permissions {
                let perm_string =
                    Self::permission_to_portable_string(ctx, site_id, &perm).await?;
                permission_strings.push(perm_string);
            }
            permission_strings.sort();
            permission_strings.dedup();

            let parent_role = match role.parent_role_id {
                Some(parent_id) => {
                    Some(role_name_by_id.get(&parent_id).cloned().ok_or_else(|| {
                        Error::new(
                            format!(
                                "cannot export role '{}': parent role ID {} not found",
                                role.name, parent_id,
                            ),
                            ErrorType::Site,
                        )
                    })?)
                }
                None => None,
            };

            exported.push(RoleSettingsDocument {
                name: role.name.clone(),
                description: role.description.clone(),
                is_virtual: role.is_virtual,
                parent_role,
                permissions: permission_strings,
            });
        }

        exported.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(exported)
    }

    async fn export_forum_structure(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<ForumStructureSettingsDocument> {
        let structure = ForumService::get_structure(
            ctx,
            crate::services::forum::GetForumStructure {
                site_id,
                include_deleted: false,
                visible_groups_only: false,
            },
        )
        .await?;

        let mut groups = Vec::with_capacity(structure.len());
        let mut categories = Vec::new();
        for entry in structure {
            let group_name = entry.group.name.clone();
            groups.push(ForumGroupSettingsDocument {
                name: group_name.clone(),
                description: entry.group.description,
                visible: entry.group.visible,
                sort_index: entry.group.sort_index,
            });
            for category in entry.categories {
                categories.push(ForumCategorySettingsDocument {
                    name: category.name,
                    group: group_name.clone(),
                    description: category.description,
                    sort_index: category.sort_index,
                    max_nest_level: category.max_nest_level,
                    per_page_discussion: category.per_page_discussion,
                    layout: category.layout,
                });
            }
        }

        groups.sort_by(|a, b| {
            a.sort_index
                .cmp(&b.sort_index)
                .then_with(|| a.name.cmp(&b.name))
        });
        categories.sort_by(|a, b| {
            a.group
                .cmp(&b.group)
                .then_with(|| a.sort_index.cmp(&b.sort_index))
                .then_with(|| a.name.cmp(&b.name))
        });

        Ok(ForumStructureSettingsDocument { groups, categories })
    }

    async fn export_membership(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<MembershipCategoryDocument> {
        let relations = RelationService::get_entries(
            ctx,
            RelationType::SiteMember,
            RelationObject::Site(site_id),
            RelationDirection::Dest,
        )
        .await?;

        let mut members = Vec::with_capacity(relations.len());
        for relation in relations {
            let metadata: SiteMemberData =
                serde_json::from_value(relation.metadata.clone()).map_err(|err| {
                    Error::new(
                        format!(
                            "failed to deserialize membership metadata for relation ID {}: {err}",
                            relation.relation_id,
                        ),
                        ErrorType::Site,
                    )
                })?;
            let user = UserService::get(ctx, Reference::Id(relation.from_id)).await?;
            let user_slug = Self::export_user_slug(&user, relation.from_id)?;

            let (accepted_cause, accepted_user_slug) = match metadata.accepted {
                SiteMemberAccepted::CreatedSite => ("created_site".to_string(), None),
                SiteMemberAccepted::SelfJoined => ("self_joined".to_string(), None),
                SiteMemberAccepted::Password => ("password".to_string(), None),
                SiteMemberAccepted::Imported => ("imported".to_string(), None),
                SiteMemberAccepted::Accepted(user_id) => {
                    let accepted_user =
                        UserService::get(ctx, Reference::Id(user_id)).await?;
                    (
                        "accepted".to_string(),
                        Some(Self::export_user_slug(&accepted_user, user_id)?),
                    )
                }
                SiteMemberAccepted::Invitation(user_id) => {
                    let invited_user =
                        UserService::get(ctx, Reference::Id(user_id)).await?;
                    (
                        "invitation".to_string(),
                        Some(Self::export_user_slug(&invited_user, user_id)?),
                    )
                }
            };

            members.push(MembershipRecordDocument {
                user_slug,
                accepted_cause,
                accepted_user_slug,
                joined_at: relation.created_at.format(&Rfc3339).ok(),
            });
        }
        members.sort_by(|a, b| a.user_slug.cmp(&b.user_slug));

        let transaction = ctx.transaction();
        let invitation_rows = MembershipInvitationExportRow::find_by_statement(
            Statement::from_sql_and_values(
                transaction.get_database_backend(),
                r#"
SELECT sender_user_id, email, recipient_name, message, to_contacts,
       delivered, attempts, created_at
FROM membership_email_invitation
WHERE site_id = $1 AND accepted = FALSE
ORDER BY email ASC, invitation_id ASC
                "#,
                [Value::from(site_id)],
            ),
        )
        .all(transaction)
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to export membership invitations for site ID {site_id}"),
                ErrorType::Site,
            )
        })?;

        let mut invitations = Vec::with_capacity(invitation_rows.len());
        for row in invitation_rows {
            let sender = UserService::get(ctx, Reference::Id(row.sender_user_id)).await?;
            invitations.push(MembershipInvitationDocument {
                email: row.email,
                sender_user_slug: Self::export_user_slug(&sender, row.sender_user_id)?,
                recipient_name: row.recipient_name,
                message: row.message,
                to_contacts: row.to_contacts,
                delivered: row.delivered,
                attempts: row.attempts,
                accepted: false,
                created_at: row.created_at.format(&Rfc3339).ok(),
            });
        }

        Ok(MembershipCategoryDocument {
            members,
            invitations,
        })
    }

    fn export_user_slug(user: &AccountUser, user_id: i64) -> Result<String> {
        user.slug().map(str::to_owned).ok_or_else(|| {
            Error::new(
                format!(
                    "cannot export membership data for user ID {user_id}: user has no portable slug",
                ),
                ErrorType::BadRequest,
            )
            .into()
        })
    }

    async fn permission_to_portable_string(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        permission: &Permission<'static>,
    ) -> Result<String> {
        match &permission.resource_category {
            None => Ok(format!(
                "{}:{}",
                permission.resource_type, permission.action
            )),
            Some(category_ref) => {
                let category_slug = resolve_category_slug(
                    ctx,
                    site_id,
                    permission.resource_type,
                    category_ref,
                )
                .await?
                .ok_or_else(|| {
                    Error::new(
                        format!(
                            "cannot export permission {}:{}: category could not be resolved to a portable slug",
                            permission.resource_type, permission.action,
                        ),
                        ErrorType::BadRequest,
                    )
                })?;
                Ok(format!(
                    "{}:{}:{}",
                    permission.resource_type, category_slug, permission.action
                ))
            }
        }
    }

    async fn apply_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        bans: &[BanSettingsDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        let mut seen_slugs = BTreeSet::new();
        for (index, ban) in bans.iter().enumerate() {
            let slug = ban.user_slug.trim();
            if slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: user_slug cannot be empty"),
                ));
            }
            if !seen_slugs.insert(slug.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: duplicate user_slug '{slug}'"),
                ));
            }

            let user = UserService::get(
                ctx,
                Reference::Slug(std::borrow::Cow::Borrowed(slug)),
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: failed to resolve user '{slug}': {err}"),
                )
            })?;

            let user_id = user.user_id();
            if user_id == 0 {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!(
                        "ban record {index}: user '{slug}' is not a valid ban target"
                    ),
                ));
            }

            let target_is_active = match &user {
                crate::services::user::User::Wikijump(user) => user.deleted_at.is_none(),
                crate::services::user::User::Wikidot(user) => !user.is_deleted,
            };
            if !target_is_active {
                return Err(ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!("ban record {index}: user '{slug}' is not an active user"),
                ));
            }

            let metadata = SiteBanData {
                banned_until: ban.banned_until,
                public_reason: ban.public_reason.clone(),
                private_reason: ban.private_reason.clone(),
                age_requirement_ban: false,
            };

            RelationService::create_site_ban(
                ctx,
                CreateSiteBan {
                    site_id,
                    user_id,
                    metadata,
                    created_by: actor_user_id,
                },
                ip_address,
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_BANS,
                    Some("user_slug"),
                    format!(
                        "ban record {index}: failed to apply ban for user '{slug}': {err}"
                    ),
                )
            })?;
        }

        Ok(())
    }

    async fn apply_membership(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        membership: &MembershipCategoryDocument,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        Self::apply_membership_records(
            ctx,
            site_id,
            &membership.members,
            actor_user_id,
            ip_address,
        )
        .await?;
        Self::apply_membership_invitations(ctx, site_id, &membership.invitations).await?;
        Ok(())
    }

    async fn apply_membership_records(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        members: &[MembershipRecordDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        let mut seen_slugs = BTreeSet::new();
        let mut resolved = Vec::with_capacity(members.len());
        for (index, member) in members.iter().enumerate() {
            let slug = member.user_slug.trim();
            if slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("user_slug"),
                    format!("membership record {index}: user_slug cannot be empty"),
                ));
            }
            if !seen_slugs.insert(slug.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("user_slug"),
                    format!("membership record {index}: duplicate user_slug '{slug}'"),
                ));
            }

            let user = Self::resolve_active_transfer_user(
                ctx,
                index,
                "user_slug",
                slug,
                "membership record",
            )
            .await?;
            let accepted_user_slug = member.accepted_user_slug.as_deref().map(str::trim);
            let accepted = match member.accepted_cause.as_str() {
                "created_site" | "self_joined" | "password" | "imported" => {
                    if accepted_user_slug.is_some() {
                        return Err(ImportFailure::new(
                            CATEGORY_MEMBERSHIP,
                            Some("accepted_user_slug"),
                            format!(
                                "membership record {index}: accepted_user_slug is only valid for accepted or invitation causes",
                            ),
                        ));
                    }
                    match member.accepted_cause.as_str() {
                        "created_site" => SiteMemberAccepted::CreatedSite,
                        "self_joined" => SiteMemberAccepted::SelfJoined,
                        "password" => SiteMemberAccepted::Password,
                        _ => SiteMemberAccepted::Imported,
                    }
                }
                "accepted" | "invitation" => {
                    let actor_slug = accepted_user_slug.ok_or_else(|| {
                        ImportFailure::new(
                            CATEGORY_MEMBERSHIP,
                            Some("accepted_user_slug"),
                            format!(
                                "membership record {index}: accepted_user_slug is required for {} causes",
                                member.accepted_cause,
                            ),
                        )
                    })?;
                    if actor_slug.is_empty() {
                        return Err(ImportFailure::new(
                            CATEGORY_MEMBERSHIP,
                            Some("accepted_user_slug"),
                            format!(
                                "membership record {index}: accepted_user_slug cannot be empty",
                            ),
                        ));
                    }
                    let actor = Self::resolve_active_transfer_user(
                        ctx,
                        index,
                        "accepted_user_slug",
                        actor_slug,
                        "membership record",
                    )
                    .await?;
                    if member.accepted_cause == "accepted" {
                        SiteMemberAccepted::Accepted(actor.user_id())
                    } else {
                        SiteMemberAccepted::Invitation(actor.user_id())
                    }
                }
                cause => {
                    return Err(ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("accepted_cause"),
                        format!(
                            "membership record {index}: unsupported accepted_cause '{cause}'",
                        ),
                    ));
                }
            };
            let joined_at = Self::parse_optional_timestamp(
                member.joined_at.as_ref(),
                index,
                "joined_at",
                "membership record",
            )?;
            resolved.push(ResolvedMembershipRecord {
                user_id: user.user_id(),
                metadata: SiteMemberData { accepted },
                joined_at,
            });
        }

        for record in resolved {
            RelationService::create_site_member(
                ctx,
                CreateSiteMember {
                    site_id,
                    user_id: record.user_id,
                    metadata: record.metadata,
                    created_by: actor_user_id,
                },
                ip_address,
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("user_slug"),
                    format!(
                        "failed to apply membership for user ID {}: {err}",
                        record.user_id,
                    ),
                )
            })?;

            if let Some(joined_at) = record.joined_at {
                let relation = RelationService::get(
                    ctx,
                    RelationReference::Relationship {
                        relation_type: RelationType::SiteMember,
                        dest: RelationObject::Site(site_id),
                        from: RelationObject::User(record.user_id),
                    },
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("joined_at"),
                        format!(
                            "failed to reload imported membership for user ID {}: {err}",
                            record.user_id,
                        ),
                    )
                })?;
                relation::ActiveModel {
                    relation_id: Set(relation.relation_id),
                    created_at: Set(joined_at),
                    ..Default::default()
                }
                .update(ctx.transaction())
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("joined_at"),
                        format!(
                            "failed to preserve joined_at for user ID {}: {err}",
                            record.user_id,
                        ),
                    )
                })?;
            }
        }

        Ok(())
    }

    async fn apply_membership_invitations(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        invitations: &[MembershipInvitationDocument],
    ) -> std::result::Result<(), ImportFailure> {
        let mut seen_emails = BTreeSet::new();
        let mut resolved = Vec::with_capacity(invitations.len());
        for (index, invitation) in invitations.iter().enumerate() {
            let email = invitation.email.trim();
            if email.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("email"),
                    format!("invitation record {index}: email cannot be empty"),
                ));
            }
            if !seen_emails.insert(email.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("email"),
                    format!("invitation record {index}: duplicate email '{email}'"),
                ));
            }
            if invitation.accepted {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("accepted"),
                    format!(
                        "invitation record {index}: only pending invitations can be transferred",
                    ),
                ));
            }
            let recipient_name = invitation.recipient_name.trim();
            if recipient_name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("recipient_name"),
                    format!("invitation record {index}: recipient_name cannot be empty",),
                ));
            }
            if invitation.attempts < 0 {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("attempts"),
                    format!("invitation record {index}: attempts cannot be negative"),
                ));
            }
            let sender_slug = invitation.sender_user_slug.trim();
            if sender_slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some("sender_user_slug"),
                    format!(
                        "invitation record {index}: sender_user_slug cannot be empty",
                    ),
                ));
            }
            let sender = Self::resolve_active_transfer_user(
                ctx,
                index,
                "sender_user_slug",
                sender_slug,
                "invitation record",
            )
            .await?;
            let created_at = Self::parse_optional_timestamp(
                invitation.created_at.as_ref(),
                index,
                "created_at",
                "invitation record",
            )?
            .unwrap_or_else(crate::utils::now);

            resolved.push(ResolvedMembershipInvitation {
                email: email.to_string(),
                sender_user_id: sender.user_id(),
                recipient_name: recipient_name.to_string(),
                message: invitation.message.clone(),
                to_contacts: invitation.to_contacts,
                delivered: invitation.delivered,
                attempts: invitation.attempts,
                created_at,
            });
        }

        for invitation in resolved {
            let token_secret = Uuid::new_v4().simple().to_string();
            let token_digest = hex::encode(Sha256::digest(token_secret.as_bytes()));
            ctx.transaction()
                .execute_raw(Statement::from_sql_and_values(
                    ctx.transaction().get_database_backend(),
                    r#"
INSERT INTO membership_email_invitation (
    site_id,
    sender_user_id,
    token_digest,
    email,
    recipient_name,
    message,
    to_contacts,
    delivered,
    attempts,
    created_at
)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
ON CONFLICT (site_id, email) DO UPDATE SET
    sender_user_id = EXCLUDED.sender_user_id,
    token_digest = EXCLUDED.token_digest,
    recipient_name = EXCLUDED.recipient_name,
    message = EXCLUDED.message,
    to_contacts = EXCLUDED.to_contacts,
    delivered = EXCLUDED.delivered,
    attempts = EXCLUDED.attempts,
    accepted = FALSE,
    accepted_at = NULL,
    created_at = EXCLUDED.created_at
                    "#,
                    [
                        Value::from(site_id),
                        Value::from(invitation.sender_user_id),
                        Value::from(token_digest),
                        Value::from(invitation.email.clone()),
                        Value::from(invitation.recipient_name.clone()),
                        Value::from(invitation.message.clone()),
                        Value::from(invitation.to_contacts),
                        Value::from(invitation.delivered),
                        Value::from(invitation.attempts),
                        Value::from(invitation.created_at),
                    ],
                ))
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_MEMBERSHIP,
                        Some("email"),
                        format!(
                            "failed to apply invitation for '{}': {err}",
                            invitation.email,
                        ),
                    )
                })?;
        }

        Ok(())
    }

    async fn resolve_active_transfer_user(
        ctx: &ServiceContext<'_>,
        index: usize,
        field: &'static str,
        slug: &str,
        record_kind: &str,
    ) -> std::result::Result<AccountUser, ImportFailure> {
        let user = UserService::get(
            ctx,
            Reference::Slug(std::borrow::Cow::Borrowed(slug)),
        )
        .await
        .map_err(|err| {
            ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!("{record_kind} {index}: failed to resolve user '{slug}': {err}",),
            )
        })?;

        if user.user_id() == 0 {
            return Err(ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!(
                    "{record_kind} {index}: user '{slug}' is not a valid membership user",
                ),
            ));
        }
        let is_active = match &user {
            AccountUser::Wikijump(user) => user.deleted_at.is_none(),
            AccountUser::Wikidot(user) => !user.is_deleted,
        };
        if !is_active {
            return Err(ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!("{record_kind} {index}: user '{slug}' is not an active user"),
            ));
        }
        Ok(user)
    }

    fn parse_optional_timestamp(
        value: Option<&String>,
        index: usize,
        field: &'static str,
        record_kind: &str,
    ) -> std::result::Result<Option<time::OffsetDateTime>, ImportFailure> {
        let Some(value) = value else {
            return Ok(None);
        };
        let value = value.trim();
        if value.is_empty() {
            return Err(ImportFailure::new(
                CATEGORY_MEMBERSHIP,
                Some(field),
                format!("{record_kind} {index}: {field} cannot be empty"),
            ));
        }
        time::OffsetDateTime::parse(value, &Rfc3339)
            .map(Some)
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_MEMBERSHIP,
                    Some(field),
                    format!(
                        "{record_kind} {index}: {field} is not a valid RFC3339 timestamp: {err}",
                    ),
                )
            })
    }

    async fn apply_roles(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        roles: &[RoleSettingsDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        const BASELINE_BUILTIN_ROLE_NAMES: &[&str] = &[
            "root",
            "admin",
            "moderator",
            "member",
            "staff",
            "guest",
            "registered",
            "anonymous",
            "everyone",
            "page-author",
        ];

        let mut seen_names = BTreeSet::new();
        let mut doc_by_name: BTreeMap<String, &RoleSettingsDocument> = BTreeMap::new();
        for (index, role) in roles.iter().enumerate() {
            let name = role.name.trim();
            if name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("name"),
                    format!("role record {index}: name cannot be empty"),
                ));
            }
            if !seen_names.insert(name.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("name"),
                    format!("role record {index}: duplicate role name '{name}'"),
                ));
            }
            doc_by_name.insert(name.to_string(), role);
        }

        let mut parsed_permissions: BTreeMap<String, Vec<Permission<'static>>> =
            BTreeMap::new();
        for (index, role) in roles.iter().enumerate() {
            let name = role.name.trim();
            let mut perms = Vec::with_capacity(role.permissions.len());
            for (perm_index, perm_str) in role.permissions.iter().enumerate() {
                let perm = perm_str.parse::<Permission<'static>>().map_err(|_| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("permissions"),
                        format!(
                            "role record {index} ('{name}'): permission {perm_index} '{perm_str}' is not defined in the current code",
                        ),
                    )
                })?;
                perms.push(perm);
            }
            if normalize_role_name_for_reservation(name) == "staff" && !perms.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("permissions"),
                    format!(
                        "role record {index} ('{name}'): staff marker role cannot carry permissions",
                    ),
                ));
            }
            parsed_permissions.insert(name.to_string(), perms);
        }

        let existing_roles = RoleService::get_all_roles_for_site(ctx, site_id)
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    None,
                    format!("failed to load existing roles: {err}"),
                )
            })?;
        let mut existing_by_name: BTreeMap<String, crate::models::role::Model> =
            BTreeMap::new();
        for role in existing_roles {
            existing_by_name.insert(role.name.clone(), role);
        }

        for role in roles {
            let name = role.name.trim();
            let is_builtin = BASELINE_BUILTIN_ROLE_NAMES.contains(&name);
            if let Some(existing) = existing_by_name.get(name) {
                if existing.is_virtual != role.is_virtual {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("is_virtual"),
                        format!(
                            "role '{name}': cannot change is_virtual (existing {}, import {})",
                            existing.is_virtual, role.is_virtual,
                        ),
                    ));
                }
                if is_builtin
                    && normalize_role_name_for_reservation(name) == "staff"
                    && !role.permissions.is_empty()
                {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("permissions"),
                        format!(
                            "role '{name}': staff marker role cannot carry permissions"
                        ),
                    ));
                }
            } else if is_builtin {
                // Built-in role missing on site: restore it. Keep is_virtual as declared.
            }

            if let Some(parent_name) = &role.parent_role {
                let parent_name = parent_name.trim();
                if parent_name.is_empty() {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!("role '{name}': parent_role cannot be empty"),
                    ));
                }
                if !doc_by_name.contains_key(parent_name)
                    && !existing_by_name.contains_key(parent_name)
                {
                    return Err(ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!(
                            "role '{name}': parent_role '{parent_name}' does not exist on site and is not in the import",
                        ),
                    ));
                }
            }
        }

        // Validate internal hierarchy consistency for roles in document.
        for role in roles {
            let name = role.name.trim();
            let Some(parent_name) = role.parent_role.as_deref().map(str::trim) else {
                continue;
            };
            if let Some(parent_perms) = parsed_permissions.get(parent_name) {
                let child_perms = parsed_permissions.get(name).expect("present");
                let parent_set: BTreeSet<String> = parent_perms
                    .iter()
                    .map(Self::permission_to_canonical_string)
                    .collect();
                for child_perm in child_perms {
                    let key = Self::permission_to_canonical_string(child_perm);
                    if !parent_set.contains(&key) {
                        return Err(ImportFailure::new(
                            CATEGORY_ROLES,
                            Some("permissions"),
                            format!(
                                "role '{name}': permission '{key}' is not present in parent role '{parent_name}'",
                            ),
                        ));
                    }
                }
            }
        }

        // Create missing roles (parents first by repeated passes).
        let mut resolved_ids: BTreeMap<String, i64> = BTreeMap::new();
        for (name, role) in &existing_by_name {
            resolved_ids.insert(name.clone(), role.role_id);
        }

        let mut pending: BTreeSet<String> =
            roles.iter().map(|r| r.name.trim().to_string()).collect();
        while !pending.is_empty() {
            let mut progress = false;
            let names: Vec<String> = pending.iter().cloned().collect();
            for name in names {
                let role_doc = *doc_by_name.get(&name).expect("present");
                let parent_name = role_doc.parent_role.as_deref().map(str::trim);
                let parent_id = match parent_name {
                    None => None,
                    Some(pn) => match resolved_ids.get(pn) {
                        Some(id) => Some(*id),
                        None => continue, // parent not created yet
                    },
                };

                if let Some(existing) = existing_by_name.get(&name) {
                    // Update metadata for existing role.
                    let mut body = UpdateRoleInput {
                        site_id,
                        role_id: existing.role_id,
                        expected_role_revision: existing.revision,
                        name: Maybe::Unset,
                        description: Maybe::Unset,
                        require_mfa: Maybe::Unset,
                        updating_user_id: actor_user_id,
                        ip_address,
                    };
                    if role_doc.description != existing.description {
                        body.description = Maybe::Set(role_doc.description.clone());
                    }
                    // Name cannot be renamed (and we match by name). Skip name changes.
                    let updated =
                        RoleService::update(ctx, body).await.map_err(|err| {
                            ImportFailure::new(
                                CATEGORY_ROLES,
                                Some("name"),
                                format!("role '{name}': failed to update role: {err}"),
                            )
                        })?;
                    existing_by_name.insert(name.clone(), updated);
                } else {
                    let is_builtin = BASELINE_BUILTIN_ROLE_NAMES.contains(&name.as_str());
                    let created = if is_builtin || is_reserved_role_name(&name) {
                        RoleService::create_platform_owned(
                            ctx,
                            InternalCreateRoleInput {
                                site_id,
                                name: name.clone(),
                                description: Some(role_doc.description.clone()),
                                is_virtual: role_doc.is_virtual,
                                parent_role_id: parent_id,
                                creating_user_id: actor_user_id,
                                ip_address,
                            },
                        )
                        .await
                    } else {
                        RoleService::create(
                            ctx,
                            InternalCreateRoleInput {
                                site_id,
                                name: name.clone(),
                                description: Some(role_doc.description.clone()),
                                is_virtual: role_doc.is_virtual,
                                parent_role_id: parent_id,
                                creating_user_id: actor_user_id,
                                ip_address,
                            },
                        )
                        .await
                    }
                    .map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_ROLES,
                            Some("name"),
                            format!("role '{name}': failed to create role: {err}"),
                        )
                    })?;
                    resolved_ids.insert(name.clone(), created.role_id);
                    existing_by_name.insert(name.clone(), created);
                }

                resolved_ids.insert(
                    name.clone(),
                    existing_by_name.get(&name).expect("present").role_id,
                );
                pending.remove(&name);
                progress = true;
            }
            if !progress {
                let remaining: Vec<String> = pending.iter().cloned().collect();
                return Err(ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("parent_role"),
                    format!(
                        "could not resolve role creation order; remaining roles: {}",
                        remaining.join(", ")
                    ),
                ));
            }
        }

        // Clear permissions bottom-up so reparent hierarchy checks pass and
        // non-imported child roles are never cascaded into.
        let ordered_names = Self::topological_role_order(roles)?;
        let mut bottom_up = ordered_names.clone();
        bottom_up.reverse();
        for name in &bottom_up {
            let existing = existing_by_name.get(name).expect("present");
            let current_perms = PermissionService::get_permissions_for_role(
                ctx,
                crate::services::role::GetRolePermissionsInput {
                    site_id,
                    role_reference: Reference::Id(existing.role_id),
                    human_readable_categories: false,
                },
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    None,
                    format!(
                        "role '{name}': failed to load permissions before reparent: {err}"
                    ),
                )
            })?;
            if !current_perms.is_empty() {
                PermissionService::update_permissions_for_role(
                    ctx,
                    UpdateRolePermissionsInput {
                        site_id,
                        role_reference: Reference::Id(existing.role_id),
                        expected_role_revision: existing.revision,
                        new_permissions: Vec::new(),
                        cascade_removals: false,
                        updating_user_id: actor_user_id,
                        ip_address,
                    },
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("permissions"),
                        format!(
                            "role '{name}': failed to clear permissions before applying import (a child role outside this import may block it): {err}"
                        ),
                    )
                })?;
                let refreshed = RoleService::get(ctx, site_id, Reference::Id(existing.role_id))
                    .await
                    .map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_ROLES,
                            None,
                            format!("role '{name}': failed to reload after clearing permissions: {err}"),
                        )
                    })?;
                existing_by_name.insert(name.clone(), refreshed);
            }
        }

        // Reparent roles to match document.
        for name in &ordered_names {
            let role_doc = *doc_by_name.get(name).expect("present");
            let existing = existing_by_name.get(name).expect("present");
            let desired_parent_id = match role_doc.parent_role.as_deref().map(str::trim) {
                None => None,
                Some(pn) => Some(*resolved_ids.get(pn).ok_or_else(|| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!("role '{name}': parent '{pn}' could not be resolved"),
                    )
                })?),
            };
            if existing.parent_role_id != desired_parent_id {
                RoleService::reparent_role(
                    ctx,
                    crate::services::role::InternalReparentRoleInput {
                        site_id,
                        role_id: existing.role_id,
                        new_parent_id: desired_parent_id,
                        reparenting_user_id: actor_user_id,
                        ip_address,
                    },
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        Some("parent_role"),
                        format!("role '{name}': failed to reparent role: {err}"),
                    )
                })?;
                let refreshed = RoleService::get(
                    ctx,
                    site_id,
                    Reference::Id(existing.role_id),
                )
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_ROLES,
                        None,
                        format!("role '{name}': failed to reload after reparent: {err}"),
                    )
                })?;
                existing_by_name.insert(name.clone(), refreshed);
            }
        }

        // Apply permissions in topological order (parents before children).
        for name in &ordered_names {
            let existing = existing_by_name.get(name).expect("present");
            let perms = parsed_permissions.get(name).expect("present").clone();
            PermissionService::update_permissions_for_role(
                ctx,
                UpdateRolePermissionsInput {
                    site_id,
                    role_reference: Reference::Id(existing.role_id),
                    expected_role_revision: existing.revision,
                    new_permissions: perms,
                    cascade_removals: false,
                    updating_user_id: actor_user_id,
                    ip_address,
                },
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    Some("permissions"),
                    format!("role '{name}': failed to apply permissions: {err}"),
                )
            })?;
            let refreshed = RoleService::get(
                ctx,
                site_id,
                Reference::Id(existing.role_id),
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_ROLES,
                    None,
                    format!(
                        "role '{name}': failed to reload after permission update: {err}"
                    ),
                )
            })?;
            existing_by_name.insert(name.clone(), refreshed);
        }

        Ok(())
    }

    fn permission_to_canonical_string(permission: &Permission<'static>) -> String {
        match &permission.resource_category {
            None => format!("{}:{}", permission.resource_type, permission.action),
            Some(Reference::Slug(slug)) => {
                format!(
                    "{}:{}:{}",
                    permission.resource_type, slug, permission.action
                )
            }
            Some(Reference::Id(id)) => {
                format!("{}:{}:{}", permission.resource_type, id, permission.action)
            }
        }
    }

    fn topological_role_order(
        roles: &[RoleSettingsDocument],
    ) -> std::result::Result<Vec<String>, ImportFailure> {
        let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut indegree: BTreeMap<String, usize> = BTreeMap::new();
        let mut names: Vec<String> =
            roles.iter().map(|r| r.name.trim().to_string()).collect();
        names.sort();
        for name in &names {
            indegree.entry(name.clone()).or_insert(0);
            children.entry(name.clone()).or_default();
        }
        for role in roles {
            let name = role.name.trim().to_string();
            if let Some(parent) = role.parent_role.as_deref().map(str::trim)
                && indegree.contains_key(parent)
            {
                *indegree.entry(name.clone()).or_insert(0) += 1;
                children
                    .entry(parent.to_string())
                    .or_default()
                    .push(name.clone());
            }
        }
        let mut queue: std::collections::VecDeque<String> = indegree
            .iter()
            .filter(|(_, d)| **d == 0)
            .map(|(n, _)| n.clone())
            .collect();
        let mut out = Vec::with_capacity(names.len());
        while let Some(n) = queue.pop_front() {
            out.push(n.clone());
            if let Some(kids) = children.get(&n) {
                let mut kids = kids.clone();
                kids.sort();
                for k in kids {
                    if let Some(d) = indegree.get_mut(&k) {
                        *d -= 1;
                        if *d == 0 {
                            queue.push_back(k);
                        }
                    }
                }
            }
        }
        // Include any roles not in doc graph (shouldn't happen) and detect cycles.
        if out.len() != names.len() {
            return Err(ImportFailure::new(
                CATEGORY_ROLES,
                Some("parent_role"),
                "cycle detected in role parent relationships",
            ));
        }
        Ok(out)
    }

    async fn apply_forum_structure(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        structure: &ForumStructureSettingsDocument,
        actor_user_id: i64,
        _ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        // Validate groups.
        let mut seen_group_names = BTreeSet::new();
        for (index, group) in structure.groups.iter().enumerate() {
            let name = group.name.trim();
            if name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.name"),
                    format!("group record {index}: name cannot be empty"),
                ));
            }
            if !seen_group_names.insert(name.to_string()) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.name"),
                    format!("group record {index}: duplicate group name '{name}'"),
                ));
            }
            if group.sort_index < 0 {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.sort_index"),
                    format!(
                        "group '{name}': sort_index cannot be negative, got {}",
                        group.sort_index,
                    ),
                ));
            }
        }

        let mut seen_group_sorts = BTreeSet::new();
        for group in &structure.groups {
            let name = group.name.trim();
            if !seen_group_sorts.insert(group.sort_index) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("groups.sort_index"),
                    format!(
                        "group '{name}': duplicate sort_index {} within document",
                        group.sort_index,
                    ),
                ));
            }
        }

        let txn = ctx.transaction();

        // Load existing active groups for site.
        let existing_groups = ForumGroup::find()
            .filter(
                Condition::all()
                    .add(forum_group::Column::SiteId.eq(site_id))
                    .add(forum_group::Column::DeletedAt.is_null()),
            )
            .order_by_asc(forum_group::Column::SortIndex)
            .all(txn)
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    None,
                    format!("failed to load existing forum groups: {err}"),
                )
            })?;

        let mut existing_groups_by_name: BTreeMap<String, ForumGroupModel> =
            BTreeMap::new();
        for group in existing_groups {
            existing_groups_by_name.insert(group.name.clone(), group);
        }

        // Validate categories: key uniqueness, parent resolution, structural checks.
        let mut seen_category_keys = BTreeSet::new();
        let mut seen_category_sorts_by_group: BTreeMap<String, BTreeSet<i32>> =
            BTreeMap::new();
        for (index, category) in structure.categories.iter().enumerate() {
            let cat_name = category.name.trim();
            let group_name = category.group.trim();
            if cat_name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.name"),
                    format!("category record {index}: name cannot be empty"),
                ));
            }
            if group_name.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.group"),
                    format!(
                        "category record {index} ('{cat_name}'): group cannot be empty"
                    ),
                ));
            }
            if !seen_group_names.contains(group_name)
                && !existing_groups_by_name.contains_key(group_name)
            {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.group"),
                    format!(
                        "category record {index} ('{cat_name}'): parent group '{group_name}' does not exist on site and is not in the import",
                    ),
                ));
            }
            let key = (group_name.to_string(), cat_name.to_string());
            if !seen_category_keys.insert(key) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.name"),
                    format!(
                        "category record {index}: duplicate category key ('{group_name}', '{cat_name}')",
                    ),
                ));
            }
            if category.sort_index < 0 {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.sort_index"),
                    format!(
                        "category '{cat_name}' in group '{group_name}': sort_index cannot be negative, got {}",
                        category.sort_index,
                    ),
                ));
            }
            let sorts = seen_category_sorts_by_group
                .entry(group_name.to_string())
                .or_default();
            if !sorts.insert(category.sort_index) {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.sort_index"),
                    format!(
                        "category '{cat_name}' in group '{group_name}': duplicate sort_index {} within group",
                        category.sort_index,
                    ),
                ));
            }
            if let Some(max_nest_level) = category.max_nest_level
                && !(0..=10).contains(&max_nest_level)
            {
                return Err(ImportFailure::new(
                    CATEGORY_FORUM_STRUCTURE,
                    Some("categories.max_nest_level"),
                    format!(
                        "category '{cat_name}' in group '{group_name}': max_nest_level must be between 0 and 10, got {max_nest_level}",
                    ),
                ));
            }
        }

        // Check for sort_index conflicts with non-imported active groups.
        for group in &structure.groups {
            let name = group.name.trim();
            for (existing_name, existing) in &existing_groups_by_name {
                if seen_group_names.contains(existing_name) {
                    continue;
                }
                if existing.sort_index == group.sort_index {
                    return Err(ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups.sort_index"),
                        format!(
                            "group '{name}': sort_index {} conflicts with existing non-imported group '{existing_name}'",
                            group.sort_index,
                        ),
                    ));
                }
            }
        }

        let group_temp_base = {
            let max_existing = existing_groups_by_name
                .values()
                .map(|g| g.sort_index)
                .max()
                .unwrap_or(0);
            let max_target = structure
                .groups
                .iter()
                .map(|g| g.sort_index)
                .max()
                .unwrap_or(0);
            max_existing
                .max(max_target)
                .saturating_add(1_000_000)
                .max(1_000_000_000)
        };

        // Phase A: assign temporary sort_indexes to imported groups that exist.
        for (i, group) in structure.groups.iter().enumerate() {
            let name = group.name.trim();
            if let Some(existing) = existing_groups_by_name.get(name) {
                let temp = group_temp_base.checked_add(i as i32).ok_or_else(|| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups.sort_index"),
                        format!("group '{name}': temporary sort_index overflow"),
                    )
                })?;
                let model = forum_group::ActiveModel {
                    forum_group_id: Set(existing.forum_group_id),
                    sort_index: Set(temp),
                    updated_by: Set(Some(actor_user_id)),
                    updated_at: Set(Some(crate::utils::now())),
                    ..Default::default()
                };
                let updated = model.update(txn).await.map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups.sort_index"),
                        format!(
                            "group '{name}': failed to assign temporary sort_index: {err}"
                        ),
                    )
                })?;
                existing_groups_by_name.insert(name.to_string(), updated);
            }
        }

        // Phase B: create or update groups with final values.
        for group in &structure.groups {
            let name = group.name.trim();
            if let Some(existing) = existing_groups_by_name.get(name) {
                let model = forum_group::ActiveModel {
                    forum_group_id: Set(existing.forum_group_id),
                    name: Set(name.to_string()),
                    description: Set(group.description.clone()),
                    visible: Set(group.visible),
                    sort_index: Set(group.sort_index),
                    updated_by: Set(Some(actor_user_id)),
                    updated_at: Set(Some(crate::utils::now())),
                    ..Default::default()
                };
                let updated = model.update(txn).await.map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups"),
                        format!("group '{name}': failed to update group: {err}"),
                    )
                })?;
                existing_groups_by_name.insert(name.to_string(), updated);
            } else {
                let model = forum_group::ActiveModel {
                    site_id: Set(site_id),
                    created_by: Set(actor_user_id),
                    name: Set(name.to_string()),
                    description: Set(group.description.clone()),
                    visible: Set(group.visible),
                    sort_index: Set(group.sort_index),
                    from_wikidot: Set(false),
                    ..Default::default()
                };
                let created = model.insert(txn).await.map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("groups"),
                        format!("group '{name}': failed to create group: {err}"),
                    )
                })?;
                existing_groups_by_name.insert(name.to_string(), created);
            }
        }

        // Group imported categories by parent group name.
        let mut categories_by_group: BTreeMap<
            String,
            Vec<&ForumCategorySettingsDocument>,
        > = BTreeMap::new();
        for category in &structure.categories {
            categories_by_group
                .entry(category.group.trim().to_string())
                .or_default()
                .push(category);
        }

        // Apply categories per group.
        for (group_name, group_categories) in &categories_by_group {
            let group_model =
                existing_groups_by_name.get(group_name).ok_or_else(|| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("categories.group"),
                        format!("category references unknown group '{group_name}'"),
                    )
                })?;
            let forum_group_id = group_model.forum_group_id;

            let existing_categories = ForumCategory::find()
                .filter(
                    Condition::all()
                        .add(forum_category::Column::ForumGroupId.eq(forum_group_id))
                        .add(forum_category::Column::DeletedAt.is_null()),
                )
                .order_by_asc(forum_category::Column::SortIndex)
                .all(txn)
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_FORUM_STRUCTURE,
                        Some("categories"),
                        format!(
                            "group '{group_name}': failed to load existing categories: {err}"
                        ),
                    )
                })?;

            let mut existing_cats_by_name: BTreeMap<String, ForumCategoryModel> =
                BTreeMap::new();
            for cat in existing_categories {
                existing_cats_by_name.insert(cat.name.clone(), cat);
            }

            let imported_cat_names: BTreeSet<String> = group_categories
                .iter()
                .map(|c| c.name.trim().to_string())
                .collect();

            // Check conflicts with non-imported categories in this group.
            for category in group_categories {
                let cat_name = category.name.trim();
                for (existing_name, existing) in &existing_cats_by_name {
                    if imported_cat_names.contains(existing_name) {
                        continue;
                    }
                    if existing.sort_index == category.sort_index {
                        return Err(ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories.sort_index"),
                            format!(
                                "group '{group_name}', category '{cat_name}': sort_index {} conflicts with existing non-imported category '{existing_name}'",
                                category.sort_index,
                            ),
                        ));
                    }
                }
            }

            let cat_temp_base = {
                let max_existing = existing_cats_by_name
                    .values()
                    .map(|c| c.sort_index)
                    .max()
                    .unwrap_or(0);
                let max_target = group_categories
                    .iter()
                    .map(|c| c.sort_index)
                    .max()
                    .unwrap_or(0);
                max_existing
                    .max(max_target)
                    .saturating_add(1_000_000)
                    .max(1_000_000_000)
            };

            // Phase A: temp sort_indexes for existing imported categories.
            for (i, category) in group_categories.iter().enumerate() {
                let cat_name = category.name.trim();
                if let Some(existing) = existing_cats_by_name.get(cat_name) {
                    let temp = cat_temp_base.checked_add(i as i32).ok_or_else(|| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories.sort_index"),
                            format!(
                                "group '{group_name}', category '{cat_name}': temporary sort_index overflow",
                            ),
                        )
                    })?;
                    let model = forum_category::ActiveModel {
                        forum_category_id: Set(existing.forum_category_id),
                        sort_index: Set(temp),
                        updated_by: Set(Some(actor_user_id)),
                        updated_at: Set(Some(crate::utils::now())),
                        ..Default::default()
                    };
                    let updated = model.update(txn).await.map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories.sort_index"),
                            format!(
                                "group '{group_name}', category '{cat_name}': failed to assign temporary sort_index: {err}",
                            ),
                        )
                    })?;
                    existing_cats_by_name.insert(cat_name.to_string(), updated);
                }
            }

            // Phase B: create or update categories with final values.
            for category in group_categories {
                let cat_name = category.name.trim();
                if let Some(existing) = existing_cats_by_name.get(cat_name) {
                    let model = forum_category::ActiveModel {
                        forum_category_id: Set(existing.forum_category_id),
                        name: Set(cat_name.to_string()),
                        description: Set(category.description.clone()),
                        sort_index: Set(category.sort_index),
                        max_nest_level: Set(category.max_nest_level),
                        per_page_discussion: Set(category.per_page_discussion),
                        layout: Set(category.layout.clone()),
                        updated_by: Set(Some(actor_user_id)),
                        updated_at: Set(Some(crate::utils::now())),
                        ..Default::default()
                    };
                    model.update(txn).await.map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories"),
                            format!(
                                "group '{group_name}', category '{cat_name}': failed to update category: {err}",
                            ),
                        )
                    })?;
                } else {
                    let model = forum_category::ActiveModel {
                        forum_group_id: Set(forum_group_id),
                        site_id: Set(site_id),
                        created_by: Set(actor_user_id),
                        name: Set(cat_name.to_string()),
                        description: Set(category.description.clone()),
                        sort_index: Set(category.sort_index),
                        from_wikidot: Set(false),
                        max_nest_level: Set(category.max_nest_level),
                        per_page_discussion: Set(category.per_page_discussion),
                        layout: Set(category.layout.clone()),
                        ..Default::default()
                    };
                    model.insert(txn).await.map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_FORUM_STRUCTURE,
                            Some("categories"),
                            format!(
                                "group '{group_name}', category '{cat_name}': failed to create category: {err}",
                            ),
                        )
                    })?;
                }
            }
        }

        Ok(())
    }

    async fn apply_document(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        document: &SiteSettingsDocument,
        categories: &[String],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        for category in categories {
            match category.as_str() {
                CATEGORY_GENERAL => {
                    if let Some(general) = &document.general {
                        Self::apply_general(
                            ctx,
                            site_id,
                            general,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                CATEGORY_PAGE_CATEGORIES => {
                    if let Some(page_categories) = &document.page_categories {
                        Self::apply_page_categories(
                            ctx,
                            site_id,
                            page_categories,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                CATEGORY_BANS => {
                    if let Some(bans) = &document.bans {
                        Self::apply_bans(ctx, site_id, bans, actor_user_id, ip_address)
                            .await?;
                    }
                }
                CATEGORY_ROLES => {
                    if let Some(roles) = &document.roles {
                        Self::apply_roles(ctx, site_id, roles, actor_user_id, ip_address)
                            .await?;
                    }
                }
                CATEGORY_FORUM_STRUCTURE => {
                    if let Some(forum_structure) = &document.forum_structure {
                        Self::apply_forum_structure(
                            ctx,
                            site_id,
                            forum_structure,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                CATEGORY_MEMBERSHIP => {
                    if let Some(membership) = &document.membership {
                        Self::apply_membership(
                            ctx,
                            site_id,
                            membership,
                            actor_user_id,
                            ip_address,
                        )
                        .await?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    async fn apply_general(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        general: &GeneralSettingsDocument,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        let site = SiteService::get(ctx, Reference::Id(site_id))
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_GENERAL,
                    None,
                    format!("failed to load site: {err}"),
                )
            })?;

        let body = UpdateSiteBody {
            name: Maybe::Set(general.name.clone()),
            tagline: Maybe::Set(general.tagline.clone()),
            description: Maybe::Set(general.description.clone()),
            locale: Maybe::Set(general.locale.clone()),
            access_policy: Maybe::Set(general.access_policy),
            default_page: Maybe::Set(general.default_page.clone()),
            welcome_page: Maybe::Set(general.welcome_page.clone()),
            top_bar_page: Maybe::Set(general.top_bar_page.clone()),
            side_bar_page: Maybe::Set(general.side_bar_page.clone()),
            preferred_domain: Maybe::Set(general.preferred_domain.clone()),
            layout: Maybe::Set(general.layout),
            license: Maybe::Set(general.license),
            forum_max_nest_level: Maybe::Set(general.forum_max_nest_level),
            favicon_source: Maybe::Set(general.favicon_source.clone()),
            ios_icon_source: Maybe::Set(general.ios_icon_source.clone()),
            windows_tile_source: Maybe::Set(general.windows_tile_source.clone()),
            google_analytics: Maybe::Set(
                crate::services::settings::UpdateGoogleAnalyticsSettings {
                    enabled: general.google_analytics.enabled,
                    profile: general.google_analytics.profile.clone().unwrap_or_default(),
                },
            ),
            toolbars: Maybe::Set(general.toolbars),
            membership: Maybe::Set(crate::services::settings::UpdateMembershipSettings {
                application_enabled: general.membership.application_enabled,
                password_enabled: general.membership.password_enabled,
                password: None,
                application_passcode: Maybe::Unset,
                application_decline_message: match &general
                    .membership
                    .application_decline_message
                {
                    Some(message) => Maybe::Set(Some(message.clone())),
                    None => Maybe::Unset,
                },
                minimum_age: Maybe::Set(general.membership.minimum_age),
                application_cooldown_days: Maybe::Set(
                    general.membership.application_cooldown_days,
                ),
                application_instructions: Maybe::Set(
                    general.membership.application_instructions.clone(),
                ),
                required_read_page: Maybe::Set(
                    general.membership.required_read_page.clone(),
                ),
            }),
            ban_search_enabled: Maybe::Set(general.ban_search_enabled),
            forum_enabled: Maybe::Set(general.forum_enabled),
            mailto_enabled: Maybe::Set(general.mailto_enabled),
            forum_signatures_enabled: Maybe::Set(general.forum_signatures_enabled),
            forum_allow_self_delete: Maybe::Set(general.forum_allow_self_delete),
            forum_necropost_threshold_days: Maybe::Set(
                general.forum_necropost_threshold_days,
            ),
            forum_necropost_block: Maybe::Set(general.forum_necropost_block),
            forum_collapsible_word_limit: Maybe::Set(
                general.forum_collapsible_word_limit,
            ),
            block_cross_site_includes: Maybe::Set(general.block_cross_site_includes),
            enable_legacy_includes: Maybe::Set(general.enable_legacy_includes),
            allow_ad_hoc_tags: Maybe::Set(general.allow_ad_hoc_tags),
            enable_section_editing: Maybe::Set(general.enable_section_editing),
            enable_append_editing: Maybe::Set(general.enable_append_editing),
            enable_data_forms: Maybe::Set(general.enable_data_forms),
            page_tags_help_copy: Maybe::Set(general.page_tags_help_copy.clone()),
            initial_score: Maybe::Set(general.initial_score),
            require_deletion_message: Maybe::Set(general.require_deletion_message),
            restrict_new_category_creation: Maybe::Set(
                general.restrict_new_category_creation,
            ),
            exclude_deleted_user_votes: Maybe::Set(general.exclude_deleted_user_votes),
            exclude_banned_user_votes: Maybe::Set(general.exclude_banned_user_votes),
            exclude_departed_user_votes: Maybe::Set(general.exclude_departed_user_votes),
            nice_score_easter_egg: Maybe::Set(general.nice_score_easter_egg),
            delete_fragments_with_parent: Maybe::Set(
                general.delete_fragments_with_parent,
            ),
            hide_individual_votes: Maybe::Set(general.hide_individual_votes),
            karma_enabled: Maybe::Set(general.karma_enabled),
            max_image_file_size_bytes: Maybe::Set(general.max_image_file_size_bytes),
            max_image_width: Maybe::Set(general.max_image_width),
            max_image_height: Maybe::Set(general.max_image_height),
            forum_summary_wrap_length: Maybe::Set(general.forum_summary_wrap_length),
            forum_post_wrap_length: Maybe::Set(general.forum_post_wrap_length),
            hide_score_before_vote: Maybe::Set(general.hide_score_before_vote),
            self_vote_blocked_values: Maybe::Set(
                general.self_vote_blocked_values.clone(),
            ),
            editor_layout: Maybe::Set(general.editor_layout.clone()),
            deny_empty_pages: Maybe::Set(general.deny_empty_pages),
            drafts_enabled: Maybe::Set(general.drafts_enabled),
            draft_expiry_days: Maybe::Set(general.draft_expiry_days),
            draft_require_discard_confirm: Maybe::Set(
                general.draft_require_discard_confirm,
            ),
            ..Default::default()
        };

        SiteService::update(
            ctx,
            Reference::Id(site_id),
            body,
            Some(site.settings_revision),
            actor_user_id,
            ip_address,
        )
        .await
        .map_err(|err| {
            ImportFailure::new(
                CATEGORY_GENERAL,
                Some("site_settings"),
                format!("failed to apply general settings: {err}"),
            )
        })?;

        Ok(())
    }

    async fn apply_page_categories(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        categories: &[PageCategorySettingsDocument],
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> std::result::Result<(), ImportFailure> {
        for category_doc in categories {
            let slug = category_doc.slug.trim();
            if slug.is_empty() {
                return Err(ImportFailure::new(
                    CATEGORY_PAGE_CATEGORIES,
                    Some("slug"),
                    "page category slug cannot be empty",
                ));
            }

            let category = CategoryService::get_or_create(ctx, site_id, slug)
                .await
                .map_err(|err| {
                    ImportFailure::new(
                        CATEGORY_PAGE_CATEGORIES,
                        Some("slug"),
                        format!("failed to resolve category '{slug}': {err}"),
                    )
                })?;

            let template_page_id = match &category_doc.template_page {
                Some(template_slug) if !template_slug.is_empty() => {
                    let page = Page::find()
                        .filter(
                            Condition::all()
                                .add(
                                    crate::models::page::Column::SiteId.eq(site_id),
                                )
                                .add(
                                    crate::models::page::Column::Slug.eq(template_slug.as_str()),
                                )
                                .add(crate::models::page::Column::DeletedAt.is_null()),
                        )
                        .one(ctx.transaction())
                        .await
                        .map_err(|err| {
                            ImportFailure::new(
                                CATEGORY_PAGE_CATEGORIES,
                                Some("template_page"),
                                format!(
                                    "failed to resolve template page '{template_slug}' for category '{slug}': {err}"
                                ),
                            )
                        })?;
                    let page = page.ok_or_else(|| {
                        ImportFailure::new(
                            CATEGORY_PAGE_CATEGORIES,
                            Some("template_page"),
                            format!(
                                "template page '{template_slug}' for category '{slug}' was not found"
                            ),
                        )
                    })?;
                    Some(page.page_id)
                }
                _ => None,
            };

            let theme = match &category_doc.theme {
                Some(theme) => {
                    theme.validate().map_err(|err| {
                        ImportFailure::new(
                            CATEGORY_PAGE_CATEGORIES,
                            Some("theme"),
                            format!("invalid theme for category '{slug}': {err}"),
                        )
                    })?;
                    Maybe::Set(theme.clone())
                }
                None => Maybe::Unset,
            };

            let body = UpdateCategoryBody {
                top_bar_page: Maybe::Set(category_doc.top_bar_page.clone()),
                side_bar_page: Maybe::Set(category_doc.side_bar_page.clone()),
                template_page_id: Maybe::Set(template_page_id),
                license: Maybe::Set(category_doc.license.clone()),
                license_other: Maybe::Set(category_doc.license_other.clone()),
                rating_enabled: Maybe::Set(category_doc.rating_enabled),
                rating_permission: Maybe::Set(category_doc.rating_permission),
                rating_visibility: Maybe::Set(category_doc.rating_visibility),
                rating_type: Maybe::Set(category_doc.rating_type),
                rating_hide_duration_seconds: Maybe::Set(
                    category_doc.rating_hide_duration_seconds,
                ),
                hide_score_before_vote: Maybe::Set(category_doc.hide_score_before_vote),
                self_vote_blocked_values: Maybe::Set(
                    category_doc.self_vote_blocked_values.clone(),
                ),
                per_page_discussion: Maybe::Set(category_doc.per_page_discussion),
                theme,
                autonumber_enabled: Maybe::Set(category_doc.autonumber_enabled),
                is_theme_category: Maybe::Unset,
                pull_requests_enabled: Maybe::Set(category_doc.pull_requests_enabled),
            };

            CategoryService::update(
                ctx,
                site_id,
                Reference::Id(category.category_id),
                body,
                Some(category.settings_revision),
                actor_user_id,
                ip_address,
            )
            .await
            .map_err(|err| {
                ImportFailure::new(
                    CATEGORY_PAGE_CATEGORIES,
                    Some("category"),
                    format!("failed to apply category '{slug}': {err}"),
                )
            })?;
        }

        Ok(())
    }

    fn theme_from_storage(
        kind: &str,
        builtin_id: Option<i64>,
        external_url: Option<&str>,
        custom_css: Option<&str>,
    ) -> Option<crate::services::settings::ThemeSetting> {
        let theme = match kind {
            "inherit" => crate::services::settings::ThemeSetting::Inherit,
            "built_in" => {
                crate::services::settings::ThemeSetting::BuiltIn { id: builtin_id? }
            }
            "external" => crate::services::settings::ThemeSetting::External {
                url: external_url?.to_owned(),
            },
            "custom" => crate::services::settings::ThemeSetting::Custom {
                css: custom_css?.to_owned(),
            },
            _ => return None,
        };
        if theme.validate().is_ok() {
            Some(theme)
        } else {
            None
        }
    }
}
