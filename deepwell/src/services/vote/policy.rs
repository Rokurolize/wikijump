/*
 * services/vote/policy.rs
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

use crate::error::prelude::{Error, ErrorType, Result};
use std::collections::BTreeSet;

/// Valid configurable vote values that can be restricted for self-voting:
/// `-1` (downvote), `1` (upvote / 1 star), and `2..=5` (2–5 stars).
pub fn validate_self_vote_blocked_values(values: &[i16]) -> Result<Vec<i16>> {
    let mut normalized = BTreeSet::new();
    for &value in values {
        if !matches!(value, -1 | 1..=5) {
            return Err(Error::new(
                format!(
                    "invalid self-vote blocked score value {value}; expected -1 or 1..=5"
                ),
                ErrorType::BadRequest,
            )
            .into());
        }
        normalized.insert(value);
    }
    Ok(normalized.into_iter().collect())
}

/// Returns true when `actor_user_id` is an author of the page and `value` is in
/// the effective `blocked_values` list.
pub fn is_self_vote_blocked(
    actor_user_id: i64,
    author_user_ids: &[i64],
    value: i16,
    blocked_values: &[i16],
) -> bool {
    if blocked_values.is_empty() || actor_user_id <= 0 {
        return false;
    }
    author_user_ids.contains(&actor_user_id) && blocked_values.contains(&value)
}

/// Returns true when the API should hint to the client that the page's score
/// ought to be hidden until the viewer casts a vote.
pub fn should_hide_score_before_vote(
    hide_score_before_vote: bool,
    viewer_has_voted: bool,
) -> bool {
    hide_score_before_vote && !viewer_has_voted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_self_vote_blocked_values_deduplicates_and_sorts() {
        let normalized =
            validate_self_vote_blocked_values(&[1, -1, 1, 5]).expect("valid vote values");
        assert_eq!(normalized, vec![-1, 1, 5]);
        assert_eq!(
            validate_self_vote_blocked_values(&[]).unwrap(),
            Vec::<i16>::new()
        );
    }

    #[test]
    fn validate_self_vote_blocked_values_rejects_out_of_range() {
        assert!(validate_self_vote_blocked_values(&[0]).is_err());
        assert!(validate_self_vote_blocked_values(&[-2]).is_err());
        assert!(validate_self_vote_blocked_values(&[6]).is_err());
    }

    #[test]
    fn is_self_vote_blocked_enforces_author_and_value_match() {
        let authors = [42, 99];
        assert!(is_self_vote_blocked(42, &authors, 1, &[1]));
        assert!(!is_self_vote_blocked(42, &authors, -1, &[1]));
        assert!(is_self_vote_blocked(99, &authors, -1, &[-1, 1]));
        assert!(!is_self_vote_blocked(7, &authors, 1, &[-1, 1]));
        assert!(!is_self_vote_blocked(42, &authors, 1, &[]));
    }

    #[test]
    fn should_hide_score_before_vote_only_hides_before_voting() {
        assert!(should_hide_score_before_vote(true, false));
        assert!(!should_hide_score_before_vote(true, true));
        assert!(!should_hide_score_before_vote(false, false));
        assert!(!should_hide_score_before_vote(false, true));
    }
}
