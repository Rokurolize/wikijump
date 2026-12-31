/*
 * tests/integration_c/page_read_batching.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::common::{self, TestRunner};
use deepwell::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
use deepwell::models::{page_draft, role_permission};
use deepwell::services::category::CategoryService;
use deepwell::services::domain::{CreateCustomDomain, DomainService};
use deepwell::services::link::{GetBrokenLinks, LinkService};
use deepwell::services::page::{CreatePage, DeletePage, PageService};
use deepwell::services::page_draft::{PageDraftPageType, PageDraftService};
use deepwell::services::relation::{
    CreateSiteMember, PageAttributionEntry, PageAttributionKind, PageAttributionMetadata,
    SetPageAttributions, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::RoleService;
use deepwell::services::user::CreateUser;
use deepwell::services::{RelationService, RequestContext, ServiceContext, SiteService};
use deepwell::types::{Action, Reference, Resource, UserType};
use ftml::layout::Layout;
use sea_orm::{ActiveModelTrait, Set};
use time::macros::date;

const SITE_SLUG: &str = "scpaiueouiuiuiui";

async fn setup() -> (TestRunner, i64) {
    let mut runner = TestRunner::setup().await;
    let site_id = SiteService::get(runner.context(), Reference::from(SITE_SLUG))
        .await
        .expect("site should exist")
        .site_id;
    runner.set_request_context(viewed_by(Some(ADMIN_USER_ID), site_id));
    (runner, site_id)
}

fn viewed_by(user_id: Option<i64>, site_id: i64) -> RequestContext {
    RequestContext {
        session: None,
        user_id,
        site_id: Some(site_id),
        page_reference: None,
    }
}

async fn create_page(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    slug: &str,
    wikitext: &str,
) -> i64 {
    PageService::create(
        ctx,
        CreatePage {
            site_id,
            wikitext: wikitext.to_owned(),
            title: format!("Title of {slug}"),
            alt_title: None,
            secondary_title: None,
            tags: Vec::new(),
            slug: slug.to_owned(),
            layout: Some(Layout::Wikidot),
            revision_comments: String::new(),
            user_id: ADMIN_USER_ID,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("page should be created")
    .page_id
}

#[tokio::test]
async fn broken_links_carry_the_title_of_every_source_page() {
    let (runner, site_id) = setup().await;
    let ctx = runner.context();
    let target = create_page(ctx, site_id, "batched-target", "Target").await;
    for slug in ["batched-source-a", "batched-source-b"] {
        create_page(ctx, site_id, slug, "[[[batched-target]]]").await;
    }
    let last_revision_id = PageService::get(ctx, site_id, Reference::Id(target))
        .await
        .expect("target should exist")
        .latest_revision_id
        .expect("target should have a revision");
    PageService::delete(
        ctx,
        DeletePage {
            site_id,
            page: Reference::Id(target),
            last_revision_id,
            revision_comments: String::new(),
            user_id: ADMIN_USER_ID,
            ip_address: common::IP_ADDRESS,
            deletion_message: None,
        },
    )
    .await
    .expect("target should be deleted");

    let output = LinkService::get_broken_links(
        ctx,
        GetBrokenLinks {
            site_id,
            page: None,
            connection_types: None,
            since: None,
            include_never_existed: false,
            limit: None,
            offset: None,
        },
    )
    .await
    .expect("broken links should be listed");
    let mut titles = output
        .broken_links
        .iter()
        .filter(|entry| entry.target_slug == "batched-target")
        .map(|entry| entry.from_page_title.as_str())
        .collect::<Vec<_>>();
    titles.sort_unstable();
    assert_eq!(
        titles,
        ["Title of batched-source-a", "Title of batched-source-b"],
    );
    runner.teardown().await;
}

#[tokio::test]
async fn listed_drafts_follow_page_scoped_roles() {
    let (mut runner, site_id) = setup().await;
    let ctx = runner.context();
    let author = common::create_verified_user(
        ctx,
        CreateUser {
            user_type: UserType::Regular,
            name: "Batched Draft Author".to_owned(),
            email: "batched-draft-author@example.invalid".to_owned(),
            locales: vec!["en".to_owned()],
            password: common::generate_test_password(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("author should be created")
    .user_id;
    let own = create_page(ctx, site_id, "batched-secret:own", "Own").await;
    let other = create_page(ctx, site_id, "batched-secret:other", "Other").await;
    let open = create_page(ctx, site_id, "batched-open", "Open").await;
    let secret_category =
        CategoryService::get(ctx, site_id, Reference::from("batched-secret"))
            .await
            .expect("category should exist")
            .category_id;

    let role_id = RoleService::get(ctx, site_id, Reference::from("page-author"))
        .await
        .expect("page author role should exist")
        .role_id;
    role_permission::ActiveModel {
        role_id: Set(role_id),
        site_id: Set(site_id),
        resource_type: Set(Resource::Page),
        resource_category_id: Set(Some(secret_category)),
        action: Set(Action::View),
        ..Default::default()
    }
    .insert(ctx.transaction())
    .await
    .expect("page authors should be granted the category");
    RelationService::create_site_member(
        ctx,
        CreateSiteMember {
            site_id,
            user_id: author,
            metadata: SiteMemberData {
                accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
            },
            created_by: SYSTEM_USER_ID,
        },
        common::IP_ADDRESS,
    )
    .await
    .expect("author should join the site");
    RelationService::set_page_attributions(
        ctx,
        SetPageAttributions {
            site_id,
            page: Reference::Id(own),
            updated_by: SYSTEM_USER_ID,
            attributions: vec![PageAttributionEntry {
                user_id: author,
                metadata: PageAttributionMetadata {
                    attribution_type: PageAttributionKind::Author,
                    attribution_date: date!(2026 - 01 - 01),
                },
            }],
        },
    )
    .await
    .expect("author should be attributed");

    for (page_id, slug) in [
        (Some(own), "batched-secret:own"),
        (Some(other), "batched-secret:other"),
        (Some(open), "batched-open"),
        (None, "batched-secret:absent"),
        (None, "batched-absent"),
    ] {
        page_draft::ActiveModel {
            site_id: Set(site_id),
            page_id: Set(page_id),
            user_id: Set(ADMIN_USER_ID),
            slug: Set(slug.to_owned()),
            title: Set("Draft".to_owned()),
            wikitext: Set("Draft".to_owned()),
            comments: Set(String::new()),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .expect("draft should be saved");
    }

    for (viewer, expected) in [
        (None, vec!["batched-absent", "batched-open"]),
        (
            Some(author),
            vec!["batched-absent", "batched-open", "batched-secret:own"],
        ),
    ] {
        runner.set_request_context(viewed_by(viewer, site_id));
        let mut slugs =
            PageDraftService::list(runner.context(), site_id, PageDraftPageType::All)
                .await
                .expect("drafts should be listed")
                .into_iter()
                .map(|draft| draft.slug)
                .collect::<Vec<_>>();
        slugs.sort_unstable();
        assert_eq!(slugs, expected, "viewer {viewer:?}");
    }
    runner.teardown().await;
}

#[tokio::test]
async fn tls_checks_match_custom_domains_and_live_sites() {
    let (runner, site_id) = setup().await;
    let ctx = runner.context();
    for (domain, www_redirect) in [("batched.example", true), ("plain.example", false)] {
        DomainService::create_custom(
            ctx,
            CreateCustomDomain {
                domain: domain.to_owned(),
                site_id,
                www_redirect,
            },
        )
        .await
        .expect("custom domain should be created");
    }

    let main_domain = &ctx.config().main_domain;
    for (domain, reason) in [
        ("Batched.Example.".to_owned(), "custom_domain"),
        ("www.batched.example".to_owned(), "custom_domain_www"),
        ("www.plain.example".to_owned(), "unregistered_domain"),
        (format!("{SITE_SLUG}{main_domain}"), "canonical_site_domain"),
        (
            format!("www.{SITE_SLUG}{main_domain}"),
            "canonical_site_domain",
        ),
        (
            format!("batched-no-such-site{main_domain}"),
            "unregistered_domain",
        ),
    ] {
        let result = DomainService::check_domain_for_tls(ctx, &domain)
            .await
            .expect("domain should be checked");
        assert_eq!(result.reason, reason, "{domain}");
    }
    runner.teardown().await;
}
