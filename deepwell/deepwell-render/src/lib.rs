/*
 * deepwell-render/src/lib.rs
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

#[macro_use]
extern crate serde;
#[macro_use]
extern crate str_macro;

pub mod accessibility;
pub mod backend_date;
pub mod block_alignment;
pub mod compat;
pub mod component_usage;
pub mod cross_origin_images;
pub mod diagnostics;
pub mod dynamic_font;
pub mod explicit_syntax;
pub mod forum_reverse_renderer;
pub mod ftml_apm;
pub mod ftml_ast_testing;
pub mod ftml_css;
pub mod ftml_remote_handle;
pub mod html_hygiene;
pub mod html_text;
pub mod include_attachment_owners;
pub mod include_mode;
pub mod incremental_parser;
pub mod link_policy;
pub mod list_pages;
pub mod literal_regions;
pub mod markdown_renderer;
pub mod module_arguments;
pub mod percent_encoding;
pub mod regex_catalog;
pub mod render_budget;
pub mod render_substitutions;
pub mod rich_preview_image;
pub mod rufoundation_compat;
pub mod scan_work;
pub mod scss;
pub mod semantic_buttons;
pub mod source_map;
pub mod unicode_identifiers;
pub mod user_vote;
pub mod uwuify;
pub mod whitespace_renderer;
pub mod wikidot_user_resources;
