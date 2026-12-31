/*
 * tests/integration_b.rs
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

#[path = "integration_b/list_pages_random.rs"]
mod list_pages_random;

#[path = "integration_b/listpages_permission_batch.rs"]
mod listpages_permission_batch;

#[path = "integration_b/listpages_permission_scaling.rs"]
mod listpages_permission_scaling;

#[path = "integration_b/locale.rs"]
mod locale;

#[path = "integration_b/logged_out_module.rs"]
mod logged_out_module;

#[path = "integration_b/mass_rename.rs"]
mod mass_rename;

#[path = "integration_b/media.rs"]
mod media;

#[path = "integration_b/members_freshness.rs"]
mod members_freshness;

#[path = "integration_b/membership_email_invitation_block.rs"]
mod membership_email_invitation_block;

#[path = "integration_b/message.rs"]
mod message;

#[path = "integration_b/message_block_override.rs"]
mod message_block_override;

#[path = "integration_b/message_compose.rs"]
mod message_compose;

#[path = "integration_b/message_filters.rs"]
mod message_filters;

#[path = "integration_b/mirror_file_reconcile.rs"]
mod mirror_file_reconcile;

#[path = "integration_b/mirror_reconcile.rs"]
mod mirror_reconcile;

#[path = "integration_b/mirror_scope.rs"]
mod mirror_scope;

#[path = "integration_b/misc.rs"]
mod misc;

#[path = "integration_b/mutation_authorization.rs"]
mod mutation_authorization;

#[path = "integration_b/page_discussion.rs"]
mod page_discussion;

#[path = "integration_b/page_edit_concurrency.rs"]
mod page_edit_concurrency;

#[path = "integration_b/page_edit_denied_audit.rs"]
mod page_edit_denied_audit;

#[path = "integration_b/page_edit_lock.rs"]
mod page_edit_lock;

#[path = "integration_b/page_edit_lock_api.rs"]
mod page_edit_lock_api;

#[path = "integration_b/page_edit_lock_writers.rs"]
mod page_edit_lock_writers;

#[path = "integration_b/page_get_direct_privacy.rs"]
mod page_get_direct_privacy;

#[path = "integration_b/page_get_privacy.rs"]
mod page_get_privacy;

#[path = "integration_b/page_get_session_token.rs"]
mod page_get_session_token;

#[path = "integration_b/page_hold.rs"]
mod page_hold;

#[path = "integration_b/page_license.rs"]
mod page_license;

#[path = "integration_b/page_lifecycle_identity.rs"]
mod page_lifecycle_identity;

#[path = "integration_b/page_lock.rs"]
mod page_lock;

#[path = "integration_b/page_lock_create_concurrency.rs"]
mod page_lock_create_concurrency;

#[path = "integration_b/page_lock_enforcement.rs"]
mod page_lock_enforcement;

#[path = "integration_b/page_lock_release.rs"]
mod page_lock_release;

#[path = "integration_b/page_lock_seeded_system.rs"]
mod page_lock_seeded_system;

#[path = "integration_b/page_lock_whitelist.rs"]
mod page_lock_whitelist;

#[path = "integration_b/page_meta_tag.rs"]
mod page_meta_tag;

#[path = "integration_b/page_milestones.rs"]
mod page_milestones;

#[path = "integration_b/page_restriction.rs"]
mod page_restriction;

#[path = "integration_b/page_slug_url.rs"]
mod page_slug_url;

#[path = "integration_b/page_template_assignment.rs"]
mod page_template_assignment;

#[path = "integration_b/page_write_batching.rs"]
mod page_write_batching;

#[path = "integration_b/parent.rs"]
mod parent;

#[path = "integration_b/parent_cycle_race.rs"]
mod parent_cycle_race;

#[path = "integration_b/passcode_registration.rs"]
mod passcode_registration;

#[path = "integration_b/password_change_race.rs"]
mod password_change_race;
