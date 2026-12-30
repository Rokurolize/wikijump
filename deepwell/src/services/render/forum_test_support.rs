/*
 * services/render/forum_test_support.rs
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

use super::wikidot_site;
use crate::hash::k12_hash;
use crate::models::text;
use crate::services::ServiceContext;
use crate::services::context::test_state::state_with_redis_reply;
use crate::types::{Action, Permission, Resource};
use sea_orm::{DbBackend, IntoMockRow, MockDatabase, MockRow, TransactionTrait, Value};
use std::collections::{BTreeMap, HashSet};
use time::OffsetDateTime;

pub(super) type Row = BTreeMap<&'static str, Value>;

/// One thread of its own, with every column the forum candidate queries read.
pub(super) fn post_row(id: i64, body: &str) -> Row {
    let absent = || Value::String(None);
    BTreeMap::from([
        ("forum_post_id", id.into()),
        ("forum_thread_id", id.into()),
        ("forum_category_id", 1_i64.into()),
        ("forum_group_id", 1_i64.into()),
        ("page_id", Value::BigInt(None)),
        ("page_category_id", Value::BigInt(None)),
        ("page_slug", absent()),
        ("page_title", absent()),
        ("user_id", 1_i64.into()),
        ("author_user_id", 1_i64.into()),
        ("created_at", OffsetDateTime::UNIX_EPOCH.into()),
        ("title", "Post".into()),
        ("thread_title", "Thread".into()),
        ("description", "".into()),
        ("group_name", "Group".into()),
        ("category_name", "Category".into()),
        ("post_count", 1_i64.into()),
        (
            "compiled_html_hash",
            k12_hash(body.as_bytes()).to_vec().into(),
        ),
        ("wikidot_user_name", absent()),
        ("wikidot_user_slug", absent()),
        ("local_user_name", absent()),
        ("local_user_slug", absent()),
        ("author_wikidot_name", absent()),
        ("author_wikidot_slug", absent()),
        ("author_local_name", absent()),
        ("author_local_slug", absent()),
        ("forum_signature", absent()),
        ("guest_name", absent()),
        ("guest_email_md5", absent()),
    ])
}

pub(super) fn text_rows(bodies: &[&str]) -> Vec<MockRow> {
    bodies
        .iter()
        .map(|body| {
            text::Model {
                hash: k12_hash(body.as_bytes()).to_vec(),
                contents: (*body).to_owned(),
            }
            .into_mock_row()
        })
        .collect()
}

pub(super) fn rows(rows: impl IntoIterator<Item = Row>) -> Vec<MockRow> {
    rows.into_iter().map(IntoMockRow::into_mock_row).collect()
}

/// Runs `read` as an anonymous visitor of an open site, answering its queries
/// with `results` in order, and returns its value with the text queries it sent.
pub(super) async fn read_forum<T>(
    results: impl IntoIterator<Item = Vec<MockRow>>,
    read: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
) -> (T, Vec<String>) {
    let site = vec![wikidot_site("sample-site", None).into_mock_row()];
    let results = std::iter::once(site).chain(results);
    let (value, mut queries) = read_anonymously(results, read).await;
    queries.retain(|sql| sql.contains(r#"FROM "text""#));
    (value, queries)
}

/// [`read_forum`] with every query answered by `results` and returned.
pub(super) async fn read_anonymously<T>(
    results: impl IntoIterator<Item = Vec<MockRow>>,
    read: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
) -> (T, Vec<String>) {
    let site = wikidot_site("sample-site", None);
    let database = MockDatabase::new(DbBackend::Postgres)
        .append_query_results(results)
        .into_connection();
    let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    ctx.cache_site_by_id(1, &site);
    ctx.cache_user_permissions_without_page_roles(
        None,
        1,
        &HashSet::from([Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::View,
        }]),
    );
    let value = read(&ctx).await;
    drop(ctx);
    transaction.commit().await.unwrap();
    let queries = database
        .into_transaction_log()
        .iter()
        .flat_map(|transaction| transaction.statements())
        .map(ToString::to_string)
        .filter(|sql| sql.contains(" FROM "))
        .collect();
    (value, queries)
}
