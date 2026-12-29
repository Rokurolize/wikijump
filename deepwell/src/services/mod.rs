/*
 * services/mod.rs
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

#![warn(clippy::wildcard_imports)]

#[macro_use]
mod macros;

mod context;

pub mod action_throttle;
pub mod alias;
pub mod anonymization;
pub mod audit;
pub mod authentication;
pub mod authentication_attempt;
pub mod authorization_token;
pub mod autocomplete;
pub mod basic_error;
pub mod blob;
pub mod blueprint;
pub mod caddy;
pub mod captcha;
pub mod category;
pub mod category_policy;
pub mod checkuser;
pub mod collaborative_edit;
pub mod collaborative_page;
pub mod component_deprecation;
pub mod content_gate;
pub mod content_rule;
pub mod content_warning;
pub mod data_form;
pub mod domain;
pub mod email;
pub mod file;
pub mod file_revision;
pub mod filter;
pub mod forum;
pub mod forum_access;
pub mod forum_critique;
pub mod forum_lock;
pub mod forum_post;
pub mod forum_post_revision;
pub mod forum_tag;
pub mod forum_thread;
pub mod gdpr;
pub mod import;
pub mod ip_ban;
pub mod job;
pub mod legacy_action;
pub mod lifetime_stats;
pub mod link;
pub mod login_history;
pub mod mail_form;
pub mod mass_rename;
pub mod mass_rollback;
pub mod mass_tag;
pub mod media_proxy;
pub mod membership;
pub mod message;
pub mod metrics;
pub mod mfa;
pub mod mirror_scope;
pub mod moderation_review;
mod mutation_authorization;
pub mod notification;
pub mod oauth2;
pub mod openapi;
pub mod outdate;
pub mod page;
pub mod page_draft;
pub mod page_edit_lock;
pub mod page_edit_metrics;
pub mod page_hold;
pub mod page_lock;
pub mod page_meta_tag;
pub mod page_move_history;
pub mod page_part;
pub mod page_pull_request;
pub mod page_query;
pub mod page_revision;
pub mod page_series;
pub mod parent;
pub mod password;
pub mod permission;
pub mod platform_settings;
pub mod pseudonym;
pub mod public_cache;
pub mod public_id;
pub mod read_history;
pub mod read_later;
pub mod recommendation;
pub mod registration_challenge;
pub mod registration_spike;
pub mod relation;
pub mod render;
pub mod report;
pub mod revert_monitor;
pub mod role;
pub mod saml;
pub mod sandbox_export;
pub mod score;
pub mod search;
pub mod session;
pub mod settings;
pub mod settings_transfer;
pub mod shared_ip_registration;
pub mod short_link;
pub mod site;
pub mod site_alias;
pub mod site_creation_invite;
pub mod site_family;
pub mod site_username_rule;
pub mod slot_range;
pub mod slug_quarantine;
pub mod slug_rule;
pub mod tag;
#[cfg(test)]
pub(crate) mod test_state;
pub mod text;
pub mod text_block;
pub mod theme_page;
pub mod translation;
pub mod unified_l10n;
pub mod uptime_monitor;
pub mod user;
pub mod user_contributions;
pub mod user_merge;
pub mod vandalism;
pub mod view;
pub mod vote;
pub mod wikidot_bridge;
pub mod wikigrep;

pub use self::action_throttle::ActionThrottleService;
pub use self::alias::AliasService;
pub use self::anonymization::AnonymizationService;
pub use self::audit::AuditService;
pub use self::authentication::AuthenticationService;
pub use self::authentication_attempt::AuthenticationAttemptService;
pub use self::authorization_token::AuthorizationTokenService;
pub use self::autocomplete::AutocompleteService;
pub use self::basic_error::BasicErrorService;
pub use self::blob::BlobService;
pub use self::blueprint::BlueprintPageService;
pub use self::caddy::CaddyService;
pub use self::captcha::CaptchaService;
pub use self::category::CategoryService;
pub use self::category_policy::CategoryPolicyService;
pub use self::checkuser::CheckUserService;
pub use self::collaborative_edit::CollaborativeEditService;
pub use self::collaborative_page::CollaborativePageService;
pub use self::component_deprecation::ComponentDeprecationService;
pub use self::content_gate::ContentGateService;
pub use self::content_rule::ContentRuleService;
pub use self::content_warning::ContentWarningPreferenceService;
pub use self::context::{PostCommitActions, RequestContext, ServiceContext};
pub use self::data_form::{
    DataFormDefinition, DataFormEditor, DataFormFieldDefinition, DataFormPagepathNode,
    DataFormValueDefinition,
};
pub use self::domain::DomainService;
pub use self::email::EmailService;
pub use self::file::FileService;
pub use self::file_revision::FileRevisionService;
pub use self::filter::FilterService;
pub use self::forum::ForumService;
pub use self::forum_access::ForumAccessService;
pub use self::forum_lock::ForumLockService;
pub use self::forum_post::ForumPostService;
pub use self::forum_post_revision::ForumPostRevisionService;
pub use self::forum_thread::ForumThreadService;
pub use self::gdpr::GdprService;
pub use self::import::ImportService;
pub use self::ip_ban::IpBanService;
pub use self::job::JobService;
pub use self::legacy_action::LegacyActionService;
pub use self::lifetime_stats::LifetimeStatsService;
pub use self::link::LinkService;
pub(crate) use self::link::PageExistenceSnapshot;
pub use self::login_history::LoginHistoryService;
pub use self::mass_rename::MassRenameService;
pub use self::mass_rollback::MassRollbackService;
pub use self::mass_tag::MassTagService;
pub use self::media_proxy::MediaProxyService;
pub use self::membership::MembershipService;
pub use self::message::MessageService;
pub use self::mfa::MfaService;
pub use self::mirror_scope::MirrorScopeService;
pub use self::moderation_review::ModerationReviewService;
pub use self::mutation_authorization::MutationAuthorization;
pub use self::notification::NotificationService;
pub use self::oauth2::OAuth2Service;
pub use self::outdate::OutdateService;
pub use self::page::PageService;
pub use self::page_draft::{
    PageDraftIdentity, PageDraftPageType, PageDraftService, PageDraftView, SavePageDraft,
};
pub use self::page_edit_lock::PageEditLockService;
pub use self::page_edit_metrics::PageEditMetricsService;
pub use self::page_hold::PageHoldService;
pub use self::page_lock::PageLockService;
pub use self::page_meta_tag::PageMetaTagService;
pub use self::page_move_history::PageMoveHistoryService;
pub use self::page_part::PagePartService;
pub use self::page_pull_request::PagePullRequestService;
pub use self::page_query::PageQueryService;
pub use self::page_revision::PageRevisionService;
pub use self::page_series::PageSeriesService;
pub use self::parent::ParentService;
pub use self::password::PasswordService;
pub use self::permission::PermissionService;
pub use self::platform_settings::{PlatformSettingsService, RegistrationMode};
pub use self::pseudonym::PseudonymService;
pub use self::public_cache::PublicContentCache;
pub use self::read_history::ReadHistoryService;
pub use self::read_later::ReadLaterService;
pub use self::recommendation::RecommendationService;
pub use self::registration_challenge::RegistrationChallengeService;
pub use self::registration_spike::{
    RegistrationSpikeConfig, RegistrationSpikeEvaluation, RegistrationSpikeService,
    evaluate_registration_spike,
};
pub use self::relation::RelationService;
pub use self::render::RenderService;
pub use self::revert_monitor::{
    REVERT_MONITOR_SETTING_KEY, RevertMonitorConfig, RevertMonitorService,
};
pub use self::role::RoleService;
pub use self::saml::SamlService;
pub use self::sandbox_export::SandboxExportService;
pub use self::score::ScoreService;
pub use self::session::SessionService;
pub use self::settings::{SettingsService, ThemeSetting};
pub use self::settings_transfer::SettingsTransferService;
pub use self::shared_ip_registration::{
    SharedIpRegistrationAlert, SharedIpRegistrationService, SiteSharedIpAlertView,
};
pub use self::short_link::ShortLinkService;
pub use self::site::{
    CloneSite, CloneSiteOutput, SiteBackupService, SiteCloneService, SiteService,
};
pub use self::site_alias::SiteAliasService;
pub use self::site_creation_invite::SiteCreationInviteService;
pub use self::site_family::SiteFamilyService;
pub use self::site_username_rule::{
    CreateSiteUsernameRule, SiteUsernameRuleService, SiteUsernameRuleView,
    UsernameRuleMatchKind,
};
pub use self::slot_range::SlotRangeService;
pub use self::slug_quarantine::SlugQuarantineService;
pub use self::slug_rule::SlugRuleService;
pub use self::tag::TagService;
pub use self::text::TextService;
pub use self::text_block::TextBlockService;
pub use self::theme_page::ThemePageService;
pub use self::translation::TranslationService;
pub use self::user::UserService;
pub use self::user_contributions::UserContributionsService;
pub use self::user_merge::UserMergeService;
pub use self::vandalism::{
    VandalismConfig, VandalismConfigService, VandalismScoreView, VandalismScoringService,
    VandalismWeights,
};
pub use self::view::ViewService;
pub use self::vote::VoteService;
pub use self::wikidot_bridge::WikidotBridgeService;
pub use self::wikigrep::WikigrepService;
