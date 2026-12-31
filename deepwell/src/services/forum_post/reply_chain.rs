/*
 * services/forum_post/reply_chain.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_post::{Entity as ForumPost, Model as ForumPostModel};
use crate::services::ServiceContext;
use sea_orm::{ConnectionTrait, EntityTrait, Statement, Value};

/// The post and the posts it replies to, nearest first, at most `limit` of them.
///
/// Soft-deleted posts are included, because they remain part of the reply tree.
pub(in crate::services) async fn load_reply_chain(
    ctx: &ServiceContext<'_>,
    forum_post_id: i64,
    limit: usize,
) -> Result<Vec<ForumPostModel>> {
    let make_error = || {
        Error::new(
            format!("failed to load the reply chain of forum post ID {forum_post_id}"),
            ErrorType::ForumPost,
        )
    };
    let limit = i64::try_from(limit).or_raise(make_error)?;
    let txn = ctx.transaction();
    ForumPost::find()
        .from_raw_sql(Statement::from_sql_and_values(
            txn.get_database_backend(),
            r#"
WITH RECURSIVE reply_chain AS (
    SELECT forum_post.*, 1::BIGINT AS distance
    FROM forum_post
    WHERE forum_post.forum_post_id = $1
    UNION ALL
    SELECT parent.*, reply_chain.distance + 1
    FROM reply_chain
    JOIN forum_post parent ON parent.forum_post_id = reply_chain.parent_post_id
    WHERE reply_chain.distance < $2
)
SELECT * FROM reply_chain ORDER BY distance ASC
            "#,
            [Value::from(forum_post_id), Value::from(limit)],
        ))
        .all(txn)
        .await
        .or_raise(make_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait};

    #[tokio::test]
    async fn the_chain_is_bounded_and_failures_are_reported() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<ForumPostModel>::new()])
            .append_query_errors([DbErr::Custom("offline".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        assert!(load_reply_chain(&ctx, 7, 64).await.unwrap().is_empty());
        let error = load_reply_chain(&ctx, 7, 64).await.unwrap_err();
        assert_eq!(error.error_type, ErrorType::ForumPost);
        drop(ctx);
        transaction.commit().await.unwrap();

        let log = database.into_transaction_log();
        let sql = log[0].statements()[1].to_string();
        assert!(sql.contains("forum_post.forum_post_id = 7"), "{sql}");
        assert!(sql.contains("reply_chain.distance < 64"), "{sql}");
    }
}
