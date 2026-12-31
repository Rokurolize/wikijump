/*
 * tests/page_endpoints/site_administration.rs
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

use super::rpc::{Case, Rpc};
use deepwell_core::error::ErrorType;
use serde_json::json;

#[tokio::test]
async fn category_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "category_get",
        params: json!({"site": 1, "category": 1}),
        returns: json!({
            "autonumber_enabled": false, "autonumber_next": 1, "category_id": 1,
            "created_at": "1970-01-01T00:00:00Z", "site_id": 1,
        }),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "category_get_all",
        params: json!({"site": 1}),
        returns: json!([{"autonumber_enabled": false, "category_id": 1, "site_id": 1}]),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "category_get_all_active",
        params: json!({"site": 1}),
        returns: json!([{"autonumber_enabled": false, "category_id": 1, "site_id": 1}]),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn category_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "category_set_redirect_policy",
        params: json!({
            "site_id": 1, "category": 1,
            "policy": {
                "policy": "allow_all", "redirect_allowed_role_ids": [1],
                "offsite_redirect_allowed_role_ids": [1],
                "require_redirect_confirmation": true,
            },
        }),
        permissions: &[("site", "edit")],
        returns: json!({
            "category_id": 1, "offsite_redirect_allowed_role_ids": [1],
            "redirect_allowed_role_ids": [1], "redirect_policy": "allow_all",
            "require_redirect_confirmation": true,
        }),
        changes: &["update page_category"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "category_update",
        params: json!({
            "site": 1, "category": 1, "user_id": 42, "expected_settings_revision": 1,
            "top_bar_page": "top-bar-page", "side_bar_page": "side-bar-page",
            "template_page_id": null, "license": "cc-by-sa-4.0",
            "license_other": "license-other", "rating_enabled": true,
            "rating_permission": "registered", "rating_visibility": "visible",
            "rating_type": "plus", "rating_hide_duration_seconds": 1,
            "hide_score_before_vote": true, "self_vote_blocked_values": [1],
            "per_page_discussion": true, "theme": {"type": "inherit"},
            "autonumber_enabled": true, "is_theme_category": true,
            "pull_requests_enabled": true, "ip_address": "127.0.0.1",
        }),
        permissions: &[("site", "edit")],
        returns: json!({
            "license": "cc-by-sa-4.0", "rating_permission": "registered",
            "rating_type": "plus", "rating_visibility": "visible",
            "side_bar_page": "side-bar-page",
        }),
        changes: &["insert audit_log", "update page_category"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn category_refusals() {
    let rpc = Rpc::new().await;
    rpc.check_refusal(
        Case {
            method: "category_update",
            params: json!({
                "site": 1, "category": 1, "user_id": 42,
                "expected_settings_revision": 1, "top_bar_page": "top-bar-page",
                "side_bar_page": "side-bar-page", "template_page_id": null,
                "license": "cc-by-sa-4.0", "license_other": "license-other",
                "rating_enabled": true, "rating_permission": "registered",
                "rating_visibility": "visible", "rating_type": "plus",
                "rating_hide_duration_seconds": 1, "hide_score_before_vote": true,
                "self_vote_blocked_values": [1], "per_page_discussion": true,
                "theme": {"type": "inherit"}, "autonumber_enabled": true,
                "is_theme_category": true, "pull_requests_enabled": true,
                "ip_address": "127.0.0.1",
            }),
            anonymous: true,
            ..Case::default()
        },
        ErrorType::NotAuthenticated,
    )
    .await;
    rpc.check_refusal(
        Case {
            method: "category_set_redirect_policy",
            params: json!({
                "site_id": 1, "category": 1,
                "policy": {
                    "policy": "allow_all", "redirect_allowed_role_ids": [1],
                    "offsite_redirect_allowed_role_ids": [1],
                    "require_redirect_confirmation": true,
                },
            }),
            anonymous: true,
            ..Case::default()
        },
        ErrorType::NotAuthenticated,
    )
    .await;
    rpc.check_refusal(
        Case {
            method: "category_update",
            params: json!({
                "site": "sample", "category": 1, "user_id": 42,
                "expected_settings_revision": 1, "top_bar_page": "top-bar-page",
                "side_bar_page": "side-bar-page", "template_page_id": null,
                "license": "cc-by-sa-4.0", "license_other": "license-other",
                "rating_enabled": true, "rating_permission": "registered",
                "rating_visibility": "visible", "rating_type": "plus",
                "rating_hide_duration_seconds": 1, "hide_score_before_vote": true,
                "self_vote_blocked_values": [1], "per_page_discussion": true,
                "theme": {"type": "inherit"}, "autonumber_enabled": true,
                "is_theme_category": true, "pull_requests_enabled": true,
                "ip_address": "127.0.0.1",
            }),
            ..Case::default()
        },
        ErrorType::BadRequest,
    )
    .await;
}

#[tokio::test]
async fn category_policy_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "category_policy_get",
        params: json!({"site_id": 1, "category_slug": "category-slug"}),
        returns: json!({
            "category_slug": "category-slug", "require_template_for_creation": false,
            "site_id": 1,
            "template_link": {
                "canonical_path": "templates/category-slug",
                "category_slug": "category-slug",
                "legacy_slug": "category-slug:_template",
            },
            "template_schema": {
                "category_slug": "category-slug",
                "fields": [
                    {"field_type": "text", "label": "Title", "name": "title"},
                    {"field_type": "wikitext", "label": "Content", "name": "content"},
                    {"field_type": "tags", "label": "Tags", "name": "tags"},
                ],
                "is_generated_default": true,
            },
        }),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "category_policy_list",
        params: json!({"site_id": 1}),
        returns: json!([
            {
                "category_slug": "sample", "site_id": 1,
                "template_schema": {
                    "category_slug": "sample",
                    "fields": [
                        {"field_type": "text", "label": "Title", "name": "title"},
                        {
                            "field_type": "wikitext", "label": "Content",
                            "name": "content",
                        },
                        {"field_type": "tags", "label": "Tags", "name": "tags"},
                    ],
                    "is_generated_default": true,
                },
            },
        ]),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "category_policy_check_creation",
        params: json!({"site_id": 1, "category_slug": "category-slug"}),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn category_policy_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "category_policy_upsert",
        params: json!({
            "site_id": 1, "category_slug": "category-slug",
            "settings_overrides": {"key": {}},
            "content_policy": {
                "allowed_modules": ["allowed-module"],
                "disallowed_modules": ["disallowed-module"],
                "required_tags": ["required-tag"],
                "disallowed_tags": ["disallowed-tag"], "max_wikitext_bytes": 1,
                "allow_html_blocks": true,
            },
            "template_schema": null, "require_template_for_creation": true,
        }),
        permissions: &[("site", "edit")],
        returns: json!({
            "category_slug": "sample",
            "content_policy": {
                "allow_html_blocks": true, "allowed_modules": ["allowed-module"],
                "disallowed_modules": ["disallowed-module"],
            },
            "require_template_for_creation": true, "site_id": 1,
            "template_schema": {
                "category_slug": "sample",
                "fields": [
                    {"field_type": "text", "label": "Title", "name": "title"},
                    {"field_type": "wikitext", "label": "Content", "name": "content"},
                    {"field_type": "tags", "label": "Tags", "name": "tags"},
                ],
                "is_generated_default": true,
            },
        }),
        changes: &["update category_policy"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_family_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_family_get",
        params: json!({"site_family_id": 1}),
        returns: json!({
            "family": {
                "created_at": "1970-01-01T00:00:00Z", "description": "sample",
                "site_family_id": 1,
            },
            "members": [{"role": "main", "site_family_id": 1, "site_family_member_id": 1}],
        }),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_family_get_for_site",
        params: json!({"site_id": 1}),
        returns: json!({
            "family": {
                "created_at": "1970-01-01T00:00:00Z", "description": "sample",
                "site_family_id": 1,
            },
            "members": [{"role": "main", "site_family_id": 1, "site_family_member_id": 1}],
        }),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_family_find_site_by_role",
        params: json!({"site_family_id": 1, "role": "main"}),
        returns: json!({
            "created_at": "1970-01-01T00:00:00Z", "role": "main", "site_family_id": 1,
            "site_family_member_id": 1, "site_id": 1,
        }),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_family_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_family_create",
        params: json!({
            "slug": "sample", "name": "name", "description": "description",
            "mirror_staff_roles": true, "mirror_page_permissions": true,
            "mirror_categories": true,
        }),
        tables: &[("site_family", json!([]))],
        staff: true,
        returns: json!({
            "description": "description", "mirror_categories": true,
            "mirror_page_permissions": true, "name": "name", "slug": "sample",
        }),
        changes: &["insert site_family"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_family_update",
        params: json!({
            "site_family_id": 1, "name": "name", "description": "description",
            "mirror_staff_roles": true, "mirror_page_permissions": true,
            "mirror_categories": true,
        }),
        staff: true,
        returns: json!({
            "description": "description", "mirror_categories": true,
            "mirror_page_permissions": true, "mirror_staff_roles": true, "name": "name",
        }),
        changes: &["update site_family"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_family_delete",
        params: json!({"site_family_id": 1}),
        staff: true,
        changes: &["delete site_family"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_family_add_member",
        params: json!({"site_family_id": 1, "site_id": 1, "role": "main", "role_label": "role-label"}),
        tables: &[
            ("site_family_member", json!([])),
        ],
        staff: true,
        returns: json!({
            "role": "main", "role_label": "role-label", "site_family_id": 1,
            "site_family_member_id": 1, "site_id": 1,
        }),
        changes: &["insert site_family_member"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_family_update_member_role",
        params: json!({"site_family_id": 1, "site_id": 1, "role": "main", "role_label": "role-label"}),
        staff: true,
        returns: json!({
            "role": "main", "role_label": "role-label", "site_family_id": 1,
            "site_family_member_id": 1, "site_id": 1,
        }),
        changes: &["update site_family_member"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_family_remove_member",
        params: json!({"site_family_id": 1, "site_id": 1}),
        staff: true,
        changes: &["delete site_family_member"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_alias_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_alias_list",
        params: json!({"target_site_id": 1}),
        returns: json!([{"alias_slug": "sample", "site_alias_id": 1, "target_site_id": 1}]),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_alias_resolve",
        params: json!({"alias_slug": "alias-slug"}),
        returns: json!({
            "alias_slug": "alias-slug", "redirect_path": "/sample", "site_alias_id": 1,
            "target_site_id": 1, "target_site_name": "sample",
        }),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_alias_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_alias_create",
        params: json!({
            "alias_slug": "alias-slug", "target_site_id": 1, "created_by_id": -1,
            "note": "note",
        }),
        tables: &[("site", json!([{}])), ("site_alias", json!([]))],
        staff: true,
        returns: json!({
            "alias_slug": "alias-slug", "created_by_id": -1, "note": "note",
            "site_alias_id": 1, "target_site_id": 1,
        }),
        changes: &["insert site_alias"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_alias_delete",
        params: json!({"site_alias_id": 1}),
        staff: true,
        changes: &["delete site_alias"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_creation_invite_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_creation_policy_get",
        returns: json!({"invite_only": false}),
        ignores_input: true,
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_creation_invite_list",
        staff: true,
        returns: json!([{"created_at": "1970-01-01T00:00:00Z", "created_by": 1, "invite_id": 1}]),
        ignores_input: true,
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_creation_invite_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_creation_policy_set",
        params: json!({"invite_only": true}),
        staff: true,
        returns: json!({"invite_only": true}),
        changes: &["insert platform_setting"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_creation_invite_issue",
        params: json!({
            "intended_for_user_id": 1, "note": "note", "ttl_seconds": 1,
            "actor_user_id": 1, "ip_address": "127.0.0.1",
        }),
        staff: true,
        returns: json!({"intended_for_user_id": 1, "invite_id": 1, "note": "note"}),
        changes: &["insert site_creation_invite", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_creation_invite_revoke",
        params: json!({"invite_id": 1, "actor_user_id": 1, "ip_address": "127.0.0.1"}),
        staff: true,
        returns: json!({
            "created_at": "1970-01-01T00:00:00Z", "created_by": 1, "invite_id": 1,
            "revoked_by": -1, "token_prefix": "sample",
        }),
        changes: &["update site_creation_invite", "insert audit_log"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_username_rule_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_username_rule_list",
        params: json!({"site_id": 1}),
        permissions: &[("site", "edit")],
        returns: json!([{"case_sensitive": false, "rule_id": 1, "site_id": 1}]),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn site_username_rule_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_username_rule_create",
        params: json!({
            "site_id": 1, "match_kind": "regex", "pattern": "pattern",
            "case_sensitive": true, "reason": "Because", "ip_address": "127.0.0.1",
        }),
        permissions: &[("site", "edit")],
        returns: json!({
            "case_sensitive": true, "match_kind": "regex", "pattern": "pattern",
            "reason": "Because", "rule_id": 1,
        }),
        changes: &["insert site_username_rule", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "site_username_rule_delete",
        params: json!({"site_id": 1, "rule_id": 1, "ip_address": "127.0.0.1"}),
        permissions: &[("site", "edit")],
        returns: json!(true),
        changes: &["update site_username_rule", "insert audit_log"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn slug_rule_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "slug_rule_list",
        params: json!({"site_id": 1}),
        permissions: &[("site", "edit")],
        returns: json!({"rules": [{"kind": "blacklist", "site_id": 1, "slug_rule_id": 1}]}),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn slug_rule_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "slug_rule_create",
        params: json!({
            "site_id": 1, "kind": "blacklist", "pattern": "pattern", "note": "note",
            "ip_address": "127.0.0.1",
        }),
        tables: &[("slug_rule", json!([]))],
        permissions: &[("site", "edit")],
        returns: json!({
            "kind": "blacklist", "note": "note", "pattern": "pattern", "site_id": 1,
            "slug_rule_id": 1,
        }),
        changes: &["insert slug_rule", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slug_rule_delete",
        params: json!({"slug_rule_id": 1, "ip_address": "127.0.0.1"}),
        permissions: &[("site", "edit")],
        returns: json!({
            "created_at": "1970-01-01T00:00:00Z", "created_by": 1, "kind": "blacklist",
            "site_id": 1, "slug_rule_id": 1,
        }),
        changes: &["update slug_rule", "insert audit_log"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slug_rule_create",
        params: json!({
            "site_id": 1, "kind": "blacklist", "pattern": "pattern", "note": "note",
            "ip_address": "127.0.0.1",
        }),
        tables: &[("slug_rule", json!([]))],
        staff: true,
        returns: json!({
            "kind": "blacklist", "note": "note", "pattern": "pattern", "site_id": 1,
            "slug_rule_id": 1,
        }),
        changes: &["insert slug_rule", "insert audit_log"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn slug_quarantine_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "slug_confusable_check",
        params: json!({"entity_type": "site", "slug": "sample", "site_id": 1, "exclude_entity_id": 1}),
        returns: json!({
            "mixed_script_suspicious": false, "requires_quarantine": false,
            "skeleton": "sample", "slug": "sample",
            "whole_script_ascii_confusable": false,
        }),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slug_quarantine_list",
        params: json!({"entity_type": "site", "site_id": 1}),
        staff: true,
        returns: json!([{"entity_id": 1, "entity_type": "site", "status": "pending"}]),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slug_confusable_check",
        params: json!({
            "entity_type": "page", "slug": "sample", "site_id": null,
            "exclude_entity_id": 1,
        }),
        returns: json!({
            "mixed_script_suspicious": false, "requires_quarantine": false,
            "skeleton": "sample", "slug": "sample",
            "whole_script_ascii_confusable": false,
        }),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slug_quarantine_list",
        params: json!({"entity_type": "page", "site_id": 1}),
        permissions: &[("page", "bypass-lock")],
        returns: json!([{"entity_id": 1, "entity_type": "page", "status": "pending"}]),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn slug_quarantine_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "slug_quarantine_approve",
        params: json!({"quarantine_id": 1, "review_notes": "review-notes"}),
        staff: true,
        returns: json!({
            "entity_id": 1, "entity_type": "site", "quarantine_id": 1,
            "review_notes": "review-notes", "status": "approved",
        }),
        changes: &["update slug_quarantine"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slug_quarantine_reject",
        params: json!({"quarantine_id": 1, "review_notes": "review-notes"}),
        staff: true,
        returns: json!({
            "entity_id": 1, "entity_type": "site", "quarantine_id": 1,
            "review_notes": "review-notes", "status": "rejected",
        }),
        changes: &["update slug_quarantine"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slug_quarantine_approve",
        params: json!({"quarantine_id": 1, "review_notes": "review-notes"}),
        tables: &[(
            "slug_quarantine",
            json!([{"entity_type": "page", "site_id": 1}]),
        )],
        permissions: &[("page", "bypass-lock")],
        returns: json!({
            "entity_id": 1, "entity_type": "page", "quarantine_id": 1,
            "review_notes": "review-notes", "status": "approved",
        }),
        changes: &["update slug_quarantine"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn slug_quarantine_refusals() {
    let rpc = Rpc::new().await;
    rpc.check_refusal(
        Case {
            method: "slug_quarantine_approve",
            params: json!({"quarantine_id": 1, "review_notes": "review-notes"}),
            tables: &[(
                "slug_quarantine",
                json!([{"entity_type": "page", "site_id": null}]),
            )],
            ..Case::default()
        },
        ErrorType::BadRequest,
    )
    .await;
}

#[tokio::test]
async fn slot_range_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "slot_range_list",
        params: json!({"site_id": 1, "only_enabled": true}),
        returns: json!({"ranges": [{"enabled": true, "site_id": 1, "slot_range_id": 1}]}),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slot_range_pick_random",
        params: json!({"site_id": 1, "slot_range_id": 1}),
        tables: &[(
            "site_slot_range",
            json!([{"enabled": true, "start_number": 2, "end_number": 2}]),
        )],
        returns: json!({
            "number": 2, "range_name": "sample", "remaining_slots": 1,
            "slot_range_id": 1, "slug": "sample:sample2sample",
        }),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn slot_range_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "slot_range_create",
        params: json!({
            "site_id": 1, "name": "name", "category_slug": "category-slug",
            "slug_prefix": "slug-prefix", "slug_suffix": "slug-suffix",
            "start_number": 1, "end_number": 1, "zero_pad_width": 1, "enabled": true,
        }),
        permissions: &[("site", "edit")],
        returns: json!({
            "category_slug": "category-slug", "enabled": true, "name": "name",
            "slug_prefix": "slug-prefix", "slug_suffix": "slug-suffix",
        }),
        changes: &["insert site_slot_range"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slot_range_update",
        params: json!({
            "slot_range_id": 1, "name": "name", "category_slug": "category-slug",
            "slug_prefix": "slug-prefix", "slug_suffix": "slug-suffix",
            "start_number": 1, "end_number": 1, "zero_pad_width": 1, "enabled": true,
        }),
        permissions: &[("site", "edit")],
        returns: json!({
            "category_slug": "category-slug", "enabled": true, "name": "name",
            "slug_prefix": "slug-prefix", "slug_suffix": "slug-suffix",
        }),
        changes: &["update site_slot_range"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slot_range_delete",
        params: json!({"slot_range_id": 1}),
        permissions: &[("site", "edit")],
        returns: json!({"deleted": true}),
        changes: &["delete site_slot_range"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slot_range_create_page",
        params: json!({
            "site_id": 1, "slot_range_id": 1, "wikitext": "Hello **world**",
            "title": "Title", "alt_title": "alt-title",
            "secondary_title": "secondary-title", "tags": [], "layout": "wikidot",
            "revision_comments": "revision-comments", "user_id": 42,
            "bypass_filter": true, "confirm_redirect": true, "ip_address": "127.0.0.1",
        }),
        tables: &[(
            "site_slot_range",
            json!([{"enabled": true, "start_number": 2, "end_number": 2}]),
        )],
        answers: &[("\"page\".\"slug\" =", json!([]))],
        permissions: &[("page", "create"), ("filter", "bypass")],
        returns: json!({
            "content_flags": [], "page_id": 10, "revision_id": 20, "site_id": 1,
            "slug": "sample:sample2sample",
        }),
        changes: &[
            "insert page",
            "delete text_block",
            "delete text_block",
            "delete forum_thread_backlink",
            "insert text",
            "insert page_revision",
            "update page",
            "insert audit_log",
            "insert vandalism_score",
            "delete text_block",
            "delete text_block",
            "delete forum_thread_backlink",
            "insert text",
            "update page_revision",
        ],
        optional: &["FROM \"site\""],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slot_range_create",
        params: json!({
            "site_id": 1, "name": "name", "category_slug": "category-slug",
            "slug_prefix": "slug-prefix", "slug_suffix": "slug-suffix",
            "start_number": 1, "end_number": 1, "zero_pad_width": 1, "enabled": true,
        }),
        staff: true,
        returns: json!({
            "category_slug": "category-slug", "enabled": true, "name": "name",
            "slug_prefix": "slug-prefix", "slug_suffix": "slug-suffix",
        }),
        changes: &["insert site_slot_range"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "slot_range_create_page",
        params: json!({
            "site_id": 1, "slot_range_id": 1, "wikitext": "Hello **world**",
            "title": "Title", "alt_title": "alt-title",
            "secondary_title": "secondary-title", "tags": [], "layout": "wikidot",
            "revision_comments": "revision-comments", "user_id": 42,
            "bypass_filter": false, "confirm_redirect": true, "ip_address": "127.0.0.1",
        }),
        tables: &[(
            "site_slot_range",
            json!([
                {
                    "enabled": true, "start_number": 2, "end_number": 2,
                    "category_slug": "_admin",
                },
            ]),
        )],
        answers: &[("\"page\".\"slug\" =", json!([]))],
        permissions: &[("page", "create"), ("site", "edit")],
        returns: json!({
            "content_flags": [], "page_id": 10, "revision_id": 20, "site_id": 1,
            "slug": "_admin:sample2sample",
        }),
        changes: &[
            "insert page",
            "delete text_block",
            "delete text_block",
            "delete forum_thread_backlink",
            "insert text",
            "insert page_revision",
            "update page",
            "insert audit_log",
            "insert vandalism_score",
            "delete text_block",
            "delete text_block",
            "delete forum_thread_backlink",
            "insert text",
            "update page_revision",
        ],
        optional: &["FROM \"site\""],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn slot_range_refusals() {
    let rpc = Rpc::new().await;
    rpc.check_refusal(
        Case {
            method: "slot_range_create_page",
            params: json!({
                "site_id": 1, "slot_range_id": 1, "wikitext": "Hello **world**",
                "title": "Title", "alt_title": "alt-title",
                "secondary_title": "secondary-title", "tags": [], "layout": "wikidot",
                "revision_comments": "revision-comments", "user_id": 43,
                "bypass_filter": true, "confirm_redirect": true,
                "ip_address": "127.0.0.1",
            }),
            tables: &[(
                "site_slot_range",
                json!([{"enabled": true, "start_number": 2, "end_number": 2}]),
            )],
            answers: &[("\"page\".\"slug\" =", json!([]))],
            ..Case::default()
        },
        ErrorType::PermissionDenied,
    )
    .await;
}

#[tokio::test]
async fn domain_queries() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "site_domain",
        params: json!([1]),
        returns: json!("sample.wikijump.com"),
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "custom_domain_list",
        params: json!({"site_id": 1}),
        returns: json!([{"created_at": "1970-01-01T00:00:00Z", "domain": "sample", "site_id": 1}]),
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn domain_changes() {
    let rpc = Rpc::new().await;
    rpc.check(Case {
        method: "custom_domain_create",
        params: json!({"domain": "example.com", "site_id": 1, "www_redirect": true}),
        tables: &[("site_domain", json!([]))],
        permissions: &[("site", "edit")],
        changes: &["insert site_domain"],
        ..Case::default()
    })
    .await;
    rpc.check(Case {
        method: "custom_domain_remove",
        params: json!(["value"]),
        permissions: &[("site", "edit")],
        changes: &["delete site_domain"],
        ..Case::default()
    })
    .await;
}

#[tokio::test]
async fn domain_refusals() {
    let rpc = Rpc::new().await;
    rpc.check_refusal(
        Case {
            method: "custom_domain_remove",
            params: json!(["value"]),
            tables: &[("site", json!([]))],
            ..Case::default()
        },
        ErrorType::CustomDomainNotFound,
    )
    .await;
}
