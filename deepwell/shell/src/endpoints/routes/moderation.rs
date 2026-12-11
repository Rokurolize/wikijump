/*
 * endpoints/routes/moderation.rs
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
    // Audit
    register_rpc!(module, "audit_log_list", audit_log_list);
    register_rpc!(module, "audit_log_get", audit_log_get);
    register_rpc!(module, "audit_monitor_create", audit_monitor_create);
    register_rpc!(module, "audit_monitor_list", audit_monitor_list);
    register_rpc!(module, "audit_monitor_update", audit_monitor_update);
    register_rpc!(module, "audit_monitor_delete", audit_monitor_delete);
    register_rpc!(module, "audit_monitor_run", audit_monitor_run);

    // Confusable slug detection & quarantine
    register_rpc!(module, "slug_confusable_check", slug_confusable_check);
    register_rpc!(module, "slug_quarantine_list", slug_quarantine_list);
    register_rpc!(module, "slug_quarantine_approve", slug_quarantine_approve);
    register_rpc!(module, "slug_quarantine_reject", slug_quarantine_reject);

    // Filters
    register_rpc!(module, "filter_create", filter_create);
    register_rpc!(module, "filter_update", filter_update);
    register_rpc!(module, "filter_get", filter_get);
    register_rpc!(module, "filter_list", filter_list);
    register_rpc!(module, "filter_delete", filter_delete);
    register_rpc!(module, "filter_restore", filter_restore);
    register_rpc!(module, "filter_import_badwords", filter_import_badwords);

    // Slug rules
    register_rpc!(module, "slug_rule_list", slug_rule_list);
    register_rpc!(module, "slug_rule_create", slug_rule_create);
    register_rpc!(module, "slug_rule_delete", slug_rule_delete);
    register_rpc!(module, "content_rule_list", content_rule_list);
    register_rpc!(module, "content_rule_create", content_rule_create);
    register_rpc!(module, "content_rule_delete", content_rule_delete);
    register_rpc!(module, "content_rule_check", content_rule_check);
    register_rpc!(
        module,
        "page_recommendations_similar",
        page_recommendations_similar
    );
    register_rpc!(
        module,
        "page_recommendations_for_user",
        page_recommendations_for_user
    );

    // Content gating (#2946)
    register_rpc!(module, "content_gate_site_list", content_gate_site_list);
    register_rpc!(module, "content_gate_site_upsert", content_gate_site_upsert);
    register_rpc!(module, "content_gate_site_delete", content_gate_site_delete);
    register_rpc!(module, "content_gate_page_list", content_gate_page_list);
    register_rpc!(module, "content_gate_page_set", content_gate_page_set);
    register_rpc!(
        module,
        "content_gate_user_pref_list",
        content_gate_user_pref_list
    );
    register_rpc!(
        module,
        "content_gate_user_pref_set",
        content_gate_user_pref_set
    );
    register_rpc!(
        module,
        "content_gate_user_pref_remove",
        content_gate_user_pref_remove
    );

    // Moderation review
    register_rpc!(module, "moderation_review_list", moderation_review_list);
    register_rpc!(module, "moderation_review_get", moderation_review_get);
    register_rpc!(
        module,
        "moderation_review_resolve",
        moderation_review_resolve
    );
    register_rpc!(module, "vandalism_config_get", vandalism_config_get);
    register_rpc!(module, "vandalism_config_update", vandalism_config_update);
    register_rpc!(module, "vandalism_toggle", vandalism_toggle);
    register_rpc!(module, "vandalism_action_list", vandalism_action_list);
    register_rpc!(module, "vandalism_action_review", vandalism_action_review);
    register_rpc!(
        module,
        "vandalism_user_restriction_get",
        vandalism_user_restriction_get
    );
    register_rpc!(
        module,
        "revert_monitor_config_get",
        revert_monitor_config_get
    );
    register_rpc!(
        module,
        "revert_monitor_config_update",
        revert_monitor_config_update
    );
    register_rpc!(module, "site_shared_ip_alerts", site_shared_ip_alerts);

    // Reports
    register_rpc!(module, "report_create", report_create);
    register_rpc!(module, "report_user_flag_get", report_user_flag_get);
    register_rpc!(module, "report_user_flag_retract", report_user_flag_retract);
    register_rpc!(module, "report_message_flag_get", report_message_flag_get);
    register_rpc!(
        module,
        "report_message_flag_retract",
        report_message_flag_retract
    );
    register_rpc!(module, "report_list", report_list);
    register_rpc!(module, "report_get", report_get);
    register_rpc!(module, "report_resolve", report_resolve);

    // CheckUser ("unmask") sockpuppet investigation tool
    register_rpc!(module, "checkuser_grant_create", checkuser_grant_create);
    register_rpc!(module, "checkuser_grant_revoke", checkuser_grant_revoke);
    register_rpc!(module, "checkuser_grants_list", checkuser_grants_list);
    register_rpc!(module, "checkuser_unmask_user", checkuser_unmask_user);
    register_rpc!(module, "checkuser_unmask_ip", checkuser_unmask_ip);
    register_rpc!(
        module,
        "checkuser_public_log_list",
        checkuser_public_log_list
    );

    // Mass rollback of user changes within a time window
    register_rpc!(module, "mass_rollback_preview", mass_rollback_preview);
    register_rpc!(module, "mass_rollback_execute", mass_rollback_execute);
    register_rpc!(module, "mass_rollback_undo", mass_rollback_undo);

    // Privacy-preserving hashed & CIDR IP bans
    register_rpc!(module, "ip_ban_create_hashed", ip_ban_create_hashed);
    register_rpc!(module, "ip_ban_create_cidr", ip_ban_create_cidr);
    register_rpc!(module, "ip_ban_revoke", ip_ban_revoke);
    register_rpc!(module, "ip_ban_list", ip_ban_list);
    register_rpc!(module, "ip_ban_check", ip_ban_check);

    Ok(())
}
