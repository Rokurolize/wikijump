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
use crate::services::ServiceContext;
use crate::services::render::{CorpusRenderTrace, RenderPageOutput};
use crate::types::PageId;
use sea_orm::{ConnectionTrait, DatabaseTransaction, Statement, Value};

impl PageRevisionService {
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

        let revision = Self::get_latest(ctx, site_id, page_id)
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
