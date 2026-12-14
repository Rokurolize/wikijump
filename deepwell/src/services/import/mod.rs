/*
 * services/import/mod.rs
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

mod admin_bridge;
mod attribution;
mod bridge;
pub mod capture;
mod discussion;
mod discussion_structs;
mod forum;
mod revision_timeline;
mod service;
mod structs;
mod watchers;
mod wikicomma;

pub use self::admin_bridge::{
    ImportAdminBridgeOutput, NormalizedAdminBridgePlan, WikidotAdminBanRecord,
    WikidotAdminBridgeBundle, WikidotAdminSettingsSnapshot, map_wikidot_access_policy,
    normalize_and_validate_admin_bridge_bundle,
};
pub use self::attribution::{
    ParsedAttributionMetadataRow, ParsedCromAttribution, parse_attribution_date,
    parse_attribution_kind, parse_attribution_metadata_page, parse_crom_attributions,
    validate_imported_attributions,
};
pub use self::bridge::{
    BridgeEntityKind, BridgeEventStatus, BridgeItemOutcome, BridgeTranslationLink,
    ConfigureWikidotBridge, WikidotBridgeBatch, WikidotBridgeCursorView,
    WikidotBridgeEventView, WikidotBridgeIngestReport, WikidotBridgeService,
    WikidotCorpusDeltaRow, WikidotMissingWorkRow, bridge_entity_enabled,
    compute_bridge_content_hash, summarize_bridge_outcomes,
};
pub use self::capture::{
    CaptureWikidotUsername, CheckWikidotBridgeClaim, ReleaseWikidotUsernameCapture,
    WikidotBridgeClaimCheck, WikidotUsernameCaptureService, evaluate_bridge_claim,
    normalize_wikidot_capture_slug,
};
pub use self::discussion_structs::{
    ActorProfileGap, DiscussionActor, DiscussionBodyUser, DiscussionCategory,
    DiscussionCreator, DiscussionPost, DiscussionPostEdit, DiscussionSource,
    DiscussionThread, ImportDiscussion, ImportDiscussionOutput,
};
pub use self::forum::{
    ImportForumCategory, ImportForumGraph, ImportForumGraphOutput, ImportForumGroup,
    ImportForumPost, ImportForumThread, validate_forum_graph,
};
pub use self::revision_timeline::{
    HistoryImportMode, ImportPageRevisionTimeline, ImportPageRevisionTimelineOutput,
    ImportTimelineEntry, PlannedTimelineRevision, RevisionNumberMapping,
    SourceRevisionEventKind, TimelinePlan, plan_revision_timeline,
};
pub use self::watchers::{
    DEFAULT_WATCHER_ROSTER_LIMIT, ImportWatchers, ImportWatchersOutput,
    MAX_WATCHER_ROSTER_LIMIT, PageWatchersRosterOutput, WatcherRosterStatus,
    WatcherScope, build_watcher_roster_page, determine_watcher_roster_status,
    validate_watchers_import,
};

pub use self::service::{ImportService, MAX_IMPORT_FILE_BYTES};
pub use self::structs::{
    ImportFile, ImportFileDelete, ImportFileDeleteOutput, ImportFileExpectation,
    ImportFileOutput, ImportMetaTag, ImportPage, ImportPageAttribution,
    ImportPageAttributions, ImportPageAttributionsOutput, ImportPageFilesVerify,
    ImportPageFilesVerifyOutput, ImportPageMetaTags, ImportPageMetaTagsOutput,
    ImportPageOutput, ImportPageRevision, ImportPageRevisionOutput, ImportPageVote,
    ImportPageVotes, ImportPageVotesOutput, ImportSite, ImportSiteMember,
    ImportSiteOutput, ImportSiteRoster, ImportSiteRosterOutput, ImportUser,
    ImportUserOutput, ImportedSiteRole, ImportedUserType, ObservedUserProfile,
    PromoteObservedIdentity, PromoteObservedIdentityOutput,
};
pub use self::wikicomma::{
    ImportWikicommaPageOutput, WikicommaFileDigest, WikicommaPageDigest,
    WikicommaPageDump, WikicommaPageVotesDump, WikicommaRevisionDump, WikicommaSyncDiff,
    WikicommaSyncManifest, compute_wikicomma_sync_diff,
    normalize_and_validate_wikicomma_page_dump,
};
