/*
 * endpoints/routes/forum.rs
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
    // Forum creation
    register_rpc!(module, "forum_group_create", forum_group_create);
    register_rpc!(module, "forum_category_create", forum_category_create);
    register_rpc!(module, "forum_thread_create", forum_thread_create);
    register_rpc!(module, "forum_thread_list", forum_thread_list);
    register_rpc!(
        module,
        "forum_thread_necropost_check",
        forum_thread_necropost_check
    );
    register_rpc!(module, "forum_thread_soft_delete", forum_thread_soft_delete);
    register_rpc!(module, "forum_thread_hard_delete", forum_thread_hard_delete);
    register_rpc!(module, "forum_thread_backlinks", forum_thread_backlinks);

    // Forum tier locks
    register_rpc!(
        module,
        "forum_category_lock_create",
        forum_category_lock_create
    );
    register_rpc!(
        module,
        "forum_category_lock_remove",
        forum_category_lock_remove
    );
    register_rpc!(module, "forum_group_lock_create", forum_group_lock_create);
    register_rpc!(module, "forum_group_lock_remove", forum_group_lock_remove);
    register_rpc!(module, "forum_post_lock_create", forum_post_lock_create);
    register_rpc!(module, "forum_post_lock_remove", forum_post_lock_remove);
    register_rpc!(module, "forum_post_lock_get", forum_post_lock_get);

    // Forum tags
    register_rpc!(module, "forum_thread_tags_get", forum_thread_tags_get);
    register_rpc!(module, "forum_thread_tags_set", forum_thread_tags_set);
    register_rpc!(module, "forum_thread_tag_add", forum_thread_tag_add);
    register_rpc!(module, "forum_thread_tag_remove", forum_thread_tag_remove);
    register_rpc!(module, "forum_threads_by_tag", forum_threads_by_tag);
    register_rpc!(module, "forum_post_tags_get", forum_post_tags_get);
    register_rpc!(module, "forum_post_tags_set", forum_post_tags_set);
    register_rpc!(module, "forum_post_tag_add", forum_post_tag_add);
    register_rpc!(module, "forum_post_tag_remove", forum_post_tag_remove);

    // Forum critique & greenlights
    register_rpc!(
        module,
        "forum_critique_workflow_upsert",
        forum_critique_workflow_upsert
    );
    register_rpc!(
        module,
        "forum_critique_workflow_list",
        forum_critique_workflow_list
    );
    register_rpc!(module, "forum_critique_get", forum_critique_get);
    register_rpc!(
        module,
        "forum_critique_greenlight_grant",
        forum_critique_greenlight_grant
    );
    register_rpc!(
        module,
        "forum_critique_greenlight_revoke",
        forum_critique_greenlight_revoke
    );
    register_rpc!(
        module,
        "forum_critique_advance_to_draft",
        forum_critique_advance_to_draft
    );
    register_rpc!(module, "forum_critique_set_stage", forum_critique_set_stage);
    register_rpc!(module, "forum_structure_get", forum_structure_get);

    // Forum posts
    register_rpc!(module, "forum_post_create", forum_post_create);
    register_rpc!(module, "forum_post_delete", forum_post_delete);
    register_rpc!(
        module,
        "forum_post_set_pinned_author",
        forum_post_set_pinned_author
    );
    register_rpc!(
        module,
        "forum_post_check_collapsible",
        forum_post_check_collapsible
    );
    register_rpc!(
        module,
        "forum_post_set_staff_status",
        forum_post_set_staff_status
    );
    register_rpc!(module, "forum_post_select", forum_post_select);
    register_rpc!(module, "forum_post_get", forum_post_get);
    register_rpc!(module, "forum_post_source_get", forum_post_source_get);
    register_rpc!(module, "forum_post_page_summary", forum_post_page_summary);
    register_rpc!(
        module,
        "forum_reply_notification_list",
        forum_reply_notification_list
    );
    register_rpc!(
        module,
        "forum_reply_notification_mark_read",
        forum_reply_notification_mark_read
    );
    register_rpc!(
        module,
        "forum_reply_notification_mark_all_read",
        forum_reply_notification_mark_all_read
    );

    Ok(())
}
