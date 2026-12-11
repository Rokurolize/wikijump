/*
 * error/error_type/data.rs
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

use super::ErrorType;
use serde_json::Value as JsonValue;

impl ErrorType {
    pub fn data(&self) -> JsonValue {
        use crate::hash::blob_hash_to_hex;
        use serde_json::json;
        use std::fmt::Display;

        fn misc_errors_to_json<T: Display>(errors: &[T]) -> JsonValue {
            errors
                .iter()
                .map(|e| JsonValue::from(str!(e)))
                .collect::<Vec<_>>()
                .into()
        }

        match self {
            ErrorType::GetView(view_type) => json!(view_type),
            ErrorType::Fluent(errors) => misc_errors_to_json(errors),
            ErrorType::FluentParser(errors) => misc_errors_to_json(errors),
            ErrorType::Cryptography(extra) => json!(extra),
            ErrorType::SessionUserId {
                active_user_id,
                session_user_id,
            } => json!({
                "active_user_id": active_user_id,
                "session_user_id": session_user_id,
            }),
            ErrorType::FileNameTooLong { length, maximum } => json!({
                "length": length,
                "maximum": maximum,
            }),
            ErrorType::UserPasswordTooShort { length, minimum } => json!({
                "length": length,
                "minimum": minimum,
            }),
            ErrorType::UserRevisionConflict {
                expected_revision,
                current_revision,
            } => json!({
                "expected_revision": expected_revision,
                "current_revision": current_revision,
            }),
            ErrorType::UserPasswordBreached { breach_count } => json!({
                "breach_count": breach_count,
            }),
            ErrorType::LocaleInvalid { locale } | ErrorType::LocaleMissing { locale } => {
                json!({ "locale": locale })
            }
            ErrorType::LocaleMessageMissing { message_key }
            | ErrorType::LocaleMessageValueMissing { message_key } => json!({
                "message_key": message_key,
            }),
            ErrorType::LocaleMessageAttributeMissing {
                message_key,
                attribute,
            } => json!({
                "message_key": message_key,
                "attribute": attribute,
            }),
            ErrorType::FilterViolation {
                field,
                value,
                failed,
            } => json!({
                "field": field,
                "value": value,
                "failed_count": failed.len(),
            }),
            ErrorType::FilterRegexInvalid { regex }
            | ErrorType::SlugRuleRegexInvalid { regex }
            | ErrorType::ContentRuleRegexInvalid { regex } => json!({
                "regex": regex,
            }),
            ErrorType::ForumNecropostBlocked {
                threshold_days,
                days_since_last_post,
            } => json!({
                "threshold_days": threshold_days,
                "days_since_last_post": days_since_last_post,
            }),
            ErrorType::PageContentRuleViolation { missing } => json!({
                "missing": missing,
            }),
            ErrorType::SiteFeatureDisabled { feature } => json!({
                "feature": feature,
            }),
            ErrorType::ForumStaffPostRestricted { staff_reply_status } => json!({
                "staff_reply_status": staff_reply_status,
            }),
            ErrorType::InsecureHttpAssetDisallowed { urls } => json!({
                "urls": urls,
            }),
            ErrorType::ImageSizeLimitExceeded { reasons } => json!({
                "reasons": reasons,
            }),
            ErrorType::RedirectRestricted { is_offsite } => json!({
                "is_offsite": is_offsite,
            }),
            ErrorType::RedirectConfirmationRequired {
                destination,
                is_offsite,
            } => json!({
                "destination": destination,
                "is_offsite": is_offsite,
            }),
            ErrorType::ContentGateRoleRestricted { tag } => json!({
                "tag": tag,
            }),
            ErrorType::BlobSizeMismatch { expected, actual } => json!({
                "expected": expected,
                "actual": actual,
            }),
            ErrorType::BlobBlacklisted(bytes) => json!(*blob_hash_to_hex(bytes)),
            ErrorType::PageHoldActive {
                page_hold_id,
                user_id,
                created_at,
                reason,
            } => json!({
                "page_hold_id": page_hold_id,
                "user_id": user_id,
                "created_at": created_at,
                "reason": reason,
            }),
            ErrorType::RoleRevisionConflict {
                expected_revision,
                current_revision,
            } => json!({
                "expected_revision": expected_revision,
                "current_revision": current_revision,
            }),
            ErrorType::CyclicRoleViolation {
                role_id,
                parent_role_id,
            }
            | ErrorType::RoleHierarchyViolation {
                role_id,
                parent_role_id,
            } => json!({
                "role_id": role_id,
                "parent_role_id": parent_role_id,
            }),
            ErrorType::MessageDraftAlreadySent { record_id } => json!({
                "record_id": record_id,
            }),
            _ => json!(null),
        }
    }
}
