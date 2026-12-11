/*
 * endpoints/routes/system.rs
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
    // Miscellaneous
    register_rpc!(module, "ping", ping);
    register_rpc!(module, "status", status);
    register_rpc!(module, "echo", echo);
    register_rpc!(module, "error", yield_error);
    register_rpc!(module, "config", config_dump);
    register_rpc!(module, "normalize", normalize_method);

    // Server Information
    register_rpc!(module, "info", server_info);

    // Platform Settings & Registration Passcodes
    register_rpc!(module, "platform_settings_get", platform_settings_get);
    register_rpc!(module, "platform_setting_update", platform_setting_update);
    register_rpc!(
        module,
        "registration_spike_config_get",
        registration_spike_config_get
    );
    register_rpc!(
        module,
        "registration_spike_config_set",
        registration_spike_config_set
    );
    register_rpc!(
        module,
        "registration_passcode_issue",
        registration_passcode_issue
    );
    register_rpc!(
        module,
        "registration_passcode_revoke",
        registration_passcode_revoke
    );
    register_rpc!(
        module,
        "registration_challenge_issue",
        registration_challenge_issue
    );
    register_rpc!(
        module,
        "registration_challenge_verify",
        registration_challenge_verify
    );

    // Localization
    register_rpc!(module, "locale", locale_info);
    register_rpc!(module, "translate", translate_strings);

    // Web routing
    register_rpc!(module, "domains", platform_domains);
    register_rpc!(module, "caddyfile", generate_caddyfile);
    register_rpc!(module, "caddyfile_version", caddyfile_version);
    register_rpc!(module, "domain_tls_check", domain_tls_check);
    register_rpc!(module, "custom_domains_list", custom_domains_list);

    // Wikijump API v1 metadata and teapot
    register_rpc!(module, "api_info", api_info);
    register_rpc!(module, "teapot", teapot);

    // Basic errors
    register_rpc!(
        module,
        "basic_error_missing_site_slug",
        basic_error_missing_site_slug
    );
    register_rpc!(
        module,
        "basic_error_missing_custom_domain",
        basic_error_missing_custom_domain
    );
    register_rpc!(
        module,
        "basic_error_missing_page_slug",
        basic_error_missing_page_slug
    );
    register_rpc!(module, "basic_error_page_fetch", basic_error_page_fetch);
    register_rpc!(
        module,
        "basic_error_missing_file_name",
        basic_error_missing_file_name
    );
    register_rpc!(module, "basic_error_file_fetch", basic_error_file_fetch);
    register_rpc!(module, "basic_error_text_block", basic_error_text_block);
    register_rpc!(module, "basic_error_file_root", basic_error_file_root);
    register_rpc!(module, "basic_error_blob_fetch", basic_error_blob_fetch);
    register_rpc!(module, "basic_error_user_fetch", basic_error_user_fetch);
    register_rpc!(module, "basic_error_user_avatar", basic_error_user_avatar);

    // Backend date rendering (#2937)
    register_rpc!(module, "render_format_date", render_format_date);

    // Short links
    register_rpc!(module, "short_link_encode", short_link_encode);
    register_rpc!(module, "short_link_resolve", short_link_resolve);

    Ok(())
}
