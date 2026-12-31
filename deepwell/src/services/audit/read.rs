/*
 * services/audit/read.rs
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

use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::audit_log::{self, Entity as AuditLog};
use crate::models::audit_monitor::{self, Entity as AuditMonitor};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::permission::PermissionService;
use crate::types::Maybe;
use crate::utils::now;
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use serde_json::{Map as JsonMap, Value as JsonValue, json};
use std::net::IpAddr;

const DEFAULT_AUDIT_LIMIT: u64 = 50;
const MAX_AUDIT_LIMIT: u64 = 100;

const ACTOR_USER_ID_EVENTS: &[&str] = &[
    "user.delete",
    "site.create",
    "site.delete",
    "site.update",
    "page_category.update",
    "page.create",
    "page.edit",
    "page.edit_denied",
    "page_revision.update_visibility",
    "page_revision.update_comments",
    "page.move",
    "page.delete",
    "page.undelete",
    "page.rollback",
    "page_layout.update",
    "page_theme.update",
    "file.create",
    "file.edit",
    "file.undelete",
    "file.rollback",
    "role.create",
    "role.update",
    "role.delete",
    "role.reparent",
    "user_role.grant",
    "user_role.revoke",
    "role.update_permissions",
    "page_lock.create",
    "page_lock.remove",
    "page_hold.create",
    "page_hold.lift",
    "authorization_token.create",
    "authorization_token.revoke",
    "platform-setting.update",
    "registration-passcode.issue",
    "registration-passcode.revoke",
    "audit_monitor.create",
    "audit_monitor.update",
    "audit_monitor.delete",
    "filter.flag",
    "moderation_review.resolve",
    "vandalism.flag",
    "report.create",
    "slug_rule.create",
    "slug_rule.delete",
    "ban_search.lookup",
];

const ACTOR_EXTRA_ID1_EVENTS: &[&str] = &[
    "site_ban.create",
    "site_ban.remove",
    "site_member.join",
    "site_member.remove",
];

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum AuditQueryScope {
    All,
    Platform,
    Site { site_id: i64 },
}

impl AuditQueryScope {
    pub fn site_id(&self) -> Option<i64> {
        match self {
            AuditQueryScope::Site { site_id } => Some(*site_id),
            AuditQueryScope::All | AuditQueryScope::Platform => None,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AuditLogQuery {
    #[serde(flatten)]
    pub scope: AuditQueryScope,
    #[serde(default)]
    pub event_type: Option<String>,
    #[serde(default)]
    pub event_type_prefix: Option<String>,
    #[serde(default)]
    pub actor_user_id: Option<i64>,
    #[serde(default)]
    pub user_id: Option<i64>,
    #[serde(default)]
    pub page_id: Option<i64>,
    #[serde(default)]
    pub file_id: Option<i64>,
    #[serde(default)]
    pub role_id: Option<i64>,
    #[serde(default)]
    pub member_user_id: Option<i64>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub created_after: Option<TimeDateTimeWithTimeZone>,
    #[serde(default = "default_true")]
    pub created_after_inclusive: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub created_before: Option<TimeDateTimeWithTimeZone>,
    #[serde(default = "default_true")]
    pub created_before_inclusive: bool,
    #[serde(default)]
    pub cursor: Option<i64>,
    #[serde(default)]
    pub limit: Option<u64>,
}

impl AuditLogQuery {
    pub fn validate(&self) -> Result<()> {
        if self
            .limit
            .is_some_and(|limit| limit == 0 || limit > MAX_AUDIT_LIMIT)
        {
            return Err(Error::new(
                format!("audit log limit must be between 1 and {MAX_AUDIT_LIMIT}"),
                ErrorType::BadRequest,
            )
            .into());
        }

        if self.event_type.as_deref().is_some_and(str::is_empty)
            || self.event_type_prefix.as_deref().is_some_and(str::is_empty)
        {
            return Err(Error::new(
                "audit event type filters must not be empty",
                ErrorType::BadRequest,
            )
            .into());
        }

        Ok(())
    }
}

impl Default for AuditLogQuery {
    fn default() -> Self {
        AuditLogQuery {
            scope: AuditQueryScope::All,
            event_type: None,
            event_type_prefix: None,
            actor_user_id: None,
            user_id: None,
            page_id: None,
            file_id: None,
            role_id: None,
            member_user_id: None,
            created_after: None,
            created_after_inclusive: true,
            created_before: None,
            created_before_inclusive: true,
            cursor: None,
            limit: None,
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AuditEventView {
    pub event_id: i64,
    pub event_type: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub site_id: Option<i64>,
    pub page_id: Option<i64>,
    pub actor_user_id: Option<i64>,
    pub subject_user_id: Option<i64>,
    pub ip_address: Option<String>,
    pub metadata: JsonValue,
    pub metadata_redacted: bool,
    pub redacted_fields: Vec<&'static str>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct AuditLogListView {
    pub events: Vec<AuditEventView>,
    pub next_cursor: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct AuditMonitorView {
    pub monitor_id: i64,
    pub site_id: Option<i64>,
    pub name: String,
    pub query: AuditLogQuery,
    pub created_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: TimeDateTimeWithTimeZone,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum AuditReadAccess {
    PlatformStaff,
    SiteAdmin(i64),
}

impl AuditReadAccess {
    pub fn includes_ip_address(self) -> bool {
        matches!(self, AuditReadAccess::PlatformStaff)
    }
}

fn bad_request(message: impl Into<String>) -> Error {
    Error::new(message.into(), ErrorType::BadRequest)
}

fn permission_denied(message: impl Into<String>) -> Error {
    Error::new(message.into(), ErrorType::PermissionDenied)
}

pub async fn authorize_audit_scope(
    ctx: &ServiceContext<'_>,
    scope: &AuditQueryScope,
    action: &str,
) -> Result<AuditReadAccess> {
    let actor_user_id = ctx.request().user_id().or_raise(|| {
        Error::new(
            format!("{action} requires an authenticated user"),
            ErrorType::NotAuthenticated,
        )
    })?;

    if actor_user_id == ADMIN_USER_ID {
        return Ok(AuditReadAccess::PlatformStaff);
    }

    if let AuditQueryScope::Site { site_id } = scope {
        let allowed = PermissionService::check_user_can_access_admin(
            ctx,
            Some(actor_user_id),
            *site_id,
        )
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to check audit access permission to {action}"),
                ErrorType::Permission,
            )
        })?;

        if allowed {
            return Ok(AuditReadAccess::SiteAdmin(*site_id));
        }
    }

    Err(permission_denied(format!("user does not have permission to {action}")).into())
}

fn json_object(
    entries: impl IntoIterator<Item = (&'static str, JsonValue)>,
) -> JsonValue {
    entries
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect::<JsonMap<_, _>>()
        .into()
}

fn parse_metadata_json(value: Option<&str>) -> JsonValue {
    value
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(JsonValue::Null)
}

fn sanitize_json(value: JsonValue, redacted_fields: &mut Vec<&'static str>) -> JsonValue {
    match value {
        JsonValue::Object(entries) => entries
            .into_iter()
            .map(|(key, item)| {
                let redact = matches!(
                    key.as_str(),
                    "email" | "password" | "token" | "secret" | "passcode" | "regex"
                );
                if redact {
                    if !redacted_fields.contains(&"sensitive-value") {
                        redacted_fields.push("sensitive-value");
                    }
                    (key, JsonValue::String("<redacted>".to_owned()))
                } else {
                    (key, sanitize_json(item, redacted_fields))
                }
            })
            .collect::<JsonMap<_, _>>()
            .into(),
        JsonValue::Array(items) => items
            .into_iter()
            .map(|item| sanitize_json(item, redacted_fields))
            .collect::<Vec<_>>()
            .into(),
        value => value,
    }
}

fn changed_fields_metadata(
    previous: Option<&str>,
    changed: Option<&str>,
    redacted_fields: &mut Vec<&'static str>,
) -> JsonValue {
    json_object([
        (
            "previous_fields",
            sanitize_json(parse_metadata_json(previous), redacted_fields),
        ),
        (
            "changed_fields",
            sanitize_json(parse_metadata_json(changed), redacted_fields),
        ),
    ])
}

fn audit_principals(model: &audit_log::Model) -> (Option<i64>, Option<i64>) {
    let user_id = model.user_id;
    let extra_id_1 = model.extra_id_1;

    match model.event_type.as_str() {
        "user.create" | "user.activate-wikidot" | "user.update" | "user.update_mfa" => {
            (None, user_id)
        }
        "user.delete" => (user_id, extra_id_1),
        "site_ban.create" | "site_ban.remove" => (extra_id_1, user_id),
        "site_member.join" | "site_member.remove" => (extra_id_1, user_id),
        "site_application.review" => (extra_id_1, user_id),
        "site_application.submit"
        | "site_application.previously_banned"
        | "site_application.withdraw" => (user_id, user_id),
        "ban_search.lookup" => (user_id, extra_id_1),
        "user_role.grant" | "user_role.revoke" => (user_id, extra_id_1),
        "import.user" | "filter.violation" => (None, user_id),
        _ => (user_id, None),
    }
}

fn project_audit_event(model: &audit_log::Model, include_ip: bool) -> AuditEventView {
    let mut redacted_fields = Vec::new();
    if !include_ip {
        redacted_fields.push("ip_address");
    }

    let metadata = match model.event_type.as_str() {
        "user.create"
        | "user.activate-wikidot"
        | "user.delete"
        | "site.create"
        | "site.delete"
        | "page.create"
        | "page.edit"
        | "page_revision.update_visibility"
        | "page_revision.update_comments"
        | "file.create"
        | "file.edit"
        | "file.undelete"
        | "role.create"
        | "role.delete"
        | "role.reparent"
        | "site_member.join"
        | "user_role.revoke"
        | "page_hold.create"
        | "page_hold.lift"
        | "audit_monitor.create"
        | "audit_monitor.update"
        | "audit_monitor.delete" => json!({}),
        "user.update" | "site.update" | "page_category.update" | "page_theme.update" => {
            changed_fields_metadata(
                model.extra_string_1.as_deref(),
                model.extra_string_2.as_deref(),
                &mut redacted_fields,
            )
        }
        "user.update_mfa" => json_object([("operation", json!(model.extra_string_1))]),
        "ban_search.lookup" => json_object([("outcome", json!(model.extra_string_1))]),
        "site_application.submit" => {
            json_object([("outcome", json!(model.extra_string_1))])
        }
        "site_application.previously_banned" => json_object([
            ("outcome", json!(model.extra_string_1)),
            ("prior_ban_count", json!(model.extra_number)),
        ]),
        "site_application.review" => {
            json_object([("decision", json!(model.extra_string_1))])
        }
        "site_application.withdraw" => json!({}),
        "forum_post.set_pinned_author" => json_object([
            ("forum_thread_id", json!(model.extra_id_1)),
            ("forum_post_id", json!(model.extra_id_2)),
        ]),
        "site_ban.create" => {
            let stored = parse_metadata_json(model.extra_string_1.as_deref());
            redacted_fields.push("private-reason");
            if stored.is_object() {
                json_object([
                    (
                        "public_reason",
                        stored
                            .get("public_reason")
                            .cloned()
                            .unwrap_or(JsonValue::Null),
                    ),
                    (
                        "private_reason_present",
                        stored
                            .get("private_reason_present")
                            .cloned()
                            .unwrap_or(JsonValue::Null),
                    ),
                    ("private_reason_redacted", json!(true)),
                    ("banned_until", json!(model.extra_string_2)),
                ])
            } else {
                json_object([
                    ("public_reason", JsonValue::Null),
                    (
                        "private_reason_present",
                        json!(model.extra_string_1.is_some()),
                    ),
                    ("private_reason_redacted", json!(true)),
                    ("banned_until", json!(model.extra_string_2)),
                ])
            }
        }
        "site_ban.remove" | "site_member.remove" => {
            json_object([("reason", json!(model.extra_string_1))])
        }
        "page.move" => json_object([
            ("old_slug", json!(model.extra_string_1)),
            ("new_slug", json!(model.extra_string_2)),
        ]),
        "page.delete" | "page.undelete" => {
            json_object([("page_slug", json!(model.extra_string_1))])
        }
        "page.rollback" | "file.rollback" => {
            json_object([("target_revision_number", json!(model.extra_number))])
        }
        "page_layout.update" => json_object([("layout", json!(model.extra_string_1))]),
        "page.edit_denied" => {
            let stored = parse_metadata_json(model.extra_string_1.as_deref());
            json_object([
                (
                    "action",
                    stored.get("action").cloned().unwrap_or(JsonValue::Null),
                ),
                (
                    "cause",
                    stored.get("cause").cloned().unwrap_or(JsonValue::Null),
                ),
                (
                    "first_occurred_at",
                    stored
                        .get("first_occurred_at")
                        .cloned()
                        .unwrap_or(JsonValue::Null),
                ),
                (
                    "last_occurred_at",
                    stored
                        .get("last_occurred_at")
                        .cloned()
                        .unwrap_or(JsonValue::Null),
                ),
                ("occurrence_count", json!(model.extra_number)),
            ])
        }
        "filter.violation" => {
            let stored = parse_metadata_json(model.extra_string_1.as_deref());
            let filter_id = stored.get("filter_id").cloned().unwrap_or(JsonValue::Null);
            let field = stored.get("field").cloned().unwrap_or(JsonValue::Null);
            redacted_fields.extend(["regex", "description", "submitted-value"]);
            json_object([
                ("filter_id", filter_id),
                ("field", field),
                ("regex_redacted", json!(true)),
                ("description_redacted", json!(true)),
                ("submitted_value_redacted", json!(true)),
            ])
        }
        "filter.flag" => {
            let stored = parse_metadata_json(model.extra_string_1.as_deref());
            let filter_id = stored.get("filter_id").cloned().unwrap_or(JsonValue::Null);
            let object_type = stored
                .get("object_type")
                .cloned()
                .unwrap_or(JsonValue::Null);
            let object_id = stored.get("object_id").cloned().unwrap_or(JsonValue::Null);
            let field = stored.get("field").cloned().unwrap_or(JsonValue::Null);
            let public_reason = stored
                .get("public_reason")
                .cloned()
                .unwrap_or(JsonValue::Null);
            redacted_fields.extend(["regex", "description", "submitted-value"]);
            json_object([
                ("filter_id", filter_id),
                ("review_item_id", json!(model.extra_id_1)),
                ("incidence_id", json!(model.extra_id_2)),
                ("object_type", object_type),
                ("object_id", object_id),
                ("field", field),
                ("public_reason", public_reason),
                ("regex_redacted", json!(true)),
                ("description_redacted", json!(true)),
                ("submitted_value_redacted", json!(true)),
            ])
        }
        "moderation_review.resolve" => json_object([
            ("review_item_id", json!(model.extra_id_1)),
            ("outcome", json!(model.extra_string_1)),
            ("note", json!(model.extra_string_2)),
        ]),
        "vandalism.flag" => {
            let stored = parse_metadata_json(model.extra_string_1.as_deref());
            json_object([
                ("review_item_id", json!(model.extra_id_1)),
                ("score_id", json!(model.extra_id_2)),
                ("page_id", json!(model.page_id)),
                (
                    "revision_id",
                    stored
                        .get("revision_id")
                        .cloned()
                        .unwrap_or(JsonValue::Null),
                ),
                (
                    "score",
                    stored.get("score").cloned().unwrap_or(JsonValue::Null),
                ),
                (
                    "model_version",
                    stored
                        .get("model_version")
                        .cloned()
                        .unwrap_or(JsonValue::Null),
                ),
                (
                    "heuristic_version",
                    stored
                        .get("heuristic_version")
                        .cloned()
                        .unwrap_or(JsonValue::Null),
                ),
            ])
        }
        "report.create" => {
            let stored = parse_metadata_json(model.extra_string_1.as_deref());
            json_object([
                ("review_item_id", json!(model.extra_id_1)),
                (
                    "object_type",
                    stored
                        .get("object_type")
                        .cloned()
                        .unwrap_or(JsonValue::Null),
                ),
                (
                    "object_id",
                    stored.get("object_id").cloned().unwrap_or(JsonValue::Null),
                ),
                (
                    "reason",
                    stored.get("reason").cloned().unwrap_or(JsonValue::Null),
                ),
            ])
        }
        "role.update" => json_object([
            ("name", json!(model.extra_string_1)),
            ("description", json!(model.extra_string_2)),
        ]),
        "user_role.grant" => json_object([("expires_at", json!(model.extra_string_1))]),
        "role.update_permissions" => json_object([
            (
                "old_permissions",
                parse_metadata_json(model.extra_string_1.as_deref()),
            ),
            (
                "new_permissions",
                parse_metadata_json(model.extra_string_2.as_deref()),
            ),
        ]),
        "page_lock.create" | "page_lock.remove" => {
            json_object([("lock_type", json!(model.extra_string_1))])
        }
        "authorization_token.create" => {
            redacted_fields.push("description");
            json_object([
                ("object_type", json!(model.extra_string_1)),
                ("description_redacted", json!(true)),
            ])
        }
        "authorization_token.verify" => {
            json_object([("object_type", json!(model.extra_string_1))])
        }
        "authorization_token.revoke" => {
            json_object([("object_type", json!(model.extra_string_1))])
        }
        "import.user" => json_object([
            ("user_slug", json!(model.extra_string_1)),
            ("user_name", json!(model.extra_string_2)),
        ]),
        "import.site" => json_object([
            ("site_slug", json!(model.extra_string_1)),
            ("site_name", json!(model.extra_string_2)),
        ]),
        "import.site_roster" => {
            json_object([("member_count", json!(model.extra_number))])
        }
        "import.page" => json_object([("page_slug", json!(model.extra_string_1))]),
        "import.file" | "import.file-delete" => {
            json_object([("file_name", json!(model.extra_string_1))])
        }
        "platform-setting.update" => {
            redacted_fields.push("setting-value");
            let key = model
                .extra_string_1
                .as_deref()
                .and_then(|value| value.split_once(':'))
                .map(|(key, _)| key);
            json_object([
                ("key", json!(key)),
                ("previous_value_redacted", json!(true)),
                ("new_value_redacted", json!(true)),
            ])
        }
        "registration-passcode.issue" | "registration-passcode.revoke" => {
            if model.event_type == "registration-passcode.issue" {
                redacted_fields.push("passcode-label");
            }
            json_object([("passcode_id", json!(model.extra_id_1))])
        }
        _ => {
            redacted_fields.push("metadata");
            JsonValue::Null
        }
    };

    let mut metadata = metadata;
    if let JsonValue::Object(ref mut entries) = metadata {
        match model.event_type.as_str() {
            "page.create"
            | "page.edit"
            | "page_revision.update_visibility"
            | "page_revision.update_comments"
            | "page.move"
            | "page.delete"
            | "page.undelete"
            | "page.rollback" => {
                entries.insert("revision_id".into(), json!(model.extra_id_1));
                if matches!(model.event_type.as_str(), "page.create" | "page.undelete") {
                    entries.insert("category_id".into(), json!(model.extra_id_2));
                }
            }
            "file.create" | "file.edit" | "file.undelete" | "file.rollback" => {
                entries.insert("file_id".into(), json!(model.extra_id_1));
                entries.insert("revision_id".into(), json!(model.extra_id_2));
            }
            "role.create" | "role.update" | "role.delete" | "role.update_permissions" => {
                entries.insert("role_id".into(), json!(model.extra_id_1));
            }
            "role.reparent" => {
                entries.insert("role_id".into(), json!(model.extra_id_1));
                entries.insert("new_parent_role_id".into(), json!(model.extra_id_2));
            }
            "user_role.grant" | "user_role.revoke" => {
                entries.insert("role_id".into(), json!(model.extra_id_2));
            }
            "page_lock.create" | "page_lock.remove" => {
                entries.insert("page_lock_id".into(), json!(model.extra_id_1));
            }
            "page_hold.create" | "page_hold.lift" => {
                entries.insert("page_hold_id".into(), json!(model.extra_id_1));
            }
            "authorization_token.verify" => {
                entries.insert("token_id".into(), json!(model.extra_id_1));
            }
            "authorization_token.revoke" => {
                entries.insert("token_id".into(), json!(model.extra_id_1));
            }
            "import.file" | "import.file-delete" => {
                entries.insert("file_id".into(), json!(model.extra_id_1));
            }
            "audit_monitor.create" | "audit_monitor.update" | "audit_monitor.delete" => {
                entries.insert("monitor_id".into(), json!(model.extra_id_1));
                entries.insert("name".into(), json!(model.extra_string_1));
            }
            "page_category.update" => {
                entries.insert("category_id".into(), json!(model.extra_id_1));
            }
            "site_ban.remove" => {
                entries.insert("relation_id".into(), json!(model.extra_id_2));
            }
            _ => {}
        }
    }

    let (actor_user_id, subject_user_id) = audit_principals(model);
    AuditEventView {
        event_id: model.event_id,
        event_type: model.event_type.clone(),
        created_at: model.created_at,
        site_id: model.site_id,
        page_id: model.page_id,
        actor_user_id,
        subject_user_id,
        ip_address: include_ip.then(|| model.ip_address.ip().to_string()),
        metadata_redacted: !redacted_fields.is_empty(),
        redacted_fields,
        metadata,
    }
}

fn scope_condition(scope: &AuditQueryScope) -> Condition {
    match scope {
        AuditQueryScope::All => Condition::all(),
        AuditQueryScope::Platform => {
            Condition::all().add(audit_log::Column::SiteId.is_null())
        }
        AuditQueryScope::Site { site_id } => {
            Condition::all().add(audit_log::Column::SiteId.eq(*site_id))
        }
    }
}

fn object_id_condition(
    column: audit_log::Column,
    event_types: &[&'static str],
    id: i64,
) -> Condition {
    Condition::all()
        .add(audit_log::Column::EventType.is_in(event_types.iter().copied()))
        .add(column.eq(id))
}

fn apply_audit_query(
    mut select: sea_orm::Select<AuditLog>,
    query: &AuditLogQuery,
) -> sea_orm::Select<AuditLog> {
    select = select.filter(scope_condition(&query.scope));

    if let Some(event_type) = &query.event_type {
        select = select.filter(audit_log::Column::EventType.eq(event_type));
    }
    if let Some(prefix) = &query.event_type_prefix {
        select = select.filter(audit_log::Column::EventType.starts_with(prefix));
    }
    if let Some(actor_user_id) = query.actor_user_id {
        select = select.filter(
            Condition::any()
                .add(
                    Condition::all()
                        .add(
                            audit_log::Column::EventType
                                .is_in(ACTOR_USER_ID_EVENTS.iter().copied()),
                        )
                        .add(audit_log::Column::UserId.eq(actor_user_id)),
                )
                .add(
                    Condition::all()
                        .add(
                            audit_log::Column::EventType
                                .is_in(ACTOR_EXTRA_ID1_EVENTS.iter().copied()),
                        )
                        .add(audit_log::Column::ExtraId1.eq(actor_user_id)),
                ),
        );
    }
    if let Some(user_id) = query.user_id {
        select = select.filter(
            Condition::any()
                .add(audit_log::Column::UserId.eq(user_id))
                .add(audit_log::Column::ExtraId1.eq(user_id)),
        );
    }
    if let Some(page_id) = query.page_id {
        select = select.filter(audit_log::Column::PageId.eq(page_id));
    }
    if let Some(file_id) = query.file_id {
        select = select.filter(object_id_condition(
            audit_log::Column::ExtraId1,
            &[
                "file.create",
                "file.edit",
                "file.undelete",
                "file.rollback",
                "import.file",
                "import.file-delete",
            ],
            file_id,
        ));
    }
    if let Some(role_id) = query.role_id {
        select = select.filter(
            Condition::any()
                .add(object_id_condition(
                    audit_log::Column::ExtraId1,
                    &[
                        "role.create",
                        "role.update",
                        "role.delete",
                        "role.reparent",
                        "role.update_permissions",
                    ],
                    role_id,
                ))
                .add(object_id_condition(
                    audit_log::Column::ExtraId2,
                    &["user_role.grant", "user_role.revoke"],
                    role_id,
                )),
        );
    }
    if let Some(member_user_id) = query.member_user_id {
        select = select.filter(
            Condition::all()
                .add(
                    audit_log::Column::EventType
                        .is_in(["site_member.join", "site_member.remove"]),
                )
                .add(audit_log::Column::UserId.eq(member_user_id)),
        );
    }
    if let Some(created_after) = query.created_after {
        select = if query.created_after_inclusive {
            select.filter(audit_log::Column::CreatedAt.gte(created_after))
        } else {
            select.filter(audit_log::Column::CreatedAt.gt(created_after))
        };
    }
    if let Some(created_before) = query.created_before {
        select = if query.created_before_inclusive {
            select.filter(audit_log::Column::CreatedAt.lte(created_before))
        } else {
            select.filter(audit_log::Column::CreatedAt.lt(created_before))
        };
    }
    if let Some(cursor) = query.cursor {
        select = select.filter(audit_log::Column::EventId.lt(cursor));
    }

    select
}

pub async fn list_audit_events(
    ctx: &ServiceContext<'_>,
    query: AuditLogQuery,
) -> Result<AuditLogListView> {
    query.validate()?;
    let access = authorize_audit_scope(ctx, &query.scope, "read audit events").await?;
    let limit = query.limit.unwrap_or(DEFAULT_AUDIT_LIMIT);

    let events = apply_audit_query(AuditLog::find(), &query)
        .order_by_desc(audit_log::Column::EventId)
        .limit(limit)
        .all(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to query audit log", ErrorType::DatabaseQuery))?;

    let next_cursor = if events.len() as u64 == limit {
        events.last().map(|event| event.event_id)
    } else {
        None
    };
    let include_ip = access.includes_ip_address();
    let events = events
        .iter()
        .map(|event| project_audit_event(event, include_ip))
        .collect();

    Ok(AuditLogListView {
        events,
        next_cursor,
    })
}

pub async fn get_audit_event(
    ctx: &ServiceContext<'_>,
    event_id: i64,
) -> Result<AuditEventView> {
    let model = AuditLog::find_by_id(event_id)
        .one(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to query audit event", ErrorType::DatabaseQuery))?
        .ok_or_else(|| {
            bad_request(format!("audit event ID {event_id} does not exist"))
        })?;

    let scope = match model.site_id {
        Some(site_id) => AuditQueryScope::Site { site_id },
        None => AuditQueryScope::Platform,
    };
    let access = authorize_audit_scope(ctx, &scope, "read an audit event").await?;
    Ok(project_audit_event(&model, access.includes_ip_address()))
}

pub fn monitor_view(model: audit_monitor::Model) -> Result<AuditMonitorView> {
    let query = serde_json::from_value(model.query).or_raise(|| {
        Error::new(
            format!(
                "audit monitor {} contains an invalid structured query",
                model.monitor_id,
            ),
            ErrorType::DatabaseQuery,
        )
    })?;

    Ok(AuditMonitorView {
        monitor_id: model.monitor_id,
        site_id: model.site_id,
        name: model.name,
        query,
        created_by: model.created_by,
        created_at: model.created_at,
        updated_at: model.updated_at,
    })
}

async fn get_active_monitor(
    ctx: &ServiceContext<'_>,
    monitor_id: i64,
) -> Result<audit_monitor::Model> {
    AuditMonitor::find_by_id(monitor_id)
        .filter(audit_monitor::Column::DeletedAt.is_null())
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to query audit monitor", ErrorType::DatabaseQuery)
        })?
        .ok_or_else(|| {
            bad_request(format!("audit monitor ID {monitor_id} does not exist")).into()
        })
}

async fn authorize_monitor_scope(
    ctx: &ServiceContext<'_>,
    site_id: Option<i64>,
    action: &str,
) -> Result<AuditReadAccess> {
    let scope = match site_id {
        Some(site_id) => AuditQueryScope::Site { site_id },
        None => AuditQueryScope::Platform,
    };
    authorize_audit_scope(ctx, &scope, action).await
}

pub async fn create_audit_monitor(
    ctx: &ServiceContext<'_>,
    name: String,
    query: AuditLogQuery,
    ip_address: IpAddr,
) -> Result<AuditMonitorView> {
    query.validate()?;
    if name.trim().is_empty() {
        return Err(bad_request("audit monitor name must not be empty").into());
    }
    let access =
        authorize_audit_scope(ctx, &query.scope, "create an audit monitor").await?;
    let actor_user_id = ctx.request().user_id()?;
    let site_id = query.scope.site_id();
    let query_json = serde_json::to_value(&query).or_raise(|| {
        Error::new(
            "failed to encode audit monitor query",
            ErrorType::BadRequest,
        )
    })?;

    let model = audit_monitor::ActiveModel {
        site_id: Set(site_id),
        name: Set(name.clone()),
        query: Set(query_json),
        created_by: Set(actor_user_id),
        ..Default::default()
    }
    .insert(ctx.transaction())
    .await
    .or_raise(|| {
        Error::new("failed to create audit monitor", ErrorType::DatabaseQuery)
    })?;

    AuditService::log(
        ctx,
        ip_address,
        AuditEvent::AuditMonitorCreate {
            user_id: actor_user_id,
            monitor_id: model.monitor_id,
            site_id: model.site_id,
            name: &model.name,
        },
    )
    .await?;

    debug_assert!(matches!(
        access,
        AuditReadAccess::PlatformStaff | AuditReadAccess::SiteAdmin(_)
    ));
    monitor_view(model)
}

/// Executes a saved audit monitor's persisted query directly, returning matching audit log events.
pub async fn run_audit_monitor(
    ctx: &ServiceContext<'_>,
    monitor_id: i64,
    cursor: Option<i64>,
    limit: Option<u64>,
) -> Result<AuditLogListView> {
    let existing = get_active_monitor(ctx, monitor_id).await?;
    authorize_monitor_scope(ctx, existing.site_id, "run an audit monitor").await?;
    let mut query: AuditLogQuery =
        serde_json::from_value(existing.query).or_raise(|| {
            Error::new(
                "failed to deserialize audit monitor query",
                ErrorType::BadRequest,
            )
        })?;
    if let Some(c) = cursor {
        query.cursor = Some(c);
    }
    if let Some(l) = limit {
        query.limit = Some(l);
    }
    list_audit_events(ctx, query).await
}

pub async fn list_audit_monitors(
    ctx: &ServiceContext<'_>,
    scope: AuditQueryScope,
) -> Result<Vec<AuditMonitorView>> {
    authorize_audit_scope(ctx, &scope, "list audit monitors").await?;
    let mut select =
        AuditMonitor::find().filter(audit_monitor::Column::DeletedAt.is_null());
    select = match scope {
        AuditQueryScope::All => select,
        AuditQueryScope::Platform => {
            select.filter(audit_monitor::Column::SiteId.is_null())
        }
        AuditQueryScope::Site { site_id } => {
            select.filter(audit_monitor::Column::SiteId.eq(site_id))
        }
    };

    let models = select
        .order_by_desc(audit_monitor::Column::MonitorId)
        .all(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to list audit monitors", ErrorType::DatabaseQuery)
        })?;

    models.into_iter().map(monitor_view).collect()
}

pub async fn update_audit_monitor(
    ctx: &ServiceContext<'_>,
    monitor_id: i64,
    name: Maybe<String>,
    query: Maybe<AuditLogQuery>,
    ip_address: IpAddr,
) -> Result<AuditMonitorView> {
    let existing = get_active_monitor(ctx, monitor_id).await?;
    authorize_monitor_scope(ctx, existing.site_id, "update an audit monitor").await?;
    let actor_user_id = ctx.request().user_id()?;

    let mut active: audit_monitor::ActiveModel = existing.into();
    if let Maybe::Set(name) = name {
        if name.trim().is_empty() {
            return Err(bad_request("audit monitor name must not be empty").into());
        }
        active.name = Set(name);
    }
    if let Maybe::Set(query) = query {
        query.validate()?;
        authorize_audit_scope(ctx, &query.scope, "update an audit monitor").await?;
        active.site_id = Set(query.scope.site_id());
        active.query = Set(serde_json::to_value(&query).or_raise(|| {
            Error::new(
                "failed to encode audit monitor query",
                ErrorType::BadRequest,
            )
        })?);
    }
    active.updated_at = Set(now());

    let model = active.update(ctx.transaction()).await.or_raise(|| {
        Error::new("failed to update audit monitor", ErrorType::DatabaseQuery)
    })?;

    AuditService::log(
        ctx,
        ip_address,
        AuditEvent::AuditMonitorUpdate {
            user_id: actor_user_id,
            monitor_id: model.monitor_id,
            site_id: model.site_id,
            name: &model.name,
        },
    )
    .await?;

    monitor_view(model)
}

pub async fn delete_audit_monitor(
    ctx: &ServiceContext<'_>,
    monitor_id: i64,
    ip_address: IpAddr,
) -> Result<AuditMonitorView> {
    let existing = get_active_monitor(ctx, monitor_id).await?;
    authorize_monitor_scope(ctx, existing.site_id, "delete an audit monitor").await?;
    let actor_user_id = ctx.request().user_id()?;

    let mut active: audit_monitor::ActiveModel = existing.into();
    active.deleted_at = Set(Some(now()));
    active.updated_at = Set(now());
    let model = active.update(ctx.transaction()).await.or_raise(|| {
        Error::new("failed to delete audit monitor", ErrorType::DatabaseQuery)
    })?;

    AuditService::log(
        ctx,
        ip_address,
        AuditEvent::AuditMonitorDelete {
            user_id: actor_user_id,
            monitor_id: model.monitor_id,
            site_id: model.site_id,
            name: &model.name,
        },
    )
    .await?;

    monitor_view(model)
}

#[cfg(test)]
mod tests;
