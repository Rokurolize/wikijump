/*
 * tests/page_endpoints/rate_authorization.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published
 * by the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::rpc::{PAGE, REVISION, Rpc};
use deepwell::services::render::{RateActionRegistry, RateBrowserAction};
use deepwell_core::error::ErrorType;
use deepwell_core::services::settings::PageRatingType;
use serde_json::json;

const SOURCE: &str = "[[module Rate]]\n";
const HTML: &str = concat!(
    r#"<div class="page-rate-widget-box">"#,
    r#"<a class="rateup btn btn-default" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, 1)">+</a>"#,
    r#"<a class="ratedown btn btn-default" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, -1)">-</a>"#,
    r#"<a class="cancel btn btn-default" onclick="WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)">x</a>"#,
    "</div>",
);

fn fingerprint_for(index: usize) -> String {
    let browser = RateActionRegistry::from_authored_wikidot_source(
        SOURCE,
        PageRatingType::PlusMinus,
    )
    .browser_registry_for_wikidot_html(HTML, 1, PAGE, REVISION, None)
    .expect("the authored widget and rendered HTML should reconcile");
    match &browser.actions()[index] {
        RateBrowserAction::Rate { fingerprint, .. }
        | RateBrowserAction::RateCancel { fingerprint, .. } => fingerprint.clone(),
    }
}

#[tokio::test]
async fn legacy_rate_resolves_only_the_authored_action_for_the_current_revision() {
    let rpc = Rpc::new().await;
    rpc.world().set("text", [json!({"contents": SOURCE})]);
    rpc.world().allow(&[("page", "view")]);

    let score = rpc
        .call(
            "wikidot_legacy_rate",
            json!({
                "page_id": PAGE,
                "last_revision_id": REVISION,
                "action_index": 0,
                "action_fingerprint": fingerprint_for(0),
            }),
        )
        .await
        .expect("the authored upvote action should be accepted");
    assert_eq!(score["score"], json!(1));

    let stale = rpc
        .call(
            "wikidot_legacy_rate",
            json!({
                "page_id": PAGE,
                "last_revision_id": REVISION - 1,
                "action_index": 0,
                "action_fingerprint": fingerprint_for(0),
            }),
        )
        .await
        .expect_err("a stale revision must be refused");
    assert_eq!(stale.code, ErrorType::NotLatestRevisionId.code());

    let forged = rpc
        .call(
            "wikidot_legacy_rate",
            json!({
                "page_id": PAGE,
                "last_revision_id": REVISION,
                "action_index": 1,
                "action_fingerprint": fingerprint_for(0),
            }),
        )
        .await
        .expect_err("a cross-index fingerprint must be refused");
    assert_eq!(forged.code, ErrorType::PermissionDenied.code());
}
