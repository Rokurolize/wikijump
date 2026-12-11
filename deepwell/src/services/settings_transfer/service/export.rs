/*
 * services/settings_transfer/service/export.rs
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

use super::SettingsTransferService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_category::Model as PageCategoryModel;
use crate::models::site::Model as SiteModel;
use crate::services::permission::{PermissionService, resolve_category_slug};
use crate::services::relation::{
    RelationDirection, RelationObject, SiteBanData, SiteMemberAccepted, SiteMemberData,
};
use crate::services::role::RoleService;
use crate::services::settings_transfer::structs::{
    BanSettingsDocument, CATEGORY_BANS, CATEGORY_FORUM_STRUCTURE, CATEGORY_GENERAL,
    CATEGORY_MEMBERSHIP, CATEGORY_PAGE_CATEGORIES, CATEGORY_ROLES,
    ForumCategorySettingsDocument, ForumGroupSettingsDocument,
    ForumStructureSettingsDocument, GeneralSettingsDocument, MembershipCategoryDocument,
    MembershipInvitationDocument, MembershipRecordDocument, MembershipSettingsDocument,
    PageCategorySettingsDocument, RoleSettingsDocument, SITE_SETTINGS_TRANSFER_FORMAT,
    SITE_SETTINGS_TRANSFER_VERSION, SiteSettingsDocument,
};
use crate::services::user::User as AccountUser;
use crate::services::{
    CategoryService, ForumService, PageService, RelationService, ServiceContext,
    UserService,
};
use crate::types::{Permission, Reference, RelationType};
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use std::collections::BTreeMap;
use time::format_description::well_known::Rfc3339;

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

impl SettingsTransferService {
    pub(super) async fn build_document(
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

    pub(super) fn export_general(site: &SiteModel) -> GeneralSettingsDocument {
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

    pub(super) async fn export_page_categories(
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

    pub(super) async fn export_bans(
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

    pub(super) async fn export_roles(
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

    pub(super) async fn export_forum_structure(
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

    pub(super) async fn export_membership(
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

    pub(super) fn export_user_slug(user: &AccountUser, user_id: i64) -> Result<String> {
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

    pub(super) async fn permission_to_portable_string(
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
}
