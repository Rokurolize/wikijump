/*
 * services/audit/structs/file.rs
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
        AuditEvent::FileCreate {
            user_id,
            site_id,
            page_id,
            file_id,
            revision_id,
        } => RawAuditEvent {
            event_type: "file.create",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: Some(revision_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::FileEdit {
            user_id,
            site_id,
            page_id,
            file_id,
            revision_id,
        } => RawAuditEvent {
            event_type: "file.edit",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: Some(revision_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::FileSetDescription {
            user_id,
            site_id,
            page_id,
            file_id,
        } => RawAuditEvent {
            event_type: "file.set_description",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::FileSetLicense {
            user_id,
            site_id,
            page_id,
            file_id,
            license,
        } => RawAuditEvent {
            event_type: "file.set_license",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: None,
            extra_string_1: license.map(Cow::Borrowed),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::FileSetMetadata {
            user_id,
            site_id,
            page_id,
            file_id,
        } => RawAuditEvent {
            event_type: "file.set_metadata",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: None,
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::FileUndelete {
            user_id,
            site_id,
            page_id,
            file_id,
            revision_id,
        } => RawAuditEvent {
            event_type: "file.undelete",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: Some(revision_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::FileRollback {
            user_id,
            site_id,
            page_id,
            file_id,
            revision_id,
            revision_number,
        } => RawAuditEvent {
            event_type: "file.rollback",
            ip_address,
            user_id: Some(user_id),
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: Some(revision_id),
            extra_string_1: None,
            extra_string_2: None,
            extra_number: Some(revision_number),
        },
        AuditEvent::ImportFile {
            site_id,
            page_id,
            file_id,
            file_name,
        } => RawAuditEvent {
            event_type: "import.file",
            ip_address,
            user_id: None,
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(str!(file_name))),
            extra_string_2: None,
            extra_number: None,
        },
        AuditEvent::ImportFileDelete {
            site_id,
            page_id,
            file_id,
            file_name,
        } => RawAuditEvent {
            event_type: "import.file-delete",
            ip_address,
            user_id: None,
            site_id: Some(site_id),
            page_id: Some(page_id),
            extra_id_1: Some(file_id),
            extra_id_2: None,
            extra_string_1: Some(Cow::Owned(str!(file_name))),
            extra_string_2: None,
            extra_number: None,
        },
        _ => unreachable!("non-file audit event routed to file::extract"),
    };

    Ok(raw_event)
}

#[cfg(test)]
mod tests {
    use super::super::test_helpers::{assert_event_type, extract};
    use super::super::*;

    #[test]
    fn extracts_file_create_event() {
        let raw = extract(AuditEvent::FileCreate {
            user_id: 31,
            site_id: 32,
            page_id: 33,
            file_id: 34,
            revision_id: 35,
        });
        assert_event_type(&raw, "file.create");
        assert_eq!(raw.user_id, Some(31));
        assert_eq!(raw.site_id, Some(32));
        assert_eq!(raw.page_id, Some(33));
        assert_eq!(raw.extra_id_1, Some(34));
        assert_eq!(raw.extra_id_2, Some(35));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_edit_event() {
        let raw = extract(AuditEvent::FileEdit {
            user_id: 36,
            site_id: 37,
            page_id: 38,
            file_id: 39,
            revision_id: 40,
        });
        assert_event_type(&raw, "file.edit");
        assert_eq!(raw.user_id, Some(36));
        assert_eq!(raw.site_id, Some(37));
        assert_eq!(raw.page_id, Some(38));
        assert_eq!(raw.extra_id_1, Some(39));
        assert_eq!(raw.extra_id_2, Some(40));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_set_description_event() {
        let raw = extract(AuditEvent::FileSetDescription {
            user_id: 41,
            site_id: 42,
            page_id: 43,
            file_id: 44,
        });
        assert_event_type(&raw, "file.set_description");
        assert_eq!(raw.user_id, Some(41));
        assert_eq!(raw.site_id, Some(42));
        assert_eq!(raw.page_id, Some(43));
        assert_eq!(raw.extra_id_1, Some(44));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_import_file_events() {
        let raw = extract(AuditEvent::ImportFile {
            site_id: 51,
            page_id: 52,
            file_id: 53,
            file_name: "theend.jpg",
        });
        assert_event_type(&raw, "import.file");
        assert_eq!(raw.user_id, None);
        assert_eq!(raw.site_id, Some(51));
        assert_eq!(raw.page_id, Some(52));
        assert_eq!(raw.extra_id_1, Some(53));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1.as_deref(), Some("theend.jpg"),);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);

        let raw = extract(AuditEvent::ImportFileDelete {
            site_id: 61,
            page_id: 62,
            file_id: 63,
            file_name: "gone.jpg",
        });
        assert_event_type(&raw, "import.file-delete");
        assert_eq!(raw.user_id, None);
        assert_eq!(raw.site_id, Some(61));
        assert_eq!(raw.page_id, Some(62));
        assert_eq!(raw.extra_id_1, Some(63));
        assert_eq!(raw.extra_id_2, None);
        assert_eq!(raw.extra_string_1.as_deref(), Some("gone.jpg"));
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_undelete_event() {
        let raw = extract(AuditEvent::FileUndelete {
            user_id: 41,
            site_id: 42,
            page_id: 43,
            file_id: 44,
            revision_id: 45,
        });
        assert_event_type(&raw, "file.undelete");
        assert_eq!(raw.user_id, Some(41));
        assert_eq!(raw.site_id, Some(42));
        assert_eq!(raw.page_id, Some(43));
        assert_eq!(raw.extra_id_1, Some(44));
        assert_eq!(raw.extra_id_2, Some(45));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, None);
    }

    #[test]
    fn extracts_file_rollback_event() {
        let raw = extract(AuditEvent::FileRollback {
            user_id: 46,
            site_id: 47,
            page_id: 48,
            file_id: 49,
            revision_id: 50,
            revision_number: 3,
        });
        assert_event_type(&raw, "file.rollback");
        assert_eq!(raw.user_id, Some(46));
        assert_eq!(raw.site_id, Some(47));
        assert_eq!(raw.page_id, Some(48));
        assert_eq!(raw.extra_id_1, Some(49));
        assert_eq!(raw.extra_id_2, Some(50));
        assert_eq!(raw.extra_string_1, None);
        assert_eq!(raw.extra_string_2, None);
        assert_eq!(raw.extra_number, Some(3));
    }
}
