/*
 * endpoints/routes/file.rs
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
    // Hosted text blocks
    register_rpc!(module, "text_block_get", text_block_get);
    register_rpc!(module, "text_block_get_index", text_block_get_index);

    // Blob data
    register_rpc!(module, "blob_get", blob_get);
    register_rpc!(module, "blob_upload", blob_upload);
    register_rpc!(module, "blob_cancel", blob_cancel);

    // Blob hard deletion
    register_rpc!(module, "blob_hard_delete_preview", blob_hard_delete_preview);
    register_rpc!(module, "blob_hard_delete_confirm", blob_hard_delete_confirm);

    // Blob blacklist
    register_rpc!(module, "blob_blacklist_add", blob_blacklist_add);
    register_rpc!(module, "blob_blacklist_remove", blob_blacklist_remove);
    register_rpc!(module, "blob_blacklist_check", blob_blacklist_check);

    // Files
    register_rpc!(module, "file_create", file_create);
    register_rpc!(module, "file_create_batch", file_create_batch);
    register_rpc!(module, "file_edit", file_edit);
    register_rpc!(module, "file_set_description", file_set_description);
    register_rpc!(module, "file_set_license", file_set_license);
    register_rpc!(module, "file_set_metadata", file_set_metadata);
    register_rpc!(module, "file_get_presentation", file_get_presentation);
    register_rpc!(module, "file_get", file_get);
    register_rpc!(module, "file_delete", file_delete);
    register_rpc!(module, "file_hard_delete", file_hard_delete);
    register_rpc!(module, "file_move", file_move);
    register_rpc!(module, "file_restore", file_restore);
    register_rpc!(module, "file_rollback", file_rollback);

    // File revisions
    register_rpc!(module, "file_revision_get", file_revision_get);
    register_rpc!(module, "file_revision_edit", file_revision_edit);
    register_rpc!(module, "file_revision_count", file_revision_count);
    register_rpc!(module, "file_revision_range", file_revision_range);
    register_rpc!(
        module,
        "file_revision_page_history",
        file_revision_page_history
    );

    // Text
    register_rpc!(module, "text_create", text_create);
    register_rpc!(module, "text_get", text_get);

    Ok(())
}
