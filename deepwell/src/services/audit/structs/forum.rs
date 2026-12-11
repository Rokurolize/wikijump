/*
 * services/audit/structs/forum.rs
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

use super::{AuditEvent, RawAuditEvent};
use crate::error::prelude::Result;
use std::borrow::Cow;
use std::net::IpAddr;

pub(super) fn extract<'a>(
    event: &AuditEvent<'a>,
    ip_address: IpAddr,
) -> Result<RawAuditEvent<'a>> {
    let raw_event = match *event {
        AuditEvent::ForumThreadHardDeleted {
            site_id,
            forum_thread_id,
            actor_user_id,
            reason,
            deleted_post_count,
        } => RawAuditEvent {
            event_type: "forum.thread_hard_deleted",
            ip_address,
            user_id: Some(actor_user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_thread_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Borrowed(reason)),
            extra_string_2: None,
            extra_number: Some(i32::try_from(deleted_post_count).unwrap_or(i32::MAX)),
        },
        AuditEvent::ForumPostSetPinnedAuthor {
            site_id,
            forum_thread_id,
            forum_post_id,
            user_id,
        } => RawAuditEvent {
            event_type: "forum_post.set_pinned_author",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_thread_id),
            extra_id_2: forum_post_id,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ForumCategoryLockCreate {
            user_id,
            site_id,
            forum_category_id,
            forum_category_lock_id,
            ref lock_type,
        } => RawAuditEvent {
            event_type: "forum_category_lock.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_category_id),
            extra_id_2: Some(forum_category_lock_id),
            extra_string_1: Some(Cow::Owned(lock_type.clone())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ForumCategoryLockRemove {
            user_id,
            site_id,
            forum_category_id,
            forum_category_lock_id,
            ref lock_type,
        } => RawAuditEvent {
            event_type: "forum_category_lock.remove",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_category_id),
            extra_id_2: Some(forum_category_lock_id),
            extra_string_1: Some(Cow::Owned(lock_type.clone())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ForumGroupLockCreate {
            user_id,
            site_id,
            forum_group_id,
            forum_group_lock_id,
            ref lock_type,
        } => RawAuditEvent {
            event_type: "forum_group_lock.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_group_id),
            extra_id_2: Some(forum_group_lock_id),
            extra_string_1: Some(Cow::Owned(lock_type.clone())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ForumGroupLockRemove {
            user_id,
            site_id,
            forum_group_id,
            forum_group_lock_id,
            ref lock_type,
        } => RawAuditEvent {
            event_type: "forum_group_lock.remove",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_group_id),
            extra_id_2: Some(forum_group_lock_id),
            extra_string_1: Some(Cow::Owned(lock_type.clone())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ForumPostLockCreate {
            user_id,
            site_id,
            forum_post_id,
            forum_post_lock_id,
            ref lock_type,
        } => RawAuditEvent {
            event_type: "forum_post_lock.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_post_id),
            extra_id_2: Some(forum_post_lock_id),
            extra_string_1: Some(Cow::Owned(lock_type.clone())),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ForumPostLockRemove {
            user_id,
            site_id,
            forum_post_id,
            forum_post_lock_id,
            ref lock_type,
        } => RawAuditEvent {
            event_type: "forum_post_lock.remove",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: None,
            extra_id_1: Some(forum_post_id),
            extra_id_2: Some(forum_post_lock_id),
            extra_string_1: Some(Cow::Owned(lock_type.clone())),
            extra_string_2: None,
            extra_number: None,
        },
        _ => unreachable!("non-forum audit event routed to forum::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::{assert_event_type, extract};
    use super::super::*;

    #[test]
    fn extracts_forum_tier_lock_events() {
        let raw = extract(AuditEvent::ForumCategoryLockCreate {
            user_id: 80,
            site_id: 81,
            forum_category_id: 82,
            forum_category_lock_id: 83,
            lock_type: "permission-only".to_owned(),
        });
        assert_event_type(&raw, "forum_category_lock.create");
        assert_eq!(raw.user_id, Some(80));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(82));
        assert_eq!(raw.extra_id_2, Some(83));
        assert_eq!(raw.extra_string_1.as_deref(), Some("permission-only"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ForumCategoryLockRemove {
            user_id: 84,
            site_id: 81,
            forum_category_id: 82,
            forum_category_lock_id: 83,
            lock_type: "permission-only".to_owned(),
        });
        assert_event_type(&raw, "forum_category_lock.remove");
        assert_eq!(raw.user_id, Some(84));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(82));
        assert_eq!(raw.extra_id_2, Some(83));
        assert_eq!(raw.extra_string_1.as_deref(), Some("permission-only"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ForumGroupLockCreate {
            user_id: 85,
            site_id: 81,
            forum_group_id: 86,
            forum_group_lock_id: 87,
            lock_type: "wikidot".to_owned(),
        });
        assert_event_type(&raw, "forum_group_lock.create");
        assert_eq!(raw.user_id, Some(85));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(86));
        assert_eq!(raw.extra_id_2, Some(87));
        assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ForumGroupLockRemove {
            user_id: 88,
            site_id: 81,
            forum_group_id: 86,
            forum_group_lock_id: 87,
            lock_type: "wikidot".to_owned(),
        });
        assert_event_type(&raw, "forum_group_lock.remove");
        assert_eq!(raw.user_id, Some(88));
        assert_eq!(raw.site_id, Some(81));
        assert_eq!(raw.page_id, None);
        assert_eq!(raw.extra_id_1, Some(86));
        assert_eq!(raw.extra_id_2, Some(87));
        assert_eq!(raw.extra_string_1.as_deref(), Some("wikidot"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }
}
