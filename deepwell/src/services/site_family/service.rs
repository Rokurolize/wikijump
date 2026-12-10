use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use wikidot_normalize::normalize;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site_family::{self, Entity as SiteFamily, Model as SiteFamilyModel};
use crate::models::site_family_member::{
    self, Entity as SiteFamilyMember, Model as SiteFamilyMemberModel,
};
use crate::services::ServiceContext;
use crate::types::SiteFamilyRole;
use crate::utils::now;

use super::structs::{
    AddSiteFamilyMemberInput, CreateSiteFamilyInput, SiteFamilyMirrorConfig,
    SiteFamilyMirrorScope, SiteFamilyView, UpdateSiteFamilyInput,
    UpdateSiteFamilyMemberRoleInput,
};

pub fn validate_site_family_slug(raw: &str) -> Result<String> {
    let mut slug = raw.trim().to_string();
    normalize(&mut slug);
    if slug.is_empty() {
        bail!(Error::new(
            "site family slug must not be empty",
            ErrorType::BadRequest,
        ));
    }
    Ok(slug)
}

pub fn compute_mirror_targets(
    config: SiteFamilyMirrorConfig,
    scope: SiteFamilyMirrorScope,
    source_site_id: i64,
    member_site_ids: &[i64],
) -> Vec<i64> {
    let enabled = match scope {
        SiteFamilyMirrorScope::StaffRoles => config.mirror_staff_roles,
        SiteFamilyMirrorScope::PagePermissions => config.mirror_page_permissions,
        SiteFamilyMirrorScope::Categories => config.mirror_categories,
    };
    if !enabled {
        return Vec::new();
    }
    let mut targets: Vec<i64> = member_site_ids
        .iter()
        .copied()
        .filter(|&id| id != source_site_id)
        .collect();
    targets.sort_unstable();
    targets.dedup();
    targets
}

pub fn find_member_for_role(
    members: &[SiteFamilyMemberModel],
    role: SiteFamilyRole,
) -> Option<&SiteFamilyMemberModel> {
    members.iter().find(|member| member.role == role)
}

#[derive(Debug, Clone)]
pub struct SiteFamilyService;

impl SiteFamilyService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateSiteFamilyInput,
    ) -> Result<SiteFamilyModel> {
        let txn = ctx.transaction();
        let slug = validate_site_family_slug(&input.slug)?;
        let name = input.name.trim().to_string();
        if name.is_empty() {
            bail!(Error::new(
                "site family name must not be empty",
                ErrorType::BadRequest,
            ));
        }

        let existing = SiteFamily::find()
            .filter(site_family::Column::Slug.eq(&slug))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to check existing site family '{slug}'"),
                    ErrorType::SiteFamily,
                )
            })?;
        if existing.is_some() {
            bail!(Error::new(
                format!("site family with slug '{slug}' already exists"),
                ErrorType::SiteFamilyExists,
            ));
        }

        let model = site_family::ActiveModel {
            slug: Set(slug),
            name: Set(name),
            description: Set(input.description.trim().to_string()),
            mirror_staff_roles: Set(input.mirror_staff_roles),
            mirror_page_permissions: Set(input.mirror_page_permissions),
            mirror_categories: Set(input.mirror_categories),
            created_at: Set(now()),
            ..Default::default()
        };

        model.insert(txn).await.or_raise(|| {
            Error::new("failed to create site family", ErrorType::SiteFamily)
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        site_family_id: i64,
    ) -> Result<SiteFamilyView> {
        let txn = ctx.transaction();
        let family = SiteFamily::find_by_id(site_family_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load site family ID {site_family_id}"),
                    ErrorType::SiteFamily,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("site family ID {site_family_id} does not exist"),
                    ErrorType::SiteFamilyNotFound,
                )
            })?;

        let members = Self::list_members(ctx, site_family_id).await?;
        Ok(SiteFamilyView { family, members })
    }

    pub async fn get_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Option<SiteFamilyView>> {
        let txn = ctx.transaction();
        let membership = SiteFamilyMember::find()
            .filter(site_family_member::Column::SiteId.eq(site_id))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to look up site family for site ID {site_id}"),
                    ErrorType::SiteFamily,
                )
            })?;

        match membership {
            Some(member) => Ok(Some(Self::get(ctx, member.site_family_id).await?)),
            None => Ok(None),
        }
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        input: UpdateSiteFamilyInput,
    ) -> Result<SiteFamilyModel> {
        let txn = ctx.transaction();
        let existing = SiteFamily::find_by_id(input.site_family_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load site family ID {}", input.site_family_id),
                    ErrorType::SiteFamily,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("site family ID {} does not exist", input.site_family_id),
                    ErrorType::SiteFamilyNotFound,
                )
            })?;

        let mut active: site_family::ActiveModel = existing.into();
        if let Some(name) = input.name {
            let trimmed = name.trim().to_string();
            if trimmed.is_empty() {
                bail!(Error::new(
                    "site family name must not be empty",
                    ErrorType::BadRequest,
                ));
            }
            active.name = Set(trimmed);
        }
        if let Some(description) = input.description {
            active.description = Set(description.trim().to_string());
        }
        if let Some(flag) = input.mirror_staff_roles {
            active.mirror_staff_roles = Set(flag);
        }
        if let Some(flag) = input.mirror_page_permissions {
            active.mirror_page_permissions = Set(flag);
        }
        if let Some(flag) = input.mirror_categories {
            active.mirror_categories = Set(flag);
        }
        active.updated_at = Set(Some(now()));

        active.update(txn).await.or_raise(|| {
            Error::new("failed to update site family", ErrorType::SiteFamily)
        })
    }

    pub async fn delete(ctx: &ServiceContext<'_>, site_family_id: i64) -> Result<()> {
        let txn = ctx.transaction();
        let existing = SiteFamily::find_by_id(site_family_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load site family ID {site_family_id}"),
                    ErrorType::SiteFamily,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!("site family ID {site_family_id} does not exist"),
                    ErrorType::SiteFamilyNotFound,
                )
            })?;

        let active: site_family::ActiveModel = existing.into();
        active.delete(txn).await.or_raise(|| {
            Error::new("failed to delete site family", ErrorType::SiteFamily)
        })?;
        Ok(())
    }

    pub async fn list_members(
        ctx: &ServiceContext<'_>,
        site_family_id: i64,
    ) -> Result<Vec<SiteFamilyMemberModel>> {
        let txn = ctx.transaction();
        SiteFamilyMember::find()
            .filter(site_family_member::Column::SiteFamilyId.eq(site_family_id))
            .order_by_asc(site_family_member::Column::SiteFamilyMemberId)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list members of site family ID {site_family_id}"),
                    ErrorType::SiteFamily,
                )
            })
    }

    pub async fn add_member(
        ctx: &ServiceContext<'_>,
        input: AddSiteFamilyMemberInput,
    ) -> Result<SiteFamilyMemberModel> {
        let txn = ctx.transaction();
        let _ = Self::get(ctx, input.site_family_id).await?;

        let existing = SiteFamilyMember::find()
            .filter(site_family_member::Column::SiteId.eq(input.site_id))
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to check existing family membership for site ID {}",
                        input.site_id
                    ),
                    ErrorType::SiteFamily,
                )
            })?;
        if existing.is_some() {
            bail!(Error::new(
                format!("site ID {} already belongs to a site family", input.site_id),
                ErrorType::SiteFamilyMemberExists,
            ));
        }

        let role_label = input
            .role_label
            .map(|label| label.trim().to_string())
            .filter(|label| !label.is_empty());

        let model = site_family_member::ActiveModel {
            site_family_id: Set(input.site_family_id),
            site_id: Set(input.site_id),
            role: Set(input.role),
            role_label: Set(role_label),
            created_at: Set(now()),
            ..Default::default()
        };

        model.insert(txn).await.or_raise(|| {
            Error::new("failed to add member to site family", ErrorType::SiteFamily)
        })
    }

    pub async fn update_member_role(
        ctx: &ServiceContext<'_>,
        input: UpdateSiteFamilyMemberRoleInput,
    ) -> Result<SiteFamilyMemberModel> {
        let txn = ctx.transaction();
        let member = SiteFamilyMember::find()
            .filter(
                Condition::all()
                    .add(
                        site_family_member::Column::SiteFamilyId.eq(input.site_family_id),
                    )
                    .add(site_family_member::Column::SiteId.eq(input.site_id)),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load site family member", ErrorType::SiteFamily)
            })?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "site ID {} is not a member of site family ID {}",
                        input.site_id, input.site_family_id
                    ),
                    ErrorType::SiteFamilyMemberNotFound,
                )
            })?;

        let role_label = input
            .role_label
            .map(|label| label.trim().to_string())
            .filter(|label| !label.is_empty());

        let mut active: site_family_member::ActiveModel = member.into();
        active.role = Set(input.role);
        active.role_label = Set(role_label);
        active.updated_at = Set(Some(now()));

        active.update(txn).await.or_raise(|| {
            Error::new(
                "failed to update site family member role",
                ErrorType::SiteFamily,
            )
        })
    }

    pub async fn remove_member(
        ctx: &ServiceContext<'_>,
        site_family_id: i64,
        site_id: i64,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let member = SiteFamilyMember::find()
            .filter(
                Condition::all()
                    .add(site_family_member::Column::SiteFamilyId.eq(site_family_id))
                    .add(site_family_member::Column::SiteId.eq(site_id)),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site family member for removal",
                    ErrorType::SiteFamily,
                )
            })?
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "site ID {site_id} is not a member of site family ID {site_family_id}"
                    ),
                    ErrorType::SiteFamilyMemberNotFound,
                )
            })?;

        let active: site_family_member::ActiveModel = member.into();
        active.delete(txn).await.or_raise(|| {
            Error::new("failed to remove site family member", ErrorType::SiteFamily)
        })?;
        Ok(())
    }

    pub async fn find_site_by_role(
        ctx: &ServiceContext<'_>,
        site_family_id: i64,
        role: SiteFamilyRole,
    ) -> Result<Option<SiteFamilyMemberModel>> {
        let members = Self::list_members(ctx, site_family_id).await?;
        Ok(find_member_for_role(&members, role).cloned())
    }

    pub async fn list_mirror_targets_for_site(
        ctx: &ServiceContext<'_>,
        source_site_id: i64,
        scope: SiteFamilyMirrorScope,
    ) -> Result<Vec<i64>> {
        let Some(view) = Self::get_for_site(ctx, source_site_id).await? else {
            return Ok(Vec::new());
        };
        let config = SiteFamilyMirrorConfig {
            mirror_staff_roles: view.family.mirror_staff_roles,
            mirror_page_permissions: view.family.mirror_page_permissions,
            mirror_categories: view.family.mirror_categories,
        };
        let member_ids: Vec<i64> = view.members.iter().map(|m| m.site_id).collect();
        Ok(compute_mirror_targets(
            config,
            scope,
            source_site_id,
            &member_ids,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    #[test]
    fn validate_site_family_slug_normalizes_and_rejects_empty() {
        assert_eq!(
            validate_site_family_slug("  SCP EN Branch ").unwrap(),
            "scp-en-branch"
        );
        assert!(validate_site_family_slug("   ").is_err());
    }

    #[test]
    fn compute_mirror_targets_respects_flags_and_excludes_source() {
        let config = SiteFamilyMirrorConfig {
            mirror_staff_roles: true,
            mirror_page_permissions: false,
            mirror_categories: true,
        };
        let members = [10, 20, 30, 20];

        assert_eq!(
            compute_mirror_targets(
                config,
                SiteFamilyMirrorScope::StaffRoles,
                10,
                &members
            ),
            vec![20, 30]
        );
        assert!(
            compute_mirror_targets(
                config,
                SiteFamilyMirrorScope::PagePermissions,
                10,
                &members,
            )
            .is_empty()
        );
        assert_eq!(
            compute_mirror_targets(
                config,
                SiteFamilyMirrorScope::Categories,
                20,
                &members
            ),
            vec![10, 30]
        );
    }

    #[test]
    fn find_member_for_role_returns_matching_member() {
        let now = OffsetDateTime::UNIX_EPOCH;
        let members = vec![
            SiteFamilyMemberModel {
                site_family_member_id: 1,
                site_family_id: 7,
                site_id: 100,
                role: SiteFamilyRole::Main,
                role_label: None,
                created_at: now,
                updated_at: None,
            },
            SiteFamilyMemberModel {
                site_family_member_id: 2,
                site_family_id: 7,
                site_id: 101,
                role: SiteFamilyRole::Sandbox,
                role_label: None,
                created_at: now,
                updated_at: None,
            },
            SiteFamilyMemberModel {
                site_family_member_id: 3,
                site_family_id: 7,
                site_id: 102,
                role: SiteFamilyRole::Administration,
                role_label: Some("O5 Command".to_string()),
                created_at: now,
                updated_at: None,
            },
        ];

        assert_eq!(
            find_member_for_role(&members, SiteFamilyRole::Sandbox).map(|m| m.site_id),
            Some(101)
        );
        assert_eq!(
            find_member_for_role(&members, SiteFamilyRole::Administration)
                .map(|m| m.site_id),
            Some(102)
        );
        assert!(find_member_for_role(&members, SiteFamilyRole::Translation).is_none());
    }
}
