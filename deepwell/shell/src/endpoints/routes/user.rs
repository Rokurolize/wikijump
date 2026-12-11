/*
 * endpoints/routes/user.rs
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
    // Lifetime statistics (#2928)
    register_rpc!(module, "user_lifetime_stats_get", user_lifetime_stats_get);

    // User
    register_rpc!(module, "user_create", user_create);
    register_rpc!(
        module,
        "user_activate_from_wikidot",
        user_activate_from_wikidot
    );
    register_rpc!(module, "wikidot_claim_issue", wikidot_claim_issue);
    register_rpc!(
        module,
        "wikidot_claim_challenge_start",
        wikidot_claim_challenge_start
    );
    register_rpc!(
        module,
        "wikidot_claim_challenge_verify",
        wikidot_claim_challenge_verify
    );
    register_rpc!(
        module,
        "user_self_activate_from_wikidot",
        user_self_activate_from_wikidot
    );
    register_rpc!(module, "user_get", user_get);
    register_rpc!(module, "user_edit", user_edit);
    register_rpc!(module, "user_password_change", user_password_change);
    register_rpc!(
        module,
        "user_admin_reset_password",
        user_admin_reset_password
    );
    register_rpc!(module, "user_delete", user_delete);
    register_rpc!(module, "user_anonymize_pages", user_anonymize_pages);
    register_rpc!(module, "user_anonymize_account", user_anonymize_account);
    register_rpc!(module, "user_convert_memorial", user_convert_memorial);
    register_rpc!(module, "user_custodian_add", user_custodian_add);
    register_rpc!(module, "user_custodian_remove", user_custodian_remove);
    register_rpc!(module, "user_custodian_list", user_custodian_list);
    register_rpc!(module, "user_platform_ban_set", user_platform_ban_set);
    register_rpc!(
        module,
        "user_content_warning_tags_get",
        user_content_warning_tags_get
    );
    register_rpc!(
        module,
        "user_content_warning_tag_set",
        user_content_warning_tag_set
    );
    register_rpc!(
        module,
        "user_content_warning_tag_delete",
        user_content_warning_tag_delete
    );
    register_rpc!(module, "user_add_name_change", user_add_name_change);
    register_rpc!(module, "user_merge_accounts", user_merge_accounts);
    register_rpc!(module, "user_merge_history", user_merge_history);
    register_rpc!(module, "user_resolve_canonical", user_resolve_canonical);
    register_rpc!(module, "user_contributions_list", user_contributions_list);

    // Read-later list
    register_rpc!(module, "read_later_list", read_later_list);
    register_rpc!(module, "read_later_add", read_later_add);
    register_rpc!(module, "read_later_remove", read_later_remove);
    register_rpc!(module, "read_later_reorder", read_later_reorder);
    register_rpc!(module, "read_later_move", read_later_move);

    // Read history
    register_rpc!(module, "read_history_mark", read_history_mark);
    register_rpc!(module, "read_history_unmark", read_history_unmark);
    register_rpc!(module, "read_history_list", read_history_list);
    register_rpc!(module, "read_history_check", read_history_check);
    register_rpc!(module, "read_history_clear", read_history_clear);

    // GDPR / CCPA compliance
    register_rpc!(module, "gdpr_export_user_data", gdpr_export_user_data);
    register_rpc!(module, "gdpr_erase_user_data", gdpr_erase_user_data);
    register_rpc!(
        module,
        "gdpr_privacy_preferences_update",
        gdpr_privacy_preferences_update
    );
    register_rpc!(module, "gdpr_requests_list", gdpr_requests_list);
    register_rpc!(module, "gdpr_retention_purge", gdpr_retention_purge);
    register_rpc!(module, "user_username_history", user_username_history);
    register_rpc!(module, "user_resolve_username", user_resolve_username);

    // Active Wikidot/Wikijump user bridge
    register_rpc!(module, "wikidot_bridge_link", wikidot_bridge_link);
    register_rpc!(module, "wikidot_bridge_sync", wikidot_bridge_sync);
    register_rpc!(module, "wikidot_bridge_status", wikidot_bridge_status);
    register_rpc!(module, "wikidot_bridge_unlink", wikidot_bridge_unlink);
    register_rpc!(module, "wikidot_bridge_list", wikidot_bridge_list);

    // User activity timeline & direct user blocking
    register_rpc!(module, "user_activity_timeline", user_activity_timeline);
    register_rpc!(module, "user_page_history", user_page_history);
    register_rpc!(module, "user_block_set", user_block_set);
    register_rpc!(module, "user_block_remove", user_block_remove);
    register_rpc!(module, "user_block_status", user_block_status);
    register_rpc!(module, "user_block_list", user_block_list);

    // Anonymous / pseudonymous posting with staff reveal audit
    register_rpc!(module, "pseudonym_register", pseudonym_register);
    register_rpc!(module, "pseudonym_public_get", pseudonym_public_get);
    register_rpc!(module, "pseudonym_resolve", pseudonym_resolve);
    register_rpc!(
        module,
        "pseudonym_reveal_logs_list",
        pseudonym_reveal_logs_list
    );

    // Contacts
    register_rpc!(module, "contact_request_send", contact_request_send);
    register_rpc!(module, "contact_request_accept", contact_request_accept);
    register_rpc!(module, "contact_request_decline", contact_request_decline);
    register_rpc!(module, "contact_request_cancel", contact_request_cancel);
    register_rpc!(module, "contact_list", contact_list);
    register_rpc!(module, "contact_remove", contact_remove);
    register_rpc!(module, "user_follow_create", user_follow_create);
    register_rpc!(module, "user_follow_remove", user_follow_remove);
    register_rpc!(module, "user_follow_list", user_follow_list);

    // Bot user
    register_rpc!(module, "bot_user_create", bot_user_create);
    register_rpc!(module, "bot_user_get_owners", bot_user_get_owners);
    register_rpc!(module, "bot_user_get_bots", bot_user_get_bots);
    register_rpc!(module, "bot_user_owner_set", bot_user_owner_set);
    register_rpc!(module, "bot_user_owner_remove", bot_user_owner_remove);

    Ok(())
}
