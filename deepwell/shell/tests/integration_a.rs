/*
 * tests/integration_a.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you are redistribute it and/or modify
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

#[macro_use]
mod common;

#[path = "integration_a/admin_reserved_gate.rs"]
mod admin_reserved_gate;

#[path = "integration_a/ancestor_gate6.rs"]
mod ancestor_gate6;

#[path = "integration_a/audit_read.rs"]
mod audit_read;

#[path = "integration_a/auth.rs"]
mod auth;

#[path = "integration_a/authoring_boundaries.rs"]
mod authoring_boundaries;

#[path = "integration_a/authorization_token.rs"]
mod authorization_token;

#[path = "integration_a/ban_search.rs"]
mod ban_search;

#[path = "integration_a/basic_error.rs"]
mod basic_error;

#[path = "integration_a/blob.rs"]
mod blob;

#[path = "integration_a/caddy_version.rs"]
mod caddy_version;

#[path = "integration_a/cold_article_view_fast_path.rs"]
mod cold_article_view_fast_path;

#[path = "integration_a/contact.rs"]
mod contact;

#[path = "integration_a/content_warning.rs"]
mod content_warning;

#[path = "integration_a/corpus_finalizer.rs"]
mod corpus_finalizer;

#[path = "integration_a/cross_site_include_blocking.rs"]
mod cross_site_include_blocking;

#[path = "integration_a/css_conditional_module.rs"]
mod css_conditional_module;

#[path = "integration_a/cycle3_f3_admin_slug.rs"]
mod cycle3_f3_admin_slug;

#[path = "integration_a/cycle3_f3_attribution.rs"]
mod cycle3_f3_attribution;

#[path = "integration_a/cycle3_f3_tombstone_parents.rs"]
mod cycle3_f3_tombstone_parents;

#[path = "integration_a/deleted_identity_lists.rs"]
mod deleted_identity_lists;

#[path = "integration_a/desktop_notifications.rs"]
mod desktop_notifications;

#[path = "integration_a/discovery_privacy.rs"]
mod discovery_privacy;

#[path = "integration_a/discussion_import.rs"]
mod discussion_import;

#[path = "integration_a/email.rs"]
mod email;

#[path = "integration_a/email_token.rs"]
mod email_token;

#[path = "integration_a/file_active_unique.rs"]
mod file_active_unique;

#[path = "integration_a/file_deleted_visibility.rs"]
mod file_deleted_visibility;

#[path = "integration_a/file_edit_concurrency.rs"]
mod file_edit_concurrency;

#[path = "integration_a/file_list_content_type.rs"]
mod file_list_content_type;

#[path = "integration_a/file_mirror_parity.rs"]
mod file_mirror_parity;

#[path = "integration_a/file_move_revision_race.rs"]
mod file_move_revision_race;

#[path = "integration_a/file_mutation_ownership.rs"]
mod file_mutation_ownership;

#[path = "integration_a/file_revision_unique.rs"]
mod file_revision_unique;

#[path = "integration_a/filter.rs"]
mod filter;

#[path = "integration_a/forum_api.rs"]
mod forum_api;

#[path = "integration_a/forum_batching.rs"]
mod forum_batching;

#[path = "integration_a/forum_off_switch.rs"]
mod forum_off_switch;

#[path = "integration_a/forum_post_source.rs"]
mod forum_post_source;

#[path = "integration_a/forum_signatures_switch.rs"]
mod forum_signatures_switch;

#[path = "integration_a/forum_tier_lock.rs"]
mod forum_tier_lock;

#[path = "integration_a/import.rs"]
mod import;

#[path = "integration_a/include_depth_bound.rs"]
mod include_depth_bound;

#[path = "integration_a/include_expansion_ceiling.rs"]
mod include_expansion_ceiling;

#[path = "integration_a/include_self_revision.rs"]
mod include_self_revision;

#[path = "integration_a/issuance_caps.rs"]
mod issuance_caps;

#[path = "integration_a/issuance_caps_config.rs"]
mod issuance_caps_config;

#[path = "integration_a/job_queue.rs"]
mod job_queue;

#[path = "integration_a/link.rs"]
mod link;

#[path = "integration_a/link_view_privacy.rs"]
mod link_view_privacy;

#[path = "integration_a/list_pages.rs"]
mod list_pages;

#[path = "integration_a/notification_batching.rs"]
mod notification_batching;
