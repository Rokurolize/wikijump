/*
 * services/user/structs/tests.rs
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

use super::*;
use crate::services::context::test_state::sample_user;
use time::macros::date;

pub(in crate::services::user) fn wikidot_user(user_id: i32) -> WikidotUserModel {
    WikidotUserModel {
        user_id,
        created_at: OffsetDateTime::UNIX_EPOCH,
        fetched_at: OffsetDateTime::UNIX_EPOCH,
        is_deleted: false,
        name: Some(str!("Imported User")),
        slug: Some(str!("imported-user")),
        avatar_s3_hash: None,
        real_name: Some(str!("Real Name")),
        gender: Some(str!("they/them")),
        birthday: Some(date!(2001 - 02 - 03)),
        location: None,
        biography: None,
        website: None,
        karma: 3,
        is_pro: false,
    }
}

#[test]
fn forwarding_preferences_round_trip_through_their_stored_text() {
    for (preference, text) in [
        (MessageEmailForwarding::Disabled, "disabled"),
        (MessageEmailForwarding::All, "all"),
        (MessageEmailForwarding::DirectOnly, "direct_only"),
    ] {
        assert_eq!(preference.to_string(), text);
        assert_eq!(MessageEmailForwarding::from_str(text), Ok(preference));
    }
}

#[test]
fn both_kinds_of_user_expose_the_same_accessors() {
    let local = User::from(WikijumpUserModel {
        birthday: Some(date!(1999 - 12 - 31)),
        ..sample_user(42)
    });
    assert_eq!(local.user_id(), 42);
    assert_eq!(local.slug(), Some("example-user"));
    assert_eq!(local.birthday(), Some(date!(1999 - 12 - 31)));
    assert!(local.is_wikijump());
    assert!(!local.is_wikidot());

    let imported = User::from(wikidot_user(7));
    assert_eq!(imported.user_id(), 7);
    assert_eq!(imported.slug(), Some("imported-user"));
    assert_eq!(imported.birthday(), Some(date!(2001 - 02 - 03)));
    assert!(!imported.is_wikijump());
    assert!(imported.is_wikidot());
}

#[test]
fn deleted_users_have_no_public_identity() {
    let local = User::from(WikijumpUserModel {
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
        ..sample_user(42)
    });
    let imported = User::from(WikidotUserModel {
        is_deleted: true,
        ..wikidot_user(7)
    });
    assert_eq!(local.into_public_identity(), None);
    assert_eq!(imported.into_public_identity(), None);
}

#[test]
fn only_local_users_unwrap_and_others_are_reported_in_the_error() {
    let local = User::from(sample_user(42));
    let imported = User::from(wikidot_user(7));
    assert_eq!(local.unwrap_wikijump().unwrap(), sample_user(42));
    assert_eq!(
        imported.unwrap_wikijump().unwrap_err().error_type,
        ErrorType::ExpectedWikijumpUser {
            was_user: Box::new(wikidot_user(7)),
        },
    );
}

#[test]
fn local_user_output_unwraps_and_carries_content_flags() {
    let output = UserOutput::new(sample_user(42).into(), None);
    assert_eq!(output.user_id(), 42);
    assert!(output.is_wikijump());
    assert!(!output.is_wikidot());

    let flag = ContentFlagWarning {
        field: str!("name"),
        reason_category: str!("content_flag"),
        public_reason: None,
    };
    let user = output.unwrap_wikijump().unwrap();
    assert!(user.content_flags.is_empty());
    let flagged = user.with_content_flags(vec![flag]);
    assert_eq!(flagged.content_flags.len(), 1);
    assert_eq!(flagged.content_flags[0].field, "name");
}

#[test]
fn imported_user_output_serializes_like_the_user_and_does_not_unwrap() {
    let output = UserOutput::new(wikidot_user(7).into(), Some(ADMIN_USER_ID));
    assert_eq!(output.user_id(), 7);
    assert!(!output.is_wikijump());
    assert!(output.is_wikidot());

    let json = serde_json::to_value(&output).unwrap();
    assert_eq!(json["user_type"], "wikidot");
    assert_eq!(
        json,
        serde_json::to_value(User::from(wikidot_user(7))).unwrap(),
    );
    assert_eq!(
        output.unwrap_wikijump().unwrap_err().error_type,
        ErrorType::ExpectedWikijumpUser {
            was_user: Box::new(wikidot_user(7)),
        },
    );
}

#[test]
fn update_output_dereferences_to_the_updated_user() {
    let output = UpdateUserOutput {
        user: sample_user(42),
        content_flags: Vec::new(),
    };
    assert_eq!(*output, sample_user(42));
}
