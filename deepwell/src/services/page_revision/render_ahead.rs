/*
 * services/page_revision/render_ahead.rs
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

use super::service::PageRevisionService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{page, page_revision, text};
use crate::services::render::{CorpusRenderTrace, RenderPageOutput};
use crate::services::score::{ScoreService, ScoreValue};
use crate::services::{PageQueryService, PageService, ServiceContext};
use crate::types::PageId;
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use sea_orm::{
    ColumnTrait, DerivePartialModel, EntityTrait, FromQueryResult, QueryFilter,
};
use sea_orm::{ConnectionTrait, DatabaseTransaction, Statement, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

#[derive(Clone, Debug, DerivePartialModel)]
#[sea_orm(entity = "page::Entity")]
pub(crate) struct RenderPage {
    pub(crate) page_id: i64,
    pub(crate) site_id: i64,
    pub(crate) created_at: TimeDateTimeWithTimeZone,
    pub(crate) updated_at: Option<TimeDateTimeWithTimeZone>,
    pub(crate) deleted_at: Option<TimeDateTimeWithTimeZone>,
    pub(crate) latest_revision_id: Option<i64>,
    pub(crate) page_category_id: i64,
    pub(crate) layout: Option<String>,
    pub(crate) from_wikidot: bool,
}

impl From<page::Model> for RenderPage {
    fn from(model: page::Model) -> Self {
        Self {
            page_id: model.page_id,
            site_id: model.site_id,
            created_at: model.created_at,
            updated_at: model.updated_at,
            deleted_at: model.deleted_at,
            latest_revision_id: model.latest_revision_id,
            page_category_id: model.page_category_id,
            layout: model.layout,
            from_wikidot: model.from_wikidot,
        }
    }
}

#[derive(Debug, FromQueryResult)]
pub(crate) struct RenderRevision {
    pub(crate) revision_id: i64,
    pub(crate) page_id: i64,
    pub(crate) site_id: i64,
    pub(crate) user_id: i64,
    pub(crate) from_wikidot: bool,
    pub(crate) updated_at: Option<TimeDateTimeWithTimeZone>,
    pub(crate) wikitext_hash: Vec<u8>,
    pub(crate) title: String,
    pub(crate) alt_title: Option<String>,
    pub(crate) slug: String,
    pub(crate) tags: Vec<String>,
    pub(crate) preview: Option<String>,
    pub(crate) override_title: Option<String>,
    pub(crate) override_description: Option<String>,
}

impl From<page_revision::Model> for RenderRevision {
    fn from(model: page_revision::Model) -> Self {
        Self {
            revision_id: model.revision_id,
            page_id: model.page_id,
            site_id: model.site_id,
            user_id: model.user_id,
            from_wikidot: model.from_wikidot,
            updated_at: model.updated_at,
            wikitext_hash: model.wikitext_hash,
            title: model.title,
            alt_title: model.alt_title,
            slug: model.slug,
            tags: model.tags,
            preview: model.preview,
            override_title: model.override_title,
            override_description: model.override_description,
        }
    }
}

#[derive(Debug)]
pub(crate) struct RenderAheadInputs {
    pages: HashMap<i64, RenderPage>,
    revisions: HashMap<(i64, i64), Arc<RenderRevision>>,
    pub(crate) votes: BTreeMap<i64, i64>,
    pub(crate) scores: HashMap<i64, ScoreValue>,
    pub(crate) sources: HashMap<Vec<u8>, String>,
}

impl RenderAheadInputs {
    #[cfg(test)]
    pub(crate) fn for_rate_test(
        scores: HashMap<i64, ScoreValue>,
        votes: BTreeMap<i64, i64>,
    ) -> Self {
        Self {
            pages: HashMap::new(),
            revisions: HashMap::new(),
            votes,
            scores,
            sources: HashMap::new(),
        }
    }

    async fn load(ctx: &ServiceContext<'_>, ids: &[i64]) -> Result<Self> {
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                "failed to load render-ahead inputs",
                ErrorType::PageRevision,
            )
        };
        let pages = page::Entity::find()
            .filter(page::Column::PageId.is_in(ids.iter().copied()))
            .into_partial_model::<RenderPage>()
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|page| (page.page_id, page))
            .collect();
        let revisions =
            RenderRevision::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                "SELECT revision.* FROM page JOIN LATERAL (
                    SELECT revision_id, page_id, site_id, user_id, from_wikidot,
                        updated_at, wikitext_hash, title, alt_title, slug, tags,
                        preview, override_title, override_description
                    FROM page_revision
                    WHERE page_id = page.page_id AND site_id = page.site_id
                    ORDER BY revision_number DESC LIMIT 1
                ) revision ON TRUE WHERE page.page_id = ANY($1)",
                [ids.to_vec().into()],
            ))
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|row| ((row.site_id, row.page_id), Arc::new(row)))
            .collect::<HashMap<_, _>>();
        let sources = text::Entity::find()
            .filter(
                text::Column::Hash.is_in(
                    revisions
                        .values()
                        .map(|revision| revision.wikitext_hash.clone()),
                ),
            )
            .filter(sea_query::Expr::cust("octet_length(contents) <= 65536"))
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|text| (text.hash, text.contents))
            .collect();
        let scores = ScoreService::scores_bulk(ctx, ids)
            .await?
            .into_iter()
            .collect();
        Ok(Self {
            pages,
            revisions,
            scores,
            votes: PageQueryService::effective_vote_counts(ctx, ids).await?,
            sources,
        })
    }
}

impl PageService {
    pub(crate) async fn get_for_render(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        allow_deleted: bool,
    ) -> Result<RenderPage> {
        if let Some(page) = ctx
            .render_ahead_cache()
            .and_then(|batch| batch.inputs())
            .and_then(|inputs| inputs.pages.get(&page_id))
            && (allow_deleted || page.deleted_at.is_none())
        {
            return Ok(page.clone());
        }
        Ok(Self::get_direct(ctx, page_id, allow_deleted).await?.into())
    }
}

impl PageRevisionService {
    pub(crate) async fn latest_for_render(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
    ) -> Result<Arc<RenderRevision>> {
        if let Some(revision) = ctx
            .render_ahead_cache()
            .and_then(|batch| batch.inputs())
            .and_then(|inputs| inputs.revisions.get(&(site_id, page_id)))
        {
            return Ok(Arc::clone(revision));
        }
        let revision = Self::get_latest(ctx, site_id, page_id).await?;
        Ok(Arc::new(revision.into()))
    }

    pub(crate) async fn prepare_ahead_row(
        ctx: &ServiceContext<'_>,
        id: PageId,
        trace: Option<&CorpusRenderTrace>,
    ) -> Result<[Value; 11]> {
        let PageId {
            site_id,
            category_id,
            page_id,
        } = id;
        let make_error = || {
            Error::new(
                format!(
                    "failed to render ahead page ID {page_id} in category ID {category_id} on site ID {site_id}",
                ),
                ErrorType::PageRevision,
            )
        };

        if let Some(cache) = ctx.render_ahead_cache()
            && !cache.input_ids.is_empty()
        {
            cache
                .inputs
                .get_or_init(|| async {
                    RenderAheadInputs::load(ctx, &cache.input_ids).await.ok()
                })
                .await;
        }
        let revision = Self::latest_for_render(ctx, site_id, page_id)
            .await
            .or_raise(make_error)?;
        let fresh_render =
            Self::render_revision(ctx, id, &revision, revision.from_wikidot, trace)
                .await
                .or_raise(make_error)?;
        let rendered_revision_id = fresh_render.checked_revision_id();
        let RenderPageOutput {
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            compiled_at,
            compiled_generator,
            ..
        } = fresh_render.into_output();

        Ok([
            Value::from(rendered_revision_id),
            Value::from(site_id),
            Value::from(page_id),
            Value::from(revision.wikitext_hash.clone()),
            Value::from(revision.updated_at),
            Value::from(compiled_body_html_hash.to_vec()),
            Value::from(compiled_body_styles_hash.to_vec()),
            Value::from(compiled_top_bar_html_hash.map(Vec::from)),
            Value::from(compiled_side_bar_html_hash.map(Vec::from)),
            Value::from(compiled_at),
            Value::from(compiled_generator),
        ])
    }

    pub(crate) async fn stage_ahead_rows(
        txn: &DatabaseTransaction,
        rows: Vec<[Value; 11]>,
    ) -> Result<()> {
        let placeholders = (0..rows.len())
            .map(|i| {
                let params = (1..=11)
                    .map(|n| format!("${}", i * 11 + n))
                    .collect::<Vec<_>>()
                    .join(",");
                format!("({params},NOW())")
            })
            .collect::<Vec<_>>()
            .join(",");
        txn.execute_raw(Statement::from_sql_and_values(
            txn.get_database_backend(),
            format!(
                r#"
            INSERT INTO page_revision_render_ahead (
                revision_id, site_id, page_id, wikitext_hash, source_updated_at,
                compiled_body_html_hash, compiled_body_styles_hash,
                compiled_top_bar_html_hash, compiled_side_bar_html_hash,
                compiled_at, compiled_generator, rendered_at
            )
            VALUES {placeholders}
            ON CONFLICT (revision_id) DO UPDATE SET
                site_id = EXCLUDED.site_id,
                page_id = EXCLUDED.page_id,
                wikitext_hash = EXCLUDED.wikitext_hash,
                source_updated_at = EXCLUDED.source_updated_at,
                compiled_body_html_hash = EXCLUDED.compiled_body_html_hash,
                compiled_body_styles_hash = EXCLUDED.compiled_body_styles_hash,
                compiled_top_bar_html_hash = EXCLUDED.compiled_top_bar_html_hash,
                compiled_side_bar_html_hash = EXCLUDED.compiled_side_bar_html_hash,
                compiled_at = EXCLUDED.compiled_at,
                compiled_generator = EXCLUDED.compiled_generator,
                rendered_at = EXCLUDED.rendered_at
            "#
            ),
            rows.into_iter().flatten(),
        ))
        .await
        .or_raise(|| {
            Error::new("failed to stage render-ahead rows", ErrorType::PageRevision)
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::RenderAheadCache;
    use crate::services::context::test_state::{
        sample_category, sample_page, sample_revision, state_with_database,
    };
    use crate::services::render::wikidot_site;
    use sea_orm::{DbBackend, MockDatabase, TransactionTrait};

    #[tokio::test]
    async fn batch_inputs_load_only_the_columns_a_render_reads() {
        let page_row = BTreeMap::from([
            ("page_id", Value::from(10_i64)),
            ("site_id", Value::from(1_i64)),
            ("page_category_id", Value::from(5_i64)),
        ]);
        let score_row = BTreeMap::from([
            ("page_id", Value::from(10_i64)),
            ("initial_score", Value::from(0_i64)),
            ("imported_rating", Value::from(None::<i64>)),
            ("local_score", Value::from(3_i64)),
        ]);
        let vote_row = BTreeMap::from([
            ("page_id", Value::from(10_i64)),
            ("effective_votes", Value::from(4_i64)),
        ]);
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_revision()]])
            .append_query_results([[text::Model {
                hash: sample_revision().wikitext_hash,
                contents: "source".to_owned(),
            }]])
            .append_query_results([[page_row]])
            .append_query_results([[BTreeMap::from([("exists", Value::from(false))])]])
            .append_query_results([[score_row]])
            .append_query_results([[vote_row]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let cache = Arc::new(RenderAheadCache::default());
        let ctx = ServiceContext::new(&state, &transaction)
            .with_render_ahead_cache(Arc::clone(&cache));
        ctx.cache_site_by_id(1, &wikidot_site("scp-wiki", None));
        ctx.cache_category_by_id(1, 5, &sample_category("_default"));

        let inputs = RenderAheadInputs::load(&ctx, &[10]).await.unwrap();
        assert_eq!(inputs.sources[&sample_revision().wikitext_hash], "source");
        assert_eq!(inputs.scores[&10], ScoreValue::Integer(3));
        assert_eq!(inputs.votes[&10], 4);
        cache.inputs.set(Some(inputs)).unwrap();

        let first = PageRevisionService::latest_for_render(&ctx, 1, 10)
            .await
            .unwrap();
        let second = PageRevisionService::latest_for_render(&ctx, 1, 10)
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.revision_id, 20);
        let page = PageService::get_for_render(&ctx, 10, false).await.unwrap();
        assert_eq!(page.latest_revision_id, Some(20));

        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.starts_with("SELECT"))
            .collect::<Vec<_>>();
        assert_eq!(queries.len(), 6, "{queries:?}");
        assert!(queries[0].contains("\"layout\""), "{}", queries[0]);
        assert!(!queries[0].contains("theme_custom_css"), "{}", queries[0]);
        assert!(!queries[1].contains("comments"), "{}", queries[1]);
    }

    #[tokio::test]
    async fn revision_outside_the_batch_is_loaded_with_every_render_field() {
        let stored = page_revision::Model {
            from_wikidot: true,
            alt_title: Some("Alternate".to_owned()),
            tags: vec!["scp".to_owned()],
            preview: Some("Preview".to_owned()),
            override_title: Some("Override".to_owned()),
            override_description: Some("Description".to_owned()),
            ..sample_revision()
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[stored.clone()]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let loaded = PageRevisionService::latest_for_render(&ctx, 1, 10)
            .await
            .unwrap();
        assert!(loaded.from_wikidot);
        assert_eq!(loaded.wikitext_hash, stored.wikitext_hash);
        assert_eq!(loaded.title, stored.title);
        assert_eq!(loaded.alt_title, stored.alt_title);
        assert_eq!(loaded.slug, stored.slug);
        assert_eq!(loaded.tags, stored.tags);
        assert_eq!(loaded.preview, stored.preview);
        assert_eq!(loaded.override_title, stored.override_title);
        assert_eq!(loaded.override_description, stored.override_description);

        let failed = PageRevisionService::render_revision(
            &ctx,
            PageId {
                site_id: 1,
                category_id: 5,
                page_id: 10,
            },
            &loaded,
            false,
            None,
        )
        .await;
        assert!(failed.is_err(), "the mock database has no source text");
    }
}
