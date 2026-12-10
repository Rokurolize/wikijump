use crate::types::Permission;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum RolePreviewTier {
    Guest = 0,
    Member = 1,
    OperationalStaff = 2,
    Moderator = 3,
    Admin = 4,
    Root = 5,
}

impl RolePreviewTier {
    pub const ALL_LOW_TO_HIGH: [Self; 6] = [
        Self::Guest,
        Self::Member,
        Self::OperationalStaff,
        Self::Moderator,
        Self::Admin,
        Self::Root,
    ];

    pub fn is_staff(self) -> bool {
        matches!(
            self,
            Self::OperationalStaff | Self::Moderator | Self::Admin | Self::Root
        )
    }

    pub fn can_preview_as(self, target: Self) -> bool {
        self.is_staff() && target < self
    }

    pub fn previewable_tiers(self) -> Vec<Self> {
        if !self.is_staff() {
            return Vec::new();
        }
        Self::ALL_LOW_TO_HIGH
            .into_iter()
            .filter(|&candidate| candidate < self)
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolePreviewTarget {
    pub tier: Option<RolePreviewTier>,
    pub role_id: Option<i64>,
    pub label: String,
}

pub fn can_preview_permission_set(
    viewer_tier: RolePreviewTier,
    viewer_permissions: &HashSet<Permission<'static>>,
    target_permissions: &HashSet<Permission<'static>>,
) -> bool {
    if !viewer_tier.is_staff() {
        return false;
    }
    if viewer_tier == RolePreviewTier::Root {
        return true;
    }
    target_permissions.is_subset(viewer_permissions)
        && target_permissions.len() < viewer_permissions.len()
}

pub fn resolve_preview_permissions(
    viewer_tier: RolePreviewTier,
    viewer_permissions: &HashSet<Permission<'static>>,
    target_permissions: &HashSet<Permission<'static>>,
) -> Option<HashSet<Permission<'static>>> {
    if !can_preview_permission_set(viewer_tier, viewer_permissions, target_permissions) {
        return None;
    }
    if viewer_tier == RolePreviewTier::Root {
        return Some(target_permissions.clone());
    }
    Some(
        target_permissions
            .intersection(viewer_permissions)
            .cloned()
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Action, Resource};

    fn perm(resource: Resource, action: Action) -> Permission<'static> {
        Permission::new(resource, action).expect("valid test permission")
    }

    #[test]
    fn tier_hierarchy_allows_only_strictly_lower_tiers_for_staff() {
        assert_eq!(
            RolePreviewTier::Moderator.previewable_tiers(),
            vec![
                RolePreviewTier::Guest,
                RolePreviewTier::Member,
                RolePreviewTier::OperationalStaff,
            ]
        );
        assert_eq!(
            RolePreviewTier::Admin.previewable_tiers(),
            vec![
                RolePreviewTier::Guest,
                RolePreviewTier::Member,
                RolePreviewTier::OperationalStaff,
                RolePreviewTier::Moderator,
            ]
        );
        assert!(RolePreviewTier::Member.previewable_tiers().is_empty());
        assert!(RolePreviewTier::Guest.previewable_tiers().is_empty());
        assert!(!RolePreviewTier::Moderator.can_preview_as(RolePreviewTier::Moderator));
        assert!(!RolePreviewTier::Moderator.can_preview_as(RolePreviewTier::Admin));
    }

    #[test]
    fn permission_preview_blocks_privilege_escalation() {
        let view = perm(Resource::Page, Action::View);
        let edit = perm(Resource::Page, Action::Edit);
        let delete = perm(Resource::Page, Action::Delete);

        let mod_perms: HashSet<_> = [view.clone(), edit.clone()].into_iter().collect();
        let member_perms: HashSet<_> = [view.clone()].into_iter().collect();
        let admin_perms: HashSet<_> = [view, edit, delete].into_iter().collect();

        assert_eq!(
            resolve_preview_permissions(
                RolePreviewTier::Moderator,
                &mod_perms,
                &member_perms
            ),
            Some(member_perms.clone())
        );
        assert_eq!(
            resolve_preview_permissions(
                RolePreviewTier::Moderator,
                &mod_perms,
                &admin_perms
            ),
            None
        );
        assert_eq!(
            resolve_preview_permissions(
                RolePreviewTier::Moderator,
                &mod_perms,
                &mod_perms
            ),
            None
        );
        assert_eq!(
            resolve_preview_permissions(
                RolePreviewTier::Member,
                &mod_perms,
                &member_perms
            ),
            None
        );
    }
}
