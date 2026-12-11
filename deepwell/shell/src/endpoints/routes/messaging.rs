/*
 * endpoints/routes/messaging.rs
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
    // Direct messages
    register_rpc!(module, "message_inbox_list", message_inbox_list);
    register_rpc!(module, "message_sent_list", message_sent_list);
    register_rpc!(module, "message_get", message_get);
    register_rpc!(module, "message_mark_read", message_mark_read);
    register_rpc!(module, "message_mark_unread", message_mark_unread);
    register_rpc!(
        module,
        "message_notification_summary",
        message_notification_summary
    );
    register_rpc!(module, "message_media_proxy_sign", message_media_proxy_sign);
    register_rpc!(
        module,
        "message_media_proxy_verify",
        message_media_proxy_verify
    );
    register_rpc!(module, "message_draft_list", message_draft_list);
    register_rpc!(module, "message_draft_get", message_draft_get);
    register_rpc!(module, "message_draft_create", message_draft_create);
    register_rpc!(module, "message_draft_edit", message_draft_edit);
    register_rpc!(module, "message_draft_delete", message_draft_delete);
    register_rpc!(module, "message_draft_send", message_draft_send);
    register_rpc!(module, "message_warrant_create", message_warrant_create);
    register_rpc!(module, "message_warrant_execute", message_warrant_execute);
    register_rpc!(module, "message_warrant_revoke", message_warrant_revoke);
    register_rpc!(module, "message_warrant_log_list", message_warrant_log_list);
    register_rpc!(
        module,
        "message_recipient_resolve",
        message_recipient_resolve
    );
    register_rpc!(
        module,
        "message_staff_notice_send",
        message_staff_notice_send
    );
    register_rpc!(
        module,
        "message_staff_notice_list",
        message_staff_notice_list
    );
    register_rpc!(module, "message_staff_notice_get", message_staff_notice_get);

    // Notifications
    register_rpc!(module, "notification_list", notification_list);
    register_rpc!(
        module,
        "notification_unread_count",
        notification_unread_count
    );
    register_rpc!(module, "notification_get", notification_get);
    register_rpc!(module, "notification_mark_read", notification_mark_read);
    register_rpc!(module, "notification_mark_unread", notification_mark_unread);
    register_rpc!(
        module,
        "notification_mark_all_read",
        notification_mark_all_read
    );
    register_rpc!(module, "notification_delete", notification_delete);
    register_rpc!(
        module,
        "notification_pending_applications",
        notification_pending_applications
    );

    Ok(())
}
