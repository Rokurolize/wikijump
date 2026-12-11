/*
 * endpoints/mod.rs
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
mod macros;

mod prelude {
    pub use crate::error::prelude::*;
    pub use crate::services::{
        AliasService, BlobService, CaddyService, CategoryService, DomainService,
        FileRevisionService, FileService, LinkService, MessageService, MfaService,
        PageEditLockService, PageLockService, PageRevisionService, PageService,
        ParentService, RelationService, RenderService, ScoreService, ServiceContext,
        SessionService, SettingsService, SiteService, TextBlockService, TextService,
        UserService, ViewService, VoteService,
    };
    pub use jsonrpsee::types::params::Params;
    pub use std::convert::TryFrom;
}

pub mod all {
    pub use super::audit::*;
    pub use super::auth::*;
    pub use super::autocomplete::*;
    pub use super::backend_date::*;
    pub use super::basic_error::*;
    pub use super::blob::*;
    pub use super::category::*;
    pub use super::category_policy::*;
    pub use super::checkuser::*;
    pub use super::collaborative_edit::*;
    pub use super::collaborative_page::*;
    pub use super::component_deprecation::*;
    pub use super::component_usage::*;
    pub use super::content_gate::*;
    pub use super::content_rule::*;
    pub use super::content_warning::*;
    pub use super::diagnostics::*;
    pub use super::domain::*;
    pub use super::email::*;
    pub use super::file::*;
    pub use super::file_revision::*;
    pub use super::filter::*;
    pub use super::forum::*;
    pub use super::forum_critique::*;
    pub use super::forum_lock::*;
    pub use super::forum_post::*;
    pub use super::forum_tag::*;
    pub use super::ftml::*;
    pub use super::gdpr::*;
    pub use super::health::*;
    pub use super::import::*;
    pub use super::info::*;
    pub use super::ip_ban::*;
    pub use super::lifetime_stats::*;
    pub use super::link::*;
    pub use super::locale::*;
    pub use super::mail_form::*;
    pub use super::mass_rename::*;
    pub use super::mass_rollback::*;
    pub use super::mass_tag::*;
    pub use super::message::*;
    pub use super::mirror_scope::*;
    pub use super::moderation_review::*;
    pub use super::normalize::*;
    pub use super::notification::*;
    pub use super::oauth2::*;
    pub use super::openapi::*;
    pub use super::page::*;
    pub use super::page_attribution::*;
    pub use super::page_edit_lock::*;
    pub use super::page_edit_metrics::*;
    pub use super::page_hold::*;
    pub use super::page_lock::*;
    pub use super::page_meta_tag::*;
    pub use super::page_part::*;
    pub use super::page_pull_request::*;
    pub use super::page_query::*;
    pub use super::page_revision::*;
    pub use super::page_series::*;
    pub use super::page_translation::*;
    pub use super::parent::*;
    pub use super::platform_settings::*;
    pub use super::pseudonym::*;
    pub use super::read_history::*;
    pub use super::read_later::*;
    pub use super::recommendation::*;
    pub use super::registration_challenge::*;
    pub use super::report::*;
    pub use super::role::*;
    pub use super::role_preview::*;
    pub use super::routing::*;
    pub use super::saml::*;
    pub use super::sandbox_export::*;
    pub use super::search::*;
    pub use super::site::*;
    pub use super::site_alias::*;
    pub use super::site_ban::*;
    pub use super::site_block::*;
    pub use super::site_creation_invite::*;
    pub use super::site_family::*;
    pub use super::site_member::*;
    pub use super::site_settings_transfer::*;
    pub use super::site_username_rule::*;
    pub use super::slot_range::*;
    pub use super::slug_quarantine::*;
    pub use super::slug_rule::*;
    pub use super::tag::*;
    pub use super::tag_declarations::*;
    pub use super::text::*;
    pub use super::text_block::*;
    pub use super::theme_page::*;
    pub use super::translation::*;
    pub use super::user::*;
    pub use super::user_bot::*;
    pub use super::user_contact::*;
    pub use super::vandalism::*;
    pub use super::view::*;
    pub use super::vote::*;
    pub use super::wikidot_bridge::*;
    pub use super::wikigrep::*;
}

pub mod audit;
pub mod auth;
pub mod autocomplete;
pub mod backend_date;
pub mod basic_error;
pub mod blob;
pub mod category;
pub mod category_policy;
pub mod checkuser;
pub mod collaborative_edit;
pub mod collaborative_page;
pub mod component_deprecation;
pub mod component_usage;
pub mod content_gate;
pub mod content_rule;
pub mod content_warning;
pub mod diagnostics;
pub mod domain;
pub mod email;
pub mod file;
pub mod file_revision;
pub mod filter;
pub mod forum;
pub mod forum_critique;
pub mod forum_lock;
pub mod forum_post;
pub mod forum_tag;
pub mod ftml;
pub mod gdpr;
pub mod health;
pub mod import;
pub mod info;
pub mod ip_ban;
pub mod lifetime_stats;
pub mod link;
pub mod locale;
pub mod mail_form;
pub mod mass_rename;
pub mod mass_rollback;
pub mod mass_tag;
pub mod message;
pub mod mirror_scope;
pub mod moderation_review;
pub mod normalize;
pub mod notification;
pub mod oauth2;
pub mod openapi;
pub mod page;
pub mod page_attribution;
pub mod page_edit_lock;
pub mod page_edit_metrics;
pub mod page_hold;
pub mod page_lock;
pub mod page_meta_tag;
pub mod page_part;
pub mod page_pull_request;
pub mod page_query;
pub mod page_revision;
pub mod page_series;
pub mod page_translation;
pub mod parent;
pub mod platform_settings;
pub mod pseudonym;
pub mod read_history;
pub mod read_later;
pub mod recommendation;
pub mod registration_challenge;
pub mod role;
pub mod role_preview;
pub(crate) mod routes;
pub mod routing;
pub mod saml;
pub mod sandbox_export;
pub mod search;
pub mod site;
pub mod site_alias;
pub mod site_ban;
pub mod site_block;
pub mod site_creation_invite;
pub mod site_family;
pub mod site_member;
pub mod site_settings_transfer;
pub mod site_username_rule;
pub mod slot_range;
pub mod slug_quarantine;
pub mod slug_rule;
pub mod tag;
pub mod tag_declarations;
pub mod text;
pub mod text_block;
pub mod theme_page;
pub mod translation;
pub mod user;
pub mod user_bot;
pub mod user_contact;
pub mod vandalism;
pub mod view;
pub mod vote;
pub mod wikidot_bridge;
pub mod wikigrep;

pub mod report;
