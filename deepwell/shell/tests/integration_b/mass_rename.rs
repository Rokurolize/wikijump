/*
 * tests/integration_b/mass_rename.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use crate::common;
use crate::common::TestRunner;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::mass_rename::{MassRenameApplyInput, MassRenamePreviewInput};
use deepwell::services::page::{CreatePage, CreatePageOutput, EditPage, EditPageBody};
use deepwell::services::{
    MassRenameService, PageRevisionService, PageService, SiteService,
};
use deepwell::types::{Maybe, Reference};
use serde_json::json;

async fn create_page(
    runner: &TestRunner,
    site_id: i64,
    slug: &str,
    wikitext: &str,
) -> CreatePageOutput {
    PageService::create(
        runner.context(),
        serde_json::from_value::<CreatePage>(json!({
            "site_id": site_id,
            "wikitext": wikitext,
            "title": slug,
            "alt_title": null,
            "slug": slug,
            "layout": null,
            "revision_comments": "create",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
            "bypass_filter": true,
        }))
        .unwrap(),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn mass_rename_rewrites_each_referencing_page_from_its_own_source() {
    let runner = TestRunner::setup().await;
    let site_id = SiteService::get(runner.context(), Reference::from("test"))
        .await
        .unwrap()
        .site_id;
    let target = create_page(&runner, site_id, "mass-rename-target", "target").await;
    let mut referencing = Vec::new();
    for index in 0..3 {
        let page = create_page(
            &runner,
            site_id,
            &format!("mass-rename-source-{index}"),
            "no link yet",
        )
        .await;
        referencing.push(page);
    }
    for (index, page) in referencing.iter().enumerate() {
        PageService::edit(
            runner.context(),
            EditPage {
                site_id,
                page: Reference::Id(page.page_id),
                last_revision_id: page.revision_id,
                revision_comments: "link".to_owned(),
                user_id: ADMIN_USER_ID,
                body: EditPageBody {
                    wikitext: Maybe::Set(format!(
                        "source {index} [[[mass-rename-target]]]"
                    )),
                    title: Maybe::Unset,
                    alt_title: Maybe::Unset,
                    secondary_title: Maybe::Unset,
                    tags: Maybe::Unset,
                },
                ip_address: common::IP_ADDRESS,
                bypass_filter: true,
                confirm_redirect: true,
                lease: None,
                system_writer: true,
            },
        )
        .await
        .unwrap();
    }

    let new_slug = "mass-rename-renamed".to_owned();
    let preview = MassRenameService::preview(
        runner.context(),
        site_id,
        MassRenamePreviewInput {
            page: Reference::Id(target.page_id),
            new_slug: new_slug.clone(),
        },
    )
    .await
    .unwrap();
    MassRenameService::apply(
        runner.context(),
        site_id,
        ADMIN_USER_ID,
        MassRenameApplyInput {
            page: Reference::Id(target.page_id),
            new_slug,
            last_revision_id: target.revision_id,
            lock_token: Some(preview.lock_token),
            revision_comments: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .unwrap();

    for (index, page) in referencing.iter().enumerate() {
        let wikitext = PageRevisionService::get_wikitext(
            runner.context(),
            site_id,
            Reference::Id(page.page_id),
        )
        .await
        .unwrap();
        assert_eq!(
            wikitext,
            format!("source {index} [[[mass-rename-renamed]]]")
        );
    }
}
