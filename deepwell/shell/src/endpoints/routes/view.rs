/*
 * endpoints/routes/view.rs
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
    // Base theme pages
    register_rpc!(module, "theme_page_get", theme_page_get);
    register_rpc!(module, "theme_page_list", theme_page_list);
    register_rpc!(module, "theme_page_upsert", theme_page_upsert);
    register_rpc!(module, "theme_page_delete", theme_page_delete);
    register_rpc!(module, "page_set_base_theme", page_set_base_theme);
    register_rpc!(module, "theme_page_export_iftags", theme_page_export_iftags);

    // Web server
    register_rpc!(module, "preload_view", preload_view);
    register_rpc!(module, "article_view", article_view);
    register_rpc!(
        module,
        "article_view_cache_metadata",
        article_view_cache_metadata
    );
    register_rpc!(module, "page_view", page_view);
    register_rpc!(module, "page_backlinks_view", page_backlinks_view);
    register_rpc!(module, "page_children_tree_view", page_children_tree_view);
    register_rpc!(module, "page_preview_view", page_preview_view);
    register_rpc!(module, "page_authorship_view", page_authorship_view);
    register_rpc!(module, "page_reading_time_get", page_reading_time_get);
    register_rpc!(module, "page_draft_save", page_draft_save);
    register_rpc!(module, "page_draft_get", page_draft_get);
    register_rpc!(module, "page_draft_exists", page_draft_exists);
    register_rpc!(module, "page_draft_remove", page_draft_remove);
    register_rpc!(module, "page_draft_list_user", page_draft_list_user);
    register_rpc!(module, "page_draft_discard", page_draft_discard);
    register_rpc!(
        module,
        "page_draft_convert_to_pull_request",
        page_draft_convert_to_pull_request
    );
    register_rpc!(
        module,
        "site_tools_orphaned_pages",
        site_tools_orphaned_pages
    );
    register_rpc!(module, "site_tools_wanted_pages", site_tools_wanted_pages);
    register_rpc!(module, "site_tools_list_drafts", site_tools_list_drafts);
    register_rpc!(module, "user_view", user_view);
    register_rpc!(module, "admin_view", admin_view);

    Ok(())
}
