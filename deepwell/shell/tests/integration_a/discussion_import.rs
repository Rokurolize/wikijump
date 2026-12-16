use crate::common;
use crate::common::TestRunner;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::prelude::ErrorType;
use deepwell::models::{forum_post, forum_post_revision, page, user, wikidot_user};
use deepwell::services::{RequestContext, TextService};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, Statement,
    Value,
};
use serde_json::{Value as JsonValue, json};
use uuid::Uuid;

async fn fixture(runner: &mut TestRunner) -> JsonValue {
    let site_id = run_endpoint!(runner, site_get, json!({"site":"test"}))
        .unwrap()
        .site
        .site_id;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        site_id: Some(site_id),
        ..Default::default()
    });
    let tag = Uuid::new_v4();
    let page = run_endpoint!(
        runner,
        page_create,
        json!({"site_id":site_id,"wikitext":"Imported discussion fixture","title":"Imported discussion fixture","alt_title":null,"slug":format!("discussion-import-{tag}"),"layout":"wikidot","revision_comments":"fixture","user_id":ADMIN_USER_ID,"bypass_filter":true,"ip_address":common::IP_ADDRESS})
    );
    let db = runner.context().transaction();
    db.execute_raw(Statement::from_sql_and_values(
        db.get_database_backend(),
        "UPDATE page SET from_wikidot=true WHERE page_id=$1",
        [Value::from(page.page_id)],
    ))
    .await
    .unwrap();
    let import=db.query_one_raw(Statement::from_sql_and_values(db.get_database_backend(),"INSERT INTO wikidot_corpus_import_run(site_id,source_branch,source_site,manifest_sha256,manifest_row_count,complete_inventory,state) VALUES($1,'en','source-site',decode(repeat('ab',32),'hex'),1,false,'done') RETURNING import_run_id",[Value::from(site_id)])).await.unwrap().unwrap().try_get::<i64>("","import_run_id").unwrap();
    db.execute_raw(Statement::from_sql_and_values(db.get_database_backend(),"INSERT INTO wikidot_page_snapshot(page_id,source_branch,source_site,source_entity_id,source_fullname,source_created_at,source_updated_at,source_revision_count,imported_rating,comments,source_sha256,meta_sha256,meta_json,last_import_run_id) VALUES($1,'en','source-site',$2::uuid,$4,NOW(),NOW(),1,0,2,decode(repeat('ab',32),'hex'),decode(repeat('cd',32),'hex'),'{}',$3)",[Value::from(page.page_id),Value::from(tag.to_string()),Value::from(import),Value::from(format!("ordinary-page-{tag}"))])).await.unwrap();
    let first = 40_000_000
        + i64::from(
            u32::from_be_bytes(tag.as_bytes()[..4].try_into().unwrap()) % 1_000_000,
        ) * 10;
    json!({"site_id":site_id,"page_id":page.page_id,"source":{
        "site":"source-site","fullname":format!("ordinary-page-{tag}"),"reference":format!("https://source-site.wikidot.com/forum/t-{}/example",first+2),"evidence_sha256":"a".repeat(64),"observed_at":"2026-10-12T00:00:00Z",
        "category":{"id":first+1,"name":"Pages","description":"Page discussions","group_name":format!("Imported {tag}"),"group_description":"","group_visible":true,"group_sort_index":0,"sort_index":0},
        "thread":{"id":first+2,"title":"Example","description":"Page discussion","created_at":"2026-01-01T00:00:00Z","creator":{"type":"system"},"post_count":2},
        "actors":[{"id":first,"name":"Observed User","slug":format!("observed-{tag}")}],
        "posts":[{"id":first+3,"parent_id":null,"user_id":first,"created_at":"2026-01-01T00:00:00Z","edit":null,"title":"Root","wikitext":format!("Thanks [[user old-{tag}]]"),"referenced_user_ids":[first],"observed_users":[{"id":first,"name":"Old User","slug":format!("old-{tag}"),"avatar_url":null}]},
            {"id":first+4,"parent_id":first+3,"user_id":first,"created_at":"2026-01-02T00:00:00Z","edit":{"user_id":first,"created_at":"2026-01-03T00:00:00Z"},"title":"Reply","wikitext":"Original reply","referenced_user_ids":[]}]
    }})
}

#[tokio::test]
async fn discussion_import_checks_profile_and_observed_slug_owners_before_writes() {
    let mut runner = TestRunner::setup().await;
    let matching = fixture(&mut runner).await;
    let owner = matching["source"]["actors"][0]["id"].as_i64().unwrap();
    let slug = matching["source"]["actors"][0]["slug"].as_str().unwrap();
    let mut incoming = fixture(&mut runner).await;
    let actor = incoming["source"]["actors"][0]["id"].as_i64().unwrap();
    let db = runner.context().transaction();
    db.execute_raw(Statement::from_sql_and_values(
        db.get_database_backend(),
        "WITH imported AS (INSERT INTO known_user(user_id) VALUES ($1) RETURNING user_id)
         INSERT INTO wikidot_user(user_id, created_at, fetched_at, is_deleted, name, slug, karma, is_pro)
         SELECT user_id, '2025-01-01', '2025-01-02', false, 'Observed User', $2, 0, false FROM imported",
        [Value::from(owner), Value::from(slug)],
    )).await.unwrap();

    let original_slug = incoming["source"]["actors"][0]["slug"].take();
    incoming["source"]["actors"][0]["slug"] = json!(slug);
    let error = run_endpoint_err!(runner, import_wikidot_discussion, incoming.clone());
    assert_eq!(
        extract_error!(error, ErrorType::DatabaseImport)
            .unwrap()
            .message,
        "source actor slug already belongs to a different Wikidot user ID"
    );
    assert!(
        deepwell::models::known_user::Entity::find_by_id(actor)
            .one(db)
            .await
            .unwrap()
            .is_none()
    );

    let imported = run_endpoint!(runner, import_wikidot_discussion, matching);
    assert!(imported.actors_missing_profiles.is_empty());
    incoming["source"]["category"]["group_sort_index"] = json!(1);
    incoming["source"]["actors"][0]["slug"] = original_slug.clone();
    let fresh = run_endpoint!(runner, import_wikidot_discussion, incoming);
    assert_eq!(fresh.actors_missing_profiles.len(), 1);
    assert_eq!(fresh.actors_missing_profiles[0].user_id, actor);

    let mut other = fixture(&mut runner).await;
    other["source"]["actors"][0]["slug"] = original_slug;
    let error = run_endpoint_err!(runner, import_wikidot_discussion, other);
    assert_eq!(
        extract_error!(error, ErrorType::DatabaseImport)
            .unwrap()
            .message,
        "source actor slug already belongs to a different Wikidot user ID"
    );
    runner.teardown().await;
}

#[tokio::test]
async fn imported_discussion_preserves_ids_appends_revisions_and_creates_no_account() {
    let mut runner = TestRunner::setup().await;
    let mut input = fixture(&mut runner).await;
    let source = &input["source"];
    let actor = source["actors"][0]["id"].as_i64().unwrap();
    let root = source["posts"][0]["id"].as_i64().unwrap();
    let reply = source["posts"][1]["id"].as_i64().unwrap();
    let first = run_endpoint!(runner, import_wikidot_discussion, input.clone());
    assert!(first.created_thread);
    assert_eq!(first.created_posts, 2);
    assert_eq!(first.created_revisions, 2);
    assert!(!first.unchanged);
    assert!(
        user::Entity::find_by_id(actor)
            .one(runner.context().transaction())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        wikidot_user::Entity::find_by_id(actor as i32)
            .one(runner.context().transaction())
            .await
            .unwrap()
            .is_none()
    );
    let imported = page::Entity::find_by_id(input["page_id"].as_i64().unwrap())
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(imported.discussion_thread_id, Some(first.forum_thread_id));
    let root_post = forum_post::Entity::find_by_id(root)
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();
    let root_revision =
        forum_post_revision::Entity::find_by_id(root_post.latest_revision_id.unwrap())
            .one(runner.context().transaction())
            .await
            .unwrap()
            .unwrap();
    let html = TextService::get(runner.context(), &root_revision.compiled_html_hash)
        .await
        .unwrap();
    assert!(html.contains("Old User"));
    assert!(!html.contains("Observed User"));
    assert!(html.contains("printuser"));
    assert!(!html.contains("user does not exist"));
    // The root post dates to 2026-01-01, before the September https
    // transition, so its reconstructed profile link keeps http (#2380).
    let root_slug = source["posts"][0]["observed_users"][0]["slug"]
        .as_str()
        .unwrap();
    assert!(html.contains(&format!("http://www.wikidot.com/user:info/{root_slug}")));
    let post = forum_post::Entity::find_by_id(reply)
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(post.parent_post_id, Some(root));
    let db = runner.context().transaction();
    let source_edit = db.query_one_raw(Statement::from_sql_and_values(db.get_database_backend(),"SELECT source_has_edit FROM wikidot_discussion_post_snapshot WHERE forum_post_id=$1",[Value::from(reply)])).await.unwrap().unwrap().try_get::<bool>("","source_has_edit").unwrap();
    assert!(source_edit);
    let source_display = db
        .query_one_raw(Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT name FROM wikidot_display_user WHERE user_id=$1",
            [Value::from(actor)],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get::<String>("", "name")
        .unwrap();
    assert_eq!(source_display, "Observed User");
    let original_revision = post.latest_revision_id.unwrap();
    let second = run_endpoint!(runner, import_wikidot_discussion, input.clone());
    assert_eq!(second.import_run_id, first.import_run_id);
    assert!(second.unchanged);
    assert_eq!(second.created_revisions, 0);
    input["source"]["observed_at"] = json!("2026-10-12T01:00:00Z");
    input["source"]["posts"][1]["wikitext"] = json!("Updated reply");
    input["source"]["posts"][1]["edit"]["created_at"] = json!("2026-10-12T00:30:00Z");
    input["source"]["category"]["description"] = json!("Updated source description");
    let changed = run_endpoint!(runner, import_wikidot_discussion, input.clone());
    assert_eq!(changed.created_posts, 0);
    assert_eq!(changed.created_revisions, 1);
    assert!(!changed.unchanged);
    assert!(
        forum_post_revision::Entity::find_by_id(original_revision)
            .one(runner.context().transaction())
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        forum_post_revision::Entity::find()
            .filter(forum_post_revision::Column::ForumPostId.eq(reply))
            .count(runner.context().transaction())
            .await
            .unwrap(),
        2
    );
    input["source"]["observed_at"] = json!("2026-10-11T00:00:00Z");
    let _ = run_endpoint_err!(runner, import_wikidot_discussion, input.clone());
    runner.set_request_context(RequestContext::default());
    let _ = run_endpoint_err!(runner, import_wikidot_discussion, input);
    runner.teardown().await;
}

#[tokio::test]
async fn imported_discussion_user_links_follow_source_revision_scheme() {
    // Post-transition and in-window revisions reconstruct with https
    // profile links; only pre-transition revisions keep http (#2380).
    // Before the fix every revision rendered http, so the https cases
    // below fail on the old code.
    for (created_at, expect_https) in [
        ("2026-10-01T00:00:00Z", true),
        ("2026-09-21T18:00:00Z", true),
        ("2026-09-21T15:57:59Z", false),
    ] {
        let mut runner = TestRunner::setup().await;
        let mut input = fixture(&mut runner).await;
        input["source"]["posts"][0]["created_at"] = json!(created_at);
        let slug = input["source"]["posts"][0]["observed_users"][0]["slug"]
            .as_str()
            .unwrap()
            .to_owned();
        let imported = run_endpoint!(runner, import_wikidot_discussion, input.clone());
        assert_eq!(imported.created_revisions, 2);
        let root_id = input["source"]["posts"][0]["id"].as_i64().unwrap();
        let root_post = forum_post::Entity::find_by_id(root_id)
            .one(runner.context().transaction())
            .await
            .unwrap()
            .unwrap();
        let root_revision = forum_post_revision::Entity::find_by_id(
            root_post.latest_revision_id.unwrap(),
        )
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();
        let html = TextService::get(runner.context(), &root_revision.compiled_html_hash)
            .await
            .unwrap();
        if expect_https {
            assert!(
                html.contains(&format!("https://www.wikidot.com/user:info/{slug}")),
                "post created at {created_at} must reconstruct with https links"
            );
            assert!(
                !html.contains("http://www.wikidot.com/user:info/"),
                "post created at {created_at} must not keep http links"
            );
        } else {
            assert!(
                html.contains(&format!("http://www.wikidot.com/user:info/{slug}")),
                "post created at {created_at} must keep http links"
            );
        }
        runner.teardown().await;
    }
}

#[tokio::test]
async fn discussion_import_rejects_foreign_threads_and_incomplete_graph_before_identity_writes()
 {
    let mut runner = TestRunner::setup().await;
    let first = fixture(&mut runner).await;
    let imported = run_endpoint!(runner, import_wikidot_discussion, first.clone());
    let mut second = fixture(&mut runner).await;
    let actor = second["source"]["actors"][0]["id"].as_i64().unwrap();
    second["source"]["thread"]["id"] = json!(imported.forum_thread_id);
    second["source"]["category"]["id"] = first["source"]["category"]["id"].clone();
    second["source"]["reference"] = json!(format!(
        "https://source-site.wikidot.com/forum/t-{}/example",
        imported.forum_thread_id
    ));
    let _ = run_endpoint_err!(runner, import_wikidot_discussion, second.clone());
    assert!(
        deepwell::models::known_user::Entity::find_by_id(actor)
            .one(runner.context().transaction())
            .await
            .unwrap()
            .is_none()
    );
    let page = page::Entity::find_by_id(second["page_id"].as_i64().unwrap())
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();
    assert!(page.discussion_thread_id.is_none());
    second["source"]["posts"][1]["parent_id"] = json!(999999999);
    let _ = run_endpoint_err!(runner, import_wikidot_discussion, second.clone());
    assert!(
        deepwell::models::known_user::Entity::find_by_id(actor)
            .one(runner.context().transaction())
            .await
            .unwrap()
            .is_none()
    );
    runner.teardown().await;
}

#[tokio::test]
async fn forum_graph_renders_initial_and_edited_revisions_with_thread_coordinates() {
    let mut runner = TestRunner::setup().await;
    let input = fixture(&mut runner).await;
    let src = &input["source"];
    let cat = &src["category"];
    let thread = &src["thread"];
    let post = &src["posts"][0];
    let mut graph = json!({
        "site_id":input["site_id"], "source_site":src["site"],
        "reference":src["reference"], "observed_at":src["observed_at"],
        "groups":[{"name":cat["group_name"],"sort_index":0}],
        "categories":[{"id":cat["id"],"group_name":cat["group_name"],"name":"Pages",
            "sort_index":0,"per_page_discussion":true}],
        "threads":[{"id":thread["id"],"category_id":cat["id"],"page_id":input["page_id"],
            "title":"Example","created_at":thread["created_at"],"creator":thread["creator"]}],
        "actors":src["actors"],
        "posts":[{"id":post["id"],"thread_id":thread["id"],"user_id":post["user_id"],
            "created_at":post["created_at"],"wikitext":"Initial"}]
    });
    for (number, text) in ["Initial", "Updated"].into_iter().enumerate() {
        graph["posts"][0]["wikitext"] = json!(text);
        let result = run_endpoint!(runner, import_wikidot_forum, graph.clone());
        assert_eq!(result.post_revisions_created, 1);
        let saved = forum_post::Entity::find_by_id(post["id"].as_i64().unwrap())
            .one(runner.context().transaction())
            .await
            .unwrap()
            .unwrap();
        let revision =
            forum_post_revision::Entity::find_by_id(saved.latest_revision_id.unwrap())
                .one(runner.context().transaction())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(revision.revision_number, number as i32);
        assert_eq!(revision.forum_thread_id, saved.forum_thread_id);
        assert_eq!(revision.forum_category_id, saved.forum_category_id);
        assert_eq!(revision.forum_group_id, saved.forum_group_id);
        let html = TextService::get(runner.context(), &revision.compiled_html_hash)
            .await
            .unwrap();
        assert!(html.contains(text));
    }
    let unchanged = run_endpoint!(runner, import_wikidot_forum, graph);
    assert_eq!(unchanged.post_revisions_created, 0);
}
