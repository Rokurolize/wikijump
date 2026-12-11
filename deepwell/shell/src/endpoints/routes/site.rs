/*
 * endpoints/routes/site.rs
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

use crate::endpoints::all::*;
use crate::error::prelude::*;
use crate::runtime::ServerState;
use jsonrpsee::server::RpcModule;

pub(crate) fn register(module: &mut RpcModule<ServerState>) -> Result<()> {
    // Site
    register_rpc!(module, "site_clone", site_clone);
    register_rpc!(module, "site_cost_estimate", site_cost_estimate);
    register_rpc!(module, "site_create", site_create);
    register_rpc!(module, "site_get", site_get);
    register_rpc!(module, "site_update", site_update);
    register_rpc!(module, "site_delete", site_delete);
    register_rpc!(module, "site_backup_export", site_backup_export);
    register_rpc!(module, "site_backup_import", site_backup_import);
    register_rpc!(module, "site_settings_export", site_settings_export);
    register_rpc!(module, "site_settings_import", site_settings_import);
    register_rpc!(module, "site_icon_set", site_icon_set);
    register_rpc!(module, "site_icon_get", site_icon_get);
    register_rpc!(module, "site_domain", site_get_domain);

    // Roles and permissions
    register_rpc!(module, "list_site_roles", list_site_roles);
    register_rpc!(module, "role_create", role_create);
    register_rpc!(module, "role_delete", role_delete);
    register_rpc!(module, "role_update_info", role_update_info);
    register_rpc!(module, "role_update_permissions", role_update_permissions);
    register_rpc!(module, "user_role_grant", grant_role_to_user);
    register_rpc!(module, "user_role_revoke", revoke_role_from_user);
    register_rpc!(module, "site_staff_sync_get", site_staff_sync_get);
    register_rpc!(module, "site_staff_sync_set", site_staff_sync_set);
    register_rpc!(module, "site_staff_sync_remove", site_staff_sync_remove);
    register_rpc!(module, "site_staff_sync_run", site_staff_sync_run);
    register_rpc!(
        module,
        "get_decorated_role_permissions",
        get_decorated_role_permissions
    );

    // Site bans
    register_rpc!(module, "site_ban_set", site_ban_set);
    register_rpc!(module, "site_ban_set_batch", site_ban_set_batch);
    register_rpc!(module, "site_ban_get", site_ban_get);
    register_rpc!(
        module,
        "wikidot_ban_search_module",
        wikidot_ban_search_module
    );
    register_rpc!(module, "site_ban_remove", site_ban_remove);
    register_rpc!(module, "site_ban_remove_batch", site_ban_remove_batch);
    register_rpc!(module, "site_ban_sync_get", site_ban_sync_get);
    register_rpc!(module, "site_ban_sync_set", site_ban_sync_set);
    register_rpc!(module, "site_ban_sync_remove", site_ban_sync_remove);
    register_rpc!(module, "site_ban_sync_run", site_ban_sync_run);

    // Site messaging blocks
    register_rpc!(module, "site_block_create", site_block_create);
    register_rpc!(module, "site_block_remove", site_block_remove);
    register_rpc!(module, "site_block_list", site_block_list);

    // Site custom domain
    register_rpc!(module, "custom_domain_create", site_custom_domain_create);
    register_rpc!(module, "custom_domain_remove", site_custom_domain_remove);
    register_rpc!(module, "custom_domain_list", site_custom_domain_list);

    // Site membership
    register_rpc!(module, "member_list", membership_list);
    register_rpc!(module, "member_history", membership_history);
    register_rpc!(module, "member_set_staff", membership_set_staff);
    register_rpc!(module, "member_promote", membership_promote);
    register_rpc!(module, "member_set", membership_set);
    register_rpc!(module, "member_get", membership_get);
    register_rpc!(module, "member_remove", membership_remove);
    register_rpc!(module, "membership_join", membership_join);
    register_rpc!(
        module,
        "membership_password_submit",
        membership_password_submit
    );
    register_rpc!(
        module,
        "membership_application_submit",
        membership_application_submit
    );
    register_rpc!(
        module,
        "membership_application_review",
        membership_application_review
    );
    register_rpc!(
        module,
        "membership_application_list",
        membership_application_list
    );
    register_rpc!(
        module,
        "membership_application_withdraw",
        membership_application_withdraw
    );
    register_rpc!(
        module,
        "membership_application_get_mine",
        membership_application_get_mine
    );
    register_rpc!(module, "membership_age_bans_list", membership_age_bans_list);
    register_rpc!(
        module,
        "membership_age_bans_reevaluate",
        membership_age_bans_reevaluate
    );
    register_rpc!(
        module,
        "membership_email_invitation_accept",
        membership_email_invitation_accept
    );
    register_rpc!(
        module,
        "membership_email_invitation_create",
        membership_email_invitation_create
    );
    register_rpc!(
        module,
        "membership_email_invitation_cancel",
        membership_email_invitation_cancel
    );
    register_rpc!(
        module,
        "membership_email_invitation_list",
        membership_email_invitation_list
    );

    // Category
    register_rpc!(module, "category_get", category_get);
    register_rpc!(module, "category_get_all", category_get_all);
    register_rpc!(module, "category_get_all_active", category_get_all_active);
    register_rpc!(module, "category_update", category_update);

    // Site families
    register_rpc!(module, "site_family_create", site_family_create);
    register_rpc!(module, "site_family_get", site_family_get);
    register_rpc!(module, "site_family_get_for_site", site_family_get_for_site);
    register_rpc!(module, "site_family_update", site_family_update);
    register_rpc!(module, "site_family_delete", site_family_delete);
    register_rpc!(module, "site_family_add_member", site_family_add_member);
    register_rpc!(
        module,
        "site_family_update_member_role",
        site_family_update_member_role
    );
    register_rpc!(
        module,
        "site_family_remove_member",
        site_family_remove_member
    );
    register_rpc!(
        module,
        "site_family_find_site_by_role",
        site_family_find_site_by_role
    );

    // Site username rules
    register_rpc!(module, "site_username_rule_list", site_username_rule_list);
    register_rpc!(
        module,
        "site_username_rule_create",
        site_username_rule_create
    );
    register_rpc!(
        module,
        "site_username_rule_delete",
        site_username_rule_delete
    );

    // Slot ranges (#2942)
    register_rpc!(module, "slot_range_list", slot_range_list);
    register_rpc!(module, "slot_range_create", slot_range_create);
    register_rpc!(module, "slot_range_update", slot_range_update);
    register_rpc!(module, "slot_range_delete", slot_range_delete);
    register_rpc!(module, "slot_range_pick_random", slot_range_pick_random);
    register_rpc!(module, "slot_range_create_page", slot_range_create_page);

    // Role preview (#2948)
    register_rpc!(
        module,
        "role_preview_list_targets",
        role_preview_list_targets
    );

    // Site aliases
    register_rpc!(module, "site_alias_create", site_alias_create);
    register_rpc!(module, "site_alias_delete", site_alias_delete);
    register_rpc!(module, "site_alias_list", site_alias_list);
    register_rpc!(module, "site_alias_resolve", site_alias_resolve);

    // Category policies and metadata-only templates
    register_rpc!(module, "category_policy_get", category_policy_get);
    register_rpc!(module, "category_policy_list", category_policy_list);
    register_rpc!(module, "category_policy_upsert", category_policy_upsert);
    register_rpc!(
        module,
        "category_policy_check_creation",
        category_policy_check_creation
    );

    // Invite-only site creation policy & tokens
    register_rpc!(module, "site_creation_policy_get", site_creation_policy_get);
    register_rpc!(module, "site_creation_policy_set", site_creation_policy_set);
    register_rpc!(
        module,
        "site_creation_invite_issue",
        site_creation_invite_issue
    );
    register_rpc!(
        module,
        "site_creation_invite_list",
        site_creation_invite_list
    );
    register_rpc!(
        module,
        "site_creation_invite_revoke",
        site_creation_invite_revoke
    );

    Ok(())
}
