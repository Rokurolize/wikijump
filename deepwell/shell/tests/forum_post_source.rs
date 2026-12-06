/*
 * tests/forum_post_source.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::services::forum::{CreateForumCategory, CreateForumGroup};
use deepwell::services::forum_post::{CreateForumPost, DeleteForumPost};
use deepwell::services::forum_thread::CreateForumThread;
use deepwell::services::{
    ForumPostService, ForumService, ForumThreadService, PageService, RequestContext,
};
use deepwell::types::Reference;
use serde_json::json;

async fn test_site_id(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({"site": "test"}))
        .expect("seeded test site should exist")
        .site
        .site_id
}

async fn create_category(runner: &TestRunner, site_id: i64) -> i64 {
    let group = ForumService::create_group(
        runner.context(),
        CreateForumGroup {
            site_id,
            user_id: ADMIN_USER_ID,
            name: "Forum post source group".to_owned(),
            description: String::new(),
            visible: true,
            sort_index: None,
            from_wikidot: false,
        },
    )
    .await
    .expect("forum group fixture should be created");
    ForumService::create_category(
        runner.context(),
        CreateForumCategory {
            forum_group_id: group.forum_group_id,
            user_id: ADMIN_USER_ID,
            name: "Forum post source category".to_owned(),
            description: String::new(),
            sort_index: None,
            max_nest_level: Some(3),
            per_page_discussion: Some(false),
            layout: None,
            from_wikidot: false,
        },
    )
    .await
    .expect("forum category fixture should be created")
    .forum_category_id
}

async fn create_post(
    runner: &TestRunner,
    category_id: i64,
    page_id: Option<i64>,
    title: &str,
    wikitext: &str,
) -> deepwell::services::forum_post::CreateForumPostOutput {
    let thread = ForumThreadService::create(
        runner.context(),
        CreateForumThread {
            forum_category_id: category_id,
            user_id: ADMIN_USER_ID,
            associated_page_id: page_id,
            title: format!("{title} thread"),
            description: String::new(),
            sticky: false,
            from_wikidot: false,
        },
    )
    .await
    .expect("forum thread fixture should be created");
    ForumPostService::create(
        runner.context(),
        CreateForumPost {
            forum_thread_id: thread.forum_thread_id,
            parent_post_id: None,
            user_id: ADMIN_USER_ID,
            title: title.to_owned(),
            wikitext: wikitext.to_owned(),
            comments: "create forum post source fixture".to_owned(),
            from_wikidot: false,
        },
    )
    .await
    .expect("forum post fixture should be created")
}

#[tokio::test]
async fn forum_post_source_returns_latest_wikitext_without_edit_permission() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    let category_id = create_category(&runner, site_id).await;
    let post = create_post(
        &runner,
        category_id,
        None,
        "Standalone source post",
        "raw **standalone** source\n[[toc]]",
    )
    .await;

    runner.set_request_context(RequestContext {
        user_id: None,
        site_id: Some(site_id),
        ..Default::default()
    });
    let source = run_endpoint!(
        runner,
        forum_post_source_get,
        json!({"site_id": site_id, "forum_post_id": post.forum_post_id})
    )
    .expect("anonymous users should read a visible standalone thread post source");
    let source =
        serde_json::to_value(source).expect("forum post source should serialize");
    assert_eq!(source["forum_post_id"], json!(post.forum_post_id));
    assert_eq!(source["revision_id"], json!(post.forum_post_revision_id));
    assert_eq!(source["title"], json!("Standalone source post"));
    assert_eq!(
        source["content"],
        json!("raw **standalone** source\n[[toc]]")
    );
}

#[tokio::test]
async fn forum_post_source_matches_thread_view_permission_and_deleted_posts() {
    let mut runner = TestRunner::setup().await;
    let site_id = test_site_id(&runner).await;
    let category_id = create_category(&runner, site_id).await;
    let admin_page = PageService::get_optional(
        runner.context(),
        site_id,
        Reference::Slug("_admin".into()),
    )
    .await
    .expect("admin page lookup should run")
    .expect("seeded admin page should exist");
    let post = create_post(
        &runner,
        category_id,
        Some(admin_page.page_id),
        "Restricted source post",
        "restricted raw source",
    )
    .await;

    runner.set_request_context(RequestContext {
        user_id: None,
        site_id: Some(site_id),
        ..Default::default()
    });
    let anonymous_source = run_endpoint!(
        runner,
        forum_post_source_get,
        json!({"site_id": site_id, "forum_post_id": post.forum_post_id})
    );
    assert!(
        anonymous_source.is_none(),
        "anonymous users must not read a post behind the reserved admin page"
    );

    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        ..Default::default()
    });
    let admin_source = run_endpoint!(
        runner,
        forum_post_source_get,
        json!({"site_id": site_id, "forum_post_id": post.forum_post_id})
    );
    assert!(admin_source.is_some());

    ForumPostService::delete(
        runner.context(),
        DeleteForumPost {
            forum_post_id: post.forum_post_id,
            user_id: ADMIN_USER_ID,
        },
    )
    .await
    .expect("forum post fixture should be deleted");
    let deleted_source = run_endpoint!(
        runner,
        forum_post_source_get,
        json!({"site_id": site_id, "forum_post_id": post.forum_post_id})
    );
    assert!(deleted_source.is_none());
}
