use crate::common::{IP_ADDRESS, TestRunner};
use cuid2::cuid;
use deepwell::constants::ADMIN_USER_ID;
use deepwell::error::ErrorType;
use deepwell::services::RequestContext;
use deepwell::services::user_contributions::UserContributionKind;
use deepwell::types::Reference;
use sea_orm::ConnectionTrait;
use serde_json::json;
use std::borrow::Cow;

struct Pages {
    site_id: i64,
    page_ids: Vec<i64>,
    revision_ids: Vec<i64>,
    slugs: Vec<String>,
}

async fn create_pages(runner: &mut TestRunner, count: usize) -> Pages {
    let site_id = run_endpoint!(runner, site_get, json!({"site": "scp-wiki"}))
        .expect("seeded site should exist")
        .site
        .site_id;
    let mut pages = Pages {
        site_id,
        page_ids: Vec::new(),
        revision_ids: Vec::new(),
        slugs: Vec::new(),
    };
    for _ in 0..count {
        let slug = format!("reading-list-{}", cuid());
        runner.set_request_context(RequestContext {
            session: None,
            user_id: Some(ADMIN_USER_ID),
            site_id: Some(site_id),
            page_reference: Some(Reference::Slug(Cow::Owned(slug.clone()))),
        });
        let created = run_endpoint!(
            runner,
            page_create,
            json!({
                "site_id": site_id,
                "wikitext": "reading list fixture",
                "title": slug,
                "alt_title": null,
                "slug": slug,
                "layout": "wikidot",
                "revision_comments": "create reading list fixture",
                "user_id": ADMIN_USER_ID,
                "ip_address": IP_ADDRESS,
            }),
        );
        pages.page_ids.push(created.page_id);
        pages.revision_ids.push(created.revision_id);
        pages.slugs.push(slug);
    }
    pages
}

async fn read_later_order(runner: &TestRunner) -> Vec<(i64, i32)> {
    run_endpoint!(runner, read_later_list, json!({"user_id": ADMIN_USER_ID}))
        .items
        .into_iter()
        .map(|item| (item.page_id, item.position))
        .collect()
}

#[tokio::test]
async fn read_later_positions_stay_contiguous_through_every_change() {
    let mut runner = TestRunner::setup().await;
    let pages = create_pages(&mut runner, 3).await;
    let [first, second, third] = pages.page_ids[..] else {
        panic!("three pages should exist");
    };

    for page_id in [first, second, third] {
        run_endpoint!(
            runner,
            read_later_add,
            json!({"user_id": ADMIN_USER_ID, "page_id": page_id}),
        );
    }
    assert_eq!(
        read_later_order(&runner).await,
        [(first, 0), (second, 1), (third, 2)],
    );

    run_endpoint!(
        runner,
        read_later_reorder,
        json!({"user_id": ADMIN_USER_ID, "page_ids": [third]}),
    );
    assert_eq!(
        read_later_order(&runner).await,
        [(third, 0), (first, 1), (second, 2)],
    );

    run_endpoint!(
        runner,
        read_later_move,
        json!({"user_id": ADMIN_USER_ID, "page_id": third, "position": 1}),
    );
    assert_eq!(
        read_later_order(&runner).await,
        [(first, 0), (third, 1), (second, 2)],
    );

    let moved = run_endpoint!(
        runner,
        read_later_add,
        json!({"user_id": ADMIN_USER_ID, "page_id": second, "position": 0}),
    );
    assert_eq!(moved.position, 0);

    let removed = run_endpoint!(
        runner,
        read_later_remove,
        json!({"user_id": ADMIN_USER_ID, "page_id": first}),
    );
    assert_eq!(removed.remaining_count, 2);
    assert_eq!(read_later_order(&runner).await, [(second, 0), (third, 1)],);
}

#[tokio::test]
async fn read_history_counts_reads_and_reports_unread_revisions() {
    let mut runner = TestRunner::setup().await;
    let pages = create_pages(&mut runner, 3).await;
    let [first, second, unread] = pages.page_ids[..] else {
        panic!("three pages should exist");
    };

    let mark = |page_id: i64, revision_id: Option<i64>| {
        json!({
            "user_id": ADMIN_USER_ID,
            "site_id": pages.site_id,
            "page_id": page_id,
            "revision_id": revision_id,
        })
    };
    let created = run_endpoint!(
        runner,
        read_history_mark,
        mark(first, Some(pages.revision_ids[0])),
    );
    assert_eq!(created.read_count, 1);
    assert_eq!(created.page_slug, pages.slugs[0]);
    run_endpoint!(
        runner,
        read_history_mark,
        mark(second, Some(pages.revision_ids[0])),
    );
    let repeated = run_endpoint!(runner, read_history_mark, mark(first, None));
    assert_eq!(repeated.read_history_id, created.read_history_id);
    assert_eq!(repeated.read_count, 2);
    assert_eq!(repeated.last_read_revision_id, Some(pages.revision_ids[0]));
    assert_eq!(repeated.first_read_at, created.first_read_at);
    assert!(repeated.last_read_at > created.last_read_at);

    let mut elsewhere = mark(first, None);
    elsewhere["site_id"] = json!(pages.site_id + 1_000_000);
    let error = run_endpoint_err!(runner, read_history_mark, elsewhere);
    assert_eq!(error.error_type, ErrorType::PageNotFound);

    let listed = run_endpoint!(
        runner,
        read_history_list,
        json!({"user_id": ADMIN_USER_ID, "site_id": pages.site_id, "limit": 1}),
    );
    assert_eq!(listed.items, [repeated]);
    assert_eq!(listed.total_count, 2);
    assert!(listed.has_more);
    let past_end = run_endpoint!(
        runner,
        read_history_list,
        json!({"user_id": ADMIN_USER_ID, "offset": 5}),
    );
    assert!(past_end.items.is_empty());
    assert_eq!(past_end.total_count, 2);

    let checked = run_endpoint!(
        runner,
        read_history_check,
        json!({"user_id": ADMIN_USER_ID, "page_ids": [unread, second, first]}),
    );
    let statuses: Vec<(i64, bool, bool)> = checked
        .statuses
        .iter()
        .map(|status| (status.page_id, status.has_read, status.has_unread_updates))
        .collect();
    assert_eq!(
        statuses,
        [
            (unread, false, false),
            (second, true, true),
            (first, true, false),
        ],
    );
}

#[tokio::test]
async fn contributions_page_through_the_newest_revisions_with_a_full_total() {
    let mut runner = TestRunner::setup().await;
    let pages = create_pages(&mut runner, 3).await;
    let [first, second, third] = pages.revision_ids[..] else {
        panic!("three revisions should exist");
    };
    runner
        .context()
        .transaction()
        .execute_unprepared(&format!(
            "UPDATE page_revision
             SET created_at = '2100-01-01T00:00:00Z'::TIMESTAMPTZ
                + (revision_id - {first}) * INTERVAL '1 day'
             WHERE revision_id IN ({first}, {second}, {third})",
        ))
        .await
        .expect("revision dates should be set");
    let created_after = "2100-01-01T00:00:00Z";

    let newest = run_endpoint!(
        runner,
        user_contributions_list,
        json!({"user_id": ADMIN_USER_ID, "created_after": created_after, "limit": 2}),
    );
    assert_eq!(newest.total_count, 3);
    assert!(newest.has_more);
    assert!(
        newest
            .items
            .iter()
            .all(|item| item.kind == UserContributionKind::PageRevision),
    );
    let newest_ids: Vec<i64> = newest
        .items
        .iter()
        .map(|item| item.contribution_id)
        .collect();
    assert_eq!(newest_ids, [third, second]);

    let oldest = run_endpoint!(
        runner,
        user_contributions_list,
        json!({
            "user_id": ADMIN_USER_ID,
            "created_after": created_after,
            "sort_order": "oldest_first",
            "offset": 2,
        }),
    );
    assert_eq!(oldest.total_count, 3);
    assert!(!oldest.has_more);
    assert_eq!(oldest.items[0].contribution_id, third);

    let searched = run_endpoint!(
        runner,
        user_contributions_list,
        json!({"user_id": ADMIN_USER_ID, "query": pages.slugs[1]}),
    );
    assert_eq!(searched.total_count, 1);
    assert_eq!(searched.items[0].page_id, Some(pages.page_ids[1]));
}
