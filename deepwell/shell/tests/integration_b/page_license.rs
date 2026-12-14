/*
 * tests/integration_b/page_license.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use deepwell::api::build_server_state_without_workers;
use deepwell::config::{Config, Secrets};
use deepwell::constants::ADMIN_USER_ID;
use deepwell::license::WikidotLicense;
use deepwell::services::category::{CategoryService, UpdateCategoryBody};
use deepwell::services::page::{CreatePage, PageService, SetPageLicense};
use deepwell::services::settings::SettingsService;
use deepwell::services::{ServiceContext, SiteService};
use deepwell::types::{License, Maybe, Reference};
use ftml::layout::Layout;
use sea_orm::TransactionTrait;
use std::net::{IpAddr, Ipv4Addr};

const IP_ADDRESS: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 21));

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn page_license_overrides_category_and_site() {
    let state = build_server_state_without_workers(
        Config::integration_testing(),
        Secrets::load_for_test(),
    )
    .await
    .expect("test server state should build");

    let transaction = state
        .database
        .begin()
        .await
        .expect("fixture transaction should begin");
    let ctx = ServiceContext::new(&state, &transaction);

    let site = SiteService::get(&ctx, Reference::from("test"))
        .await
        .expect("seeded test site should exist");

    let slug = format!("page-license-precedence-{}", cuid2::cuid());
    let page = PageService::create(
        &ctx,
        CreatePage {
            site_id: site.site_id,
            wikitext: String::from("page license precedence fixture"),
            title: slug.clone(),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug,
            layout: Some(Layout::Wikidot),
            revision_comments: String::from("create page license precedence fixture"),
            user_id: ADMIN_USER_ID,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("fixture page should be created");

    let page_model = PageService::get(&ctx, site.site_id, Reference::Id(page.page_id))
        .await
        .expect("created page should load");

    let site_license = SettingsService::get_license(
        &ctx,
        site.site_id,
        Some(page_model.page_category_id),
        None,
        None,
    )
    .await
    .expect("site license should resolve");
    assert_eq!(site_license, WikidotLicense::Standard(site.license));

    CategoryService::update(
        &ctx,
        site.site_id,
        Reference::Id(page_model.page_category_id),
        UpdateCategoryBody {
            license: Maybe::Set(Some(String::from("cc-by-sa-4.0"))),
            license_other: Maybe::Set(None),
            ..Default::default()
        },
        None,
        ADMIN_USER_ID,
        IP_ADDRESS,
    )
    .await
    .expect("category license should update");

    let category_license = SettingsService::get_license(
        &ctx,
        site.site_id,
        Some(page_model.page_category_id),
        None,
        None,
    )
    .await
    .expect("category license should resolve");
    assert_eq!(
        category_license,
        WikidotLicense::Standard(License::CcBySa40)
    );

    PageService::set_license(
        &ctx,
        SetPageLicense {
            site_id: site.site_id,
            page_id: page.page_id,
            license: Some(String::from("cc-by-4.0")),
            license_other: None,
            user_id: ADMIN_USER_ID,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("page license should update");

    let page_override = SettingsService::get_license(
        &ctx,
        site.site_id,
        Some(page_model.page_category_id),
        Some("cc-by-4.0"),
        None,
    )
    .await
    .expect("page override should resolve");
    assert_eq!(page_override, WikidotLicense::Standard(License::CcBy40));

    let updated_page = PageService::get(&ctx, site.site_id, Reference::Id(page.page_id))
        .await
        .expect("updated page should load");
    let effective = SettingsService::get_license(
        &ctx,
        site.site_id,
        Some(updated_page.page_category_id),
        updated_page.license.as_deref(),
        updated_page.license_other.as_deref(),
    )
    .await
    .expect("effective license should resolve");
    assert_eq!(effective, WikidotLicense::Standard(License::CcBy40));

    PageService::set_license(
        &ctx,
        SetPageLicense {
            site_id: site.site_id,
            page_id: page.page_id,
            license: None,
            license_other: None,
            user_id: ADMIN_USER_ID,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .expect("page license should clear");

    let cleared_page = PageService::get(&ctx, site.site_id, Reference::Id(page.page_id))
        .await
        .expect("cleared page should load");
    assert_eq!(cleared_page.license, None);
    assert_eq!(cleared_page.license_other, None);

    let inherited = SettingsService::get_license(
        &ctx,
        site.site_id,
        Some(cleared_page.page_category_id),
        cleared_page.license.as_deref(),
        cleared_page.license_other.as_deref(),
    )
    .await
    .expect("inherited license should resolve");
    assert_eq!(inherited, WikidotLicense::Standard(License::CcBySa40));

    drop(ctx);
    transaction
        .rollback()
        .await
        .expect("fixture transaction should roll back");
}
