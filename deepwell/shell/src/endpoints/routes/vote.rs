/*
 * endpoints/routes/vote.rs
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
    // Votes
    register_rpc!(module, "vote_set", vote_set);
    register_rpc!(module, "vote_get", vote_get);
    register_rpc!(module, "vote_remove", vote_remove);
    register_rpc!(module, "vote_action", vote_action);
    register_rpc!(module, "vote_batch_action", vote_batch_action);
    register_rpc!(module, "vote_list", vote_list_get);
    register_rpc!(module, "vote_list_count", vote_list_count);
    register_rpc!(module, "vote_list_user", vote_list_user);
    register_rpc!(module, "wikidot_legacy_rate", wikidot_legacy_rate);

    Ok(())
}
