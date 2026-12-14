/*
 * endpoints/routes/import.rs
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
    // Wikidot data import
    register_rpc!(module, "import_wikidot_user", import_wikidot_user);
    register_rpc!(
        module,
        "promote_observed_wikidot_identity",
        promote_observed_wikidot_identity
    );
    register_rpc!(module, "import_wikidot_site", import_wikidot_site);
    register_rpc!(
        module,
        "import_wikidot_site_roster",
        import_wikidot_site_roster
    );
    register_rpc!(module, "import_wikidot_page", import_wikidot_page);
    register_rpc!(
        module,
        "import_wikidot_page_revision",
        import_wikidot_page_revision
    );
    register_rpc!(module, "import_wikidot_file", import_wikidot_file);
    register_rpc!(
        module,
        "import_wikidot_file_delete",
        import_wikidot_file_delete
    );
    register_rpc!(
        module,
        "import_wikidot_page_files_verify",
        import_wikidot_page_files_verify
    );
    register_rpc!(
        module,
        "import_wikidot_discussion",
        import_wikidot_discussion
    );
    register_rpc!(module, "import_wikidot_forum", import_wikidot_forum);
    register_rpc!(
        module,
        "import_wikidot_page_revision_timeline",
        import_wikidot_page_revision_timeline
    );
    register_rpc!(module, "import_wikidot_watchers", import_wikidot_watchers);
    register_rpc!(
        module,
        "import_wikidot_page_votes",
        import_wikidot_page_votes
    );
    register_rpc!(
        module,
        "import_wikidot_page_meta_tags",
        import_wikidot_page_meta_tags
    );
    register_rpc!(
        module,
        "import_wikidot_page_attributions",
        import_wikidot_page_attributions
    );
    register_rpc!(
        module,
        "import_wikidot_wikicomma_page",
        import_wikidot_wikicomma_page
    );
    register_rpc!(
        module,
        "import_wikidot_admin_bridge",
        import_wikidot_admin_bridge
    );
    register_rpc!(module, "wikidot_bridge_configure", wikidot_bridge_configure);
    register_rpc!(
        module,
        "wikidot_content_bridge_status",
        wikidot_content_bridge_status
    );
    register_rpc!(module, "wikidot_bridge_ingest", wikidot_bridge_ingest);
    register_rpc!(module, "wikidot_bridge_events", wikidot_bridge_events);
    register_rpc!(module, "wikidot_corpus_delta", wikidot_corpus_delta);
    register_rpc!(
        module,
        "wikidot_bridge_missing_work",
        wikidot_bridge_missing_work
    );
    register_rpc!(module, "page_translation_get", page_translation_get);
    register_rpc!(module, "page_translation_set", page_translation_set);
    register_rpc!(module, "page_translation_remove", page_translation_remove);
    register_rpc!(module, "wiki_operations_status", wiki_operations_status);
    register_rpc!(module, "wikidot_username_capture", wikidot_username_capture);
    register_rpc!(
        module,
        "wikidot_username_capture_release",
        wikidot_username_capture_release
    );
    register_rpc!(
        module,
        "wikidot_username_capture_list",
        wikidot_username_capture_list
    );
    register_rpc!(
        module,
        "wikidot_username_capture_check",
        wikidot_username_capture_check
    );
    register_rpc!(module, "mirror_scope_get", mirror_scope_get);
    register_rpc!(module, "mirror_scope_set", mirror_scope_set);
    register_rpc!(module, "mirror_scope_reconcile", mirror_scope_reconcile);
    register_rpc!(
        module,
        "mirror_scope_reconcile_files",
        mirror_scope_reconcile_files
    );

    Ok(())
}
