/*
 * services/vote/mod.rs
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

mod policy;
mod service;
mod structs;

pub use self::policy::{
    is_self_vote_blocked, should_hide_score_before_vote,
    validate_self_vote_blocked_values,
};
pub use self::service::{
    MAXIMUM_VOTE_INVALIDATION_REASON_LENGTH, VoteService,
    normalize_vote_invalidation_reason, validate_batch_vote_window,
};
pub use self::structs::{
    BatchVoteAction, BatchVoteActionOutput, CountVoteHistory, CreateVote, GetVote,
    GetVoteHistory, VoteAction, VoteHistoryKind, VoteValue,
};
