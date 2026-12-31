/*
 * tests/integration_c.rs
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

#![recursion_limit = "256"]

#[macro_use]
mod common;

#[path = "integration_c/page_read_batching.rs"]
mod page_read_batching;

#[path = "integration_c/permission.rs"]
mod permission;

#[path = "integration_c/public_cache.rs"]
mod public_cache;

#[path = "integration_c/random_helper.rs"]
mod random_helper;

#[path = "integration_c/rated_pages.rs"]
mod rated_pages;

#[path = "integration_c/reading_lists.rs"]
mod reading_lists;

#[path = "integration_c/registration_challenge.rs"]
mod registration_challenge;

#[path = "integration_c/render_ahead.rs"]
mod render_ahead;

#[path = "integration_c/report.rs"]
mod report;

#[path = "integration_c/rerender_cascade.rs"]
mod rerender_cascade;

#[path = "integration_c/restricted_page_discovery.rs"]
mod restricted_page_discovery;

#[path = "integration_c/role.rs"]
mod role;

#[path = "integration_c/role_create_delete_race.rs"]
mod role_create_delete_race;

#[path = "integration_c/role_permission_concurrency.rs"]
mod role_permission_concurrency;

#[path = "integration_c/role_regrant.rs"]
mod role_regrant;

#[path = "integration_c/rpc_boundary.rs"]
mod rpc_boundary;

#[path = "integration_c/scp744_render.rs"]
mod scp744_render;

#[path = "integration_c/search.rs"]
mod search;

#[path = "integration_c/session_concurrency.rs"]
mod session_concurrency;

#[path = "integration_c/session_token_logging.rs"]
mod session_token_logging;

#[path = "integration_c/shared_ip_registration_race.rs"]
mod shared_ip_registration_race;

#[path = "integration_c/site.rs"]
mod site;

#[path = "integration_c/site_backup.rs"]
mod site_backup;

#[path = "integration_c/site_ban.rs"]
mod site_ban;

#[path = "integration_c/site_block.rs"]
mod site_block;

#[path = "integration_c/site_clone.rs"]
mod site_clone;

#[path = "integration_c/site_deletion.rs"]
mod site_deletion;

#[path = "integration_c/site_settings_transfer.rs"]
mod site_settings_transfer;

#[path = "integration_c/slug_rule.rs"]
mod slug_rule;

#[path = "integration_c/snapshot_viewer_gate.rs"]
mod snapshot_viewer_gate;

#[path = "integration_c/template.rs"]
mod template;

#[path = "integration_c/text.rs"]
mod text;

#[path = "integration_c/text_block_rerender_race.rs"]
mod text_block_rerender_race;

#[path = "integration_c/text_prune.rs"]
mod text_prune;

#[path = "integration_c/tiered_moderation.rs"]
mod tiered_moderation;

#[path = "integration_c/user.rs"]
mod user;

#[path = "integration_c/user_bot.rs"]
mod user_bot;

#[path = "integration_c/user_delete_sessions.rs"]
mod user_delete_sessions;

#[path = "integration_c/user_uniqueness_races.rs"]
mod user_uniqueness_races;

#[path = "integration_c/vandalism_scoring.rs"]
mod vandalism_scoring;

#[path = "integration_c/vote.rs"]
mod vote;

#[path = "integration_c/vote_authorization.rs"]
mod vote_authorization;

#[path = "integration_c/vote_concurrency.rs"]
mod vote_concurrency;

#[path = "integration_c/wave11_embedded_cache.rs"]
mod wave11_embedded_cache;

#[path = "integration_c/wave1fix2.rs"]
mod wave1fix2;

#[path = "integration_c/wave1fix3.rs"]
mod wave1fix3;

#[path = "integration_c/wave1fix5.rs"]
mod wave1fix5;

#[path = "integration_c/wikidot_claim.rs"]
mod wikidot_claim;

#[path = "integration_c/wikidot_syntax_renderer.rs"]
mod wikidot_syntax_renderer;

#[path = "integration_c/wikigrep_autocomplete.rs"]
mod wikigrep_autocomplete;
