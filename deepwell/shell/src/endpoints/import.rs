/*
 * endpoints/import.rs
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

use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::import::{
    ConfigureWikidotBridge, ImportAdminBridgeOutput, ImportDiscussion,
    ImportDiscussionOutput, ImportFile, ImportFileDelete, ImportFileDeleteOutput,
    ImportFileOutput, ImportForumGraph, ImportForumGraphOutput, ImportPage,
    ImportPageAttributions, ImportPageAttributionsOutput, ImportPageFilesVerify,
    ImportPageFilesVerifyOutput, ImportPageMetaTags, ImportPageMetaTagsOutput,
    ImportPageOutput, ImportPageRevision, ImportPageRevisionOutput,
    ImportPageRevisionTimeline, ImportPageRevisionTimelineOutput, ImportPageVotes,
    ImportPageVotesOutput, ImportService, ImportSite, ImportSiteOutput, ImportSiteRoster,
    ImportSiteRosterOutput, ImportUser, ImportUserOutput, ImportWatchers,
    ImportWatchersOutput, ImportWikicommaPageOutput, PromoteObservedIdentity,
    PromoteObservedIdentityOutput, WikicommaPageDump, WikidotAdminBridgeBundle,
    WikidotBridgeBatch, WikidotBridgeCursorView, WikidotBridgeEventView,
    WikidotBridgeIngestReport, WikidotBridgeService, WikidotCorpusDeltaRow,
    WikidotMissingWorkRow,
};

pub async fn import_wikidot_discussion(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportDiscussionOutput> {
    let actor = MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot discussion data",
    )?;
    let input: ImportDiscussion = parse!(params, DatabaseImport);
    ImportService::add_discussion(ctx, input, actor).await
}

pub async fn import_wikidot_user(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportUserOutput> {
    MutationAuthorization::require_platform_staff(ctx, "import Wikidot user data")?;
    let input: ImportUser = parse!(params, DatabaseImport);
    info!("Importing Wikidot user ID {}", input.user_id);
    ImportService::add_user(ctx, input).await.or_raise(|| {
        Error::new("failed to import wikidot user", ErrorType::DatabaseImport)
    })
}

pub async fn promote_observed_wikidot_identity(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PromoteObservedIdentityOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "promote observed Wikidot identity data",
    )?;
    let input: PromoteObservedIdentity = parse!(params, DatabaseImport);
    info!("Promoting observed Wikidot identity ID {}", input.user_id);
    ImportService::promote_observed_identity(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to promote observed wikidot identity",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_site(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportSiteOutput> {
    MutationAuthorization::require_platform_staff(ctx, "import Wikidot site data")?;
    let input: ImportSite = parse!(params, DatabaseImport);
    info!("Importing Wikidot site ID {}", input.site_id);
    ImportService::add_site(ctx, input).await.or_raise(|| {
        Error::new("failed to import wikidot site", ErrorType::DatabaseImport)
    })
}

pub async fn import_wikidot_site_roster(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportSiteRosterOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot site roster data",
    )?;
    let input: ImportSiteRoster = parse!(params, DatabaseImport);
    info!("Syncing imported roster for site ID {}", input.site_id);
    ImportService::sync_site_roster(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to sync imported site roster",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_page(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportPageOutput> {
    MutationAuthorization::require_platform_staff(ctx, "import Wikidot page data")?;
    let input: ImportPage = parse!(params, DatabaseImport);
    info!("Importing Wikidot page ID {}", input.page_id);
    ImportService::add_page(ctx, input).await.or_raise(|| {
        Error::new("failed to import wikidot page", ErrorType::DatabaseImport)
    })
}

pub async fn import_wikidot_page_revision(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportPageRevisionOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot page revision data",
    )?;
    let input: ImportPageRevision = parse!(params, DatabaseImport);
    ImportService::add_page_revision(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot page revision",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_file(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportFileOutput> {
    MutationAuthorization::require_platform_staff(ctx, "import Wikidot file data")?;
    let input: ImportFile = parse!(params, DatabaseImport);
    ImportService::add_file(ctx, input).await.or_raise(|| {
        Error::new("failed to import wikidot file", ErrorType::DatabaseImport)
    })
}

pub async fn import_wikidot_file_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportFileDeleteOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot file deletion data",
    )?;
    let input: ImportFileDelete = parse!(params, DatabaseImport);
    ImportService::delete_file(ctx, input).await.or_raise(|| {
        Error::new(
            "failed to import wikidot file deletion",
            ErrorType::DatabaseImport,
        )
    })
}

pub async fn import_wikidot_page_files_verify(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportPageFilesVerifyOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "verify imported Wikidot file inventory data",
    )?;
    let input: ImportPageFilesVerify = parse!(params, DatabaseImport);
    ImportService::verify_page_files(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to verify imported wikidot file inventory",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_page_votes(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportPageVotesOutput> {
    MutationAuthorization::require_platform_staff(ctx, "import Wikidot page vote data")?;
    let input: ImportPageVotes = parse!(params, DatabaseImport);
    ImportService::add_page_votes(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot page votes",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_page_meta_tags(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportPageMetaTagsOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot page meta tag data",
    )?;
    let input: ImportPageMetaTags = parse!(params, DatabaseImport);
    ImportService::add_page_meta_tags(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot page meta tags",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_page_attributions(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportPageAttributionsOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot page attribution data",
    )?;
    let input: ImportPageAttributions = parse!(params, DatabaseImport);
    ImportService::add_page_attributions(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot page attributions",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_wikicomma_page(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportWikicommaPageOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "import WikiComma page dump data",
    )?;
    let input: WikicommaPageDump = parse!(params, DatabaseImport);
    ImportService::import_wikicomma_page(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot wikicomma page",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_admin_bridge(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportAdminBridgeOutput> {
    let actor = MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot administrative settings and bans",
    )?;
    let input: WikidotAdminBridgeBundle = parse!(params, DatabaseImport);
    ImportService::import_wikidot_admin_bridge(ctx, input, actor)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot administrative bridge bundle",
                ErrorType::DatabaseImport,
            )
        })
}

#[derive(Deserialize, Debug)]
struct WikidotBridgeSiteInput {
    site_id: i64,
}

#[derive(Deserialize, Debug)]
struct WikidotBridgeEventsInput {
    site_id: i64,
    limit: Option<u64>,
}

pub async fn wikidot_bridge_configure(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikidotBridgeCursorView> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "configure Wikidot content bridge",
    )?;
    let input: ConfigureWikidotBridge = parse!(params, DatabaseImport);
    WikidotBridgeService::configure(ctx, input).await
}

pub async fn wikidot_content_bridge_status(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<WikidotBridgeCursorView>> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "read Wikidot content bridge status",
    )?;
    let input: WikidotBridgeSiteInput = parse!(params, DatabaseImport);
    WikidotBridgeService::get_status(ctx, input.site_id).await
}

pub async fn wikidot_bridge_ingest(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikidotBridgeIngestReport> {
    let actor = MutationAuthorization::require_platform_staff(
        ctx,
        "ingest Wikidot content bridge batch",
    )?;
    let input: WikidotBridgeBatch = parse!(params, DatabaseImport);
    WikidotBridgeService::ingest_batch(ctx, input, actor).await
}

pub async fn wikidot_bridge_events(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<WikidotBridgeEventView>> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "list Wikidot content bridge events",
    )?;
    let input: WikidotBridgeEventsInput = parse!(params, DatabaseImport);
    WikidotBridgeService::list_events(ctx, input.site_id, input.limit).await
}

#[derive(serde::Deserialize, Debug)]
struct WikidotCorpusDeltaInput {
    since_event_id: i64,
    site_id: Option<i64>,
    limit: Option<u64>,
}

pub async fn wikidot_corpus_delta(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<WikidotCorpusDeltaRow>> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "read Wikidot corpus delta stream",
    )?;
    let input: WikidotCorpusDeltaInput = parse!(params, DatabaseImport);
    WikidotBridgeService::corpus_delta(
        ctx.transaction(),
        input.since_event_id,
        input.site_id,
        input.limit,
    )
    .await
}

#[derive(serde::Deserialize, Debug)]
struct WikidotBridgeMissingWorkInput {
    site_id: i64,
    required_mask: Option<i32>,
    limit: Option<u64>,
}

pub async fn wikidot_bridge_missing_work(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<WikidotMissingWorkRow>> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "query Wikidot bridge missing sync work",
    )?;
    let input: WikidotBridgeMissingWorkInput = parse!(params, DatabaseImport);
    WikidotBridgeService::missing_work(
        ctx,
        input.site_id,
        input.required_mask,
        input.limit,
    )
    .await
}

pub async fn import_wikidot_forum(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportForumGraphOutput> {
    let actor = MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot forum graph data",
    )?;
    let input: ImportForumGraph = parse!(params, DatabaseImport);
    ImportService::import_forum_graph(ctx, input, actor)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot forum graph",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_page_revision_timeline(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportPageRevisionTimelineOutput> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot page revision timeline data",
    )?;
    let input: ImportPageRevisionTimeline = parse!(params, DatabaseImport);
    ImportService::sync_page_revision_timeline(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot page revision timeline",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn import_wikidot_watchers(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ImportWatchersOutput> {
    let actor = MutationAuthorization::require_platform_staff(
        ctx,
        "import Wikidot watcher roster data",
    )?;
    let input: ImportWatchers = parse!(params, DatabaseImport);
    ImportService::sync_watchers(ctx, input, actor)
        .await
        .or_raise(|| {
            Error::new(
                "failed to import wikidot watchers",
                ErrorType::DatabaseImport,
            )
        })
}

fn verify_capture_actor(
    submitted_user_id: i64,
    actor_user_id: i64,
    action: &str,
) -> Result<()> {
    if submitted_user_id != actor_user_id {
        return Err(Error::new(
            format!("request actor does not match the user attributed to {action}"),
            ErrorType::PermissionDenied,
        )
        .into());
    }
    Ok(())
}

pub async fn wikidot_username_capture(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<deepwell_core::models::wikidot_username_capture::Model> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "capture legacy Wikidot username in user-bridge",
    )?;
    let input: deepwell_core::services::import::CaptureWikidotUsername =
        parse!(params, DatabaseImport);
    verify_capture_actor(
        input.approved_by_user_id,
        actor_user_id,
        "capture legacy Wikidot username",
    )?;
    deepwell_core::services::import::WikidotUsernameCaptureService::capture(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to capture Wikidot username",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn wikidot_username_capture_release(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "release captured Wikidot username in user-bridge",
    )?;
    let input: deepwell_core::services::import::ReleaseWikidotUsernameCapture =
        parse!(params, DatabaseImport);
    verify_capture_actor(
        input.actor_user_id,
        actor_user_id,
        "release captured Wikidot username",
    )?;
    deepwell_core::services::import::WikidotUsernameCaptureService::release(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to release captured Wikidot username",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn wikidot_username_capture_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Vec<deepwell_core::models::wikidot_username_capture::Model>> {
    MutationAuthorization::require_platform_staff(
        ctx,
        "list captured Wikidot usernames",
    )?;
    deepwell_core::services::import::WikidotUsernameCaptureService::list(ctx)
        .await
        .or_raise(|| {
            Error::new(
                "failed to list captured Wikidot usernames",
                ErrorType::DatabaseImport,
            )
        })
}

pub async fn wikidot_username_capture_check(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<deepwell_core::services::import::WikidotBridgeClaimCheck> {
    let input: deepwell_core::services::import::CheckWikidotBridgeClaim =
        parse!(params, DatabaseImport);
    deepwell_core::services::import::WikidotUsernameCaptureService::check_bridge_claim(
        ctx, input,
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to check Wikidot username capture",
            ErrorType::DatabaseImport,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_capture_actor_rejects_spoofed_staff_user_ids() {
        assert!(verify_capture_actor(1, 1, "capture legacy Wikidot username").is_ok());
        let err = verify_capture_actor(42, 1, "capture legacy Wikidot username")
            .expect_err("spoofed approved_by_user_id must fail");
        assert_eq!(err.error_type, ErrorType::PermissionDenied);

        let release_err = verify_capture_actor(7, 1, "release captured Wikidot username")
            .expect_err("spoofed actor_user_id must fail");
        assert_eq!(release_err.error_type, ErrorType::PermissionDenied);
    }
}
