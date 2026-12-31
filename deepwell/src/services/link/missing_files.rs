/*
 * services/link/missing_files.rs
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
use crate::models::page_file_missing::{self, Entity as PageFileMissing};
use crate::services::ServiceContext;
use crate::utils::now;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseBackend, EntityTrait,
    FromQueryResult, QueryFilter, Statement, Value,
};
use std::collections::{HashMap, HashSet};
use wikidot_normalize::normalize;

const LOCAL_FILES_MARKER: &str = "/local--files/";

pub fn extract_local_file_references(
    html: &str,
    current_site_slug: &str,
) -> HashMap<(String, String), i32> {
    let mut counts: HashMap<(String, String), i32> = HashMap::new();
    let mut search_from = 0usize;

    while let Some(rel_idx) = html[search_from..].find(LOCAL_FILES_MARKER) {
        let marker_start = search_from + rel_idx;
        let after_marker = marker_start + LOCAL_FILES_MARKER.len();
        search_from = after_marker;

        if !is_local_site_prefix(&html[..marker_start], current_site_slug) {
            continue;
        }

        let rest = &html[after_marker..];
        let end = rest
            .find(|ch: char| {
                matches!(ch, '"' | '\'' | '<' | '>' | ')' | '?' | '#' | '&')
                    || ch.is_whitespace()
            })
            .unwrap_or(rest.len());
        let path = &rest[..end];
        let Some((raw_slug, raw_file)) = path.split_once('/') else {
            continue;
        };
        if raw_slug.is_empty() || raw_file.is_empty() || raw_file.contains('/') {
            continue;
        }

        let mut slug = percent_decode_lossy(raw_slug);
        normalize(&mut slug);
        let file_name = percent_decode_lossy(raw_file);
        if slug.is_empty() || file_name.is_empty() {
            continue;
        }

        let entry = counts.entry((slug, file_name)).or_insert(0);
        *entry = (*entry).saturating_add(1);
    }

    counts
}

fn is_local_site_prefix(prefix: &str, current_site_slug: &str) -> bool {
    let token_start = prefix
        .rfind(|ch: char| {
            matches!(ch, '"' | '\'' | '(' | '<' | '>' | '=') || ch.is_whitespace()
        })
        .map(|idx| idx + 1)
        .unwrap_or(0);
    let token = &prefix[token_start..];
    if token.is_empty() {
        return true;
    }

    let without_scheme = token
        .strip_prefix("https://")
        .or_else(|| token.strip_prefix("http://"))
        .or_else(|| token.strip_prefix("//"));
    let Some(authority) = without_scheme else {
        return false;
    };
    if authority.contains('/') {
        return false;
    }
    let host = authority.split(':').next().unwrap_or("");
    let Some((subdomain, _)) = host.split_once('.') else {
        return false;
    };
    subdomain.eq_ignore_ascii_case(current_site_slug)
}

fn percent_decode_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == b'%'
            && idx + 2 < bytes.len()
            && let (Some(hi), Some(lo)) =
                (hex_nibble(bytes[idx + 1]), hex_nibble(bytes[idx + 2]))
        {
            out.push((hi << 4) | lo);
            idx += 3;
            continue;
        }
        out.push(bytes[idx]);
        idx += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(super) async fn update_missing_files(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    from_page_id: i64,
    site_slug: &str,
    rendered_html: &str,
) -> Result<()> {
    let make_error = || {
        Error::new(
            format!(
                "failed to update missing files for site ID {site_id} page ID {from_page_id}"
            ),
            ErrorType::PageLink,
        )
    };

    let mut refs = extract_local_file_references(rendered_html, site_slug);
    let txn = ctx.transaction();

    if !refs.is_empty() {
        #[derive(FromQueryResult, Debug)]
        struct ExistingFileRow {
            slug: String,
            name: String,
        }

        let unique_slugs: Vec<String> = refs
            .keys()
            .map(|(slug, _)| slug.clone())
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let existing_rows =
            ExistingFileRow::find_by_statement(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT page.slug, file.name \
             FROM file \
             JOIN page ON page.page_id = file.page_id \
             WHERE file.site_id = $1 \
               AND file.deleted_at IS NULL \
               AND page.deleted_at IS NULL \
               AND page.slug = ANY($2)",
                vec![Value::from(site_id), Value::from(unique_slugs)],
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;

        let existing: HashSet<(String, String)> = existing_rows
            .into_iter()
            .map(|row| (row.slug, row.name))
            .collect();
        refs.retain(|key, _| !existing.contains(key));
    }

    let mut to_site_ids = Vec::with_capacity(refs.len());
    let mut to_page_slugs = Vec::with_capacity(refs.len());
    let mut file_names = Vec::with_capacity(refs.len());
    let mut count_values = Vec::with_capacity(refs.len());
    for ((to_page_slug, file_name), count) in refs.iter() {
        to_site_ids.push(site_id);
        to_page_slugs.push(to_page_slug.clone());
        file_names.push(file_name.clone());
        count_values.push(*count);
    }

    let values = || {
        vec![
            Value::from(from_page_id),
            Value::from(to_site_ids.clone()),
            Value::from(to_page_slugs.clone()),
            Value::from(file_names.clone()),
            Value::from(count_values.clone()),
        ]
    };

    let unchanged = txn
        .query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"
            SELECT NOT EXISTS (
                SELECT FROM (
                    SELECT to_site_id, to_page_slug, file_name, count
                    FROM page_file_missing WHERE from_page_id = $1
                ) stored
                FULL JOIN unnest($2::BIGINT[], $3::TEXT[], $4::TEXT[], $5::INTEGER[])
                    AS input(to_site_id, to_page_slug, file_name, count)
                    USING (to_site_id, to_page_slug, file_name)
                WHERE stored.count IS DISTINCT FROM input.count
            ) AS unchanged
            ",
            values(),
        ))
        .await
        .or_raise(make_error)?
        .ok_or_else(make_error)?
        .try_get::<bool>("", "unchanged")
        .or_raise(make_error)?;
    if unchanged {
        return Ok(());
    }

    let mut upsert_values = values();
    upsert_values.push(Value::from(now()));
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        INSERT INTO page_file_missing (
            from_page_id, to_site_id, to_page_slug, file_name, updated_at, count
        )
        SELECT $1, input.to_site_id, input.to_page_slug, input.file_name,
               $6, input.count
        FROM unnest($2::BIGINT[], $3::TEXT[], $4::TEXT[], $5::INTEGER[])
            AS input(to_site_id, to_page_slug, file_name, count)
        ON CONFLICT (from_page_id, to_site_id, to_page_slug, file_name)
        DO UPDATE SET count = EXCLUDED.count, updated_at = EXCLUDED.updated_at
        WHERE page_file_missing.count IS DISTINCT FROM EXCLUDED.count
        ",
        upsert_values,
    ))
    .await
    .or_raise(make_error)?;

    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        DELETE FROM page_file_missing AS existing
        WHERE existing.from_page_id = $1
          AND NOT EXISTS (
              SELECT 1
              FROM unnest($2::BIGINT[], $3::TEXT[], $4::TEXT[], $5::INTEGER[])
                  AS input(to_site_id, to_page_slug, file_name, count)
              WHERE input.to_site_id = existing.to_site_id
                AND input.to_page_slug = existing.to_page_slug
                AND input.file_name = existing.file_name
          )
        ",
        values(),
    ))
    .await
    .or_raise(make_error)?;

    Ok(())
}

pub(super) async fn clear_missing_file_target(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_slug: &str,
    file_name: &str,
) -> Result<()> {
    let mut normalized_slug = page_slug.to_owned();
    normalize(&mut normalized_slug);
    PageFileMissing::delete_many()
        .filter(
            Condition::all()
                .add(page_file_missing::Column::ToSiteId.eq(site_id))
                .add(page_file_missing::Column::ToPageSlug.eq(normalized_slug))
                .add(page_file_missing::Column::FileName.eq(file_name)),
        )
        .exec(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to clear missing file target {page_slug}/{file_name} for site ID {site_id}"
                ),
                ErrorType::PageLink,
            )
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_database::{TestDatabase, row};

    #[test]
    fn extracts_relative_and_same_site_local_file_references() {
        let html = r#"
            <img src="/local--files/SCP-173/statue.jpg?download=true#top">
            <img src="/local--files/scp-173/statue.jpg">
            <img src="https://scp-wiki.wjfiles.localhost/local--files/scp-999/My%20Photo.png">
            <div style="background-image: url('https://scp-wiki.wdfiles.com/local--files/theme:black/bg.webp')"></div>
            <img src="https://other-site.wjfiles.com/local--files/scp-173/foreign.png">
            <img src="https://example.com/images/external.png">
        "#;

        let refs = extract_local_file_references(html, "scp-wiki");
        assert_eq!(
            refs.get(&(String::from("scp-173"), String::from("statue.jpg"))),
            Some(&2)
        );
        assert_eq!(
            refs.get(&(String::from("scp-999"), String::from("My Photo.png"))),
            Some(&1)
        );
        assert_eq!(
            refs.get(&(String::from("theme:black"), String::from("bg.webp"))),
            Some(&1)
        );
        assert!(
            !refs.contains_key(&(String::from("scp-173"), String::from("foreign.png")))
        );
        assert_eq!(refs.len(), 3);
    }

    #[test]
    fn ignores_malformed_or_nested_local_file_paths() {
        let html = r#"
            <img src="/local--files/">
            <img src="/local--files/only-slug/">
            <img src="/local--files/slug/nested/path.png">
        "#;
        assert!(extract_local_file_references(html, "scp-wiki").is_empty());
    }
    #[test]
    fn only_urls_on_the_site_itself_count_as_local_files() {
        for (url, expected) in [
            ("http://scp-wiki.example.com/local--files/a/b.png", 1),
            ("//SCP-Wiki.example.com:8080/local--files/a/b.png", 1),
            ("images/local--files/a/b.png", 0),
            ("https://scp-wiki.example.com/x/local--files/a/b.png", 0),
            ("https://localhost/local--files/a/b.png", 0),
            ("/local--files/-/b.png", 0),
        ] {
            let refs = extract_local_file_references(url, "scp-wiki");
            assert_eq!(refs.len(), expected, "{url}");
        }
    }

    #[test]
    fn percent_escapes_decode_in_either_case_and_malformed_ones_stay() {
        for (encoded, decoded) in [
            ("caf%c3%a9.png", "caf\u{e9}.png"),
            ("caf%C3%A9.png", "caf\u{e9}.png"),
            ("100%zz.png", "100%zz.png"),
            ("cut%4", "cut%4"),
        ] {
            assert_eq!(percent_decode_lossy(encoded), decoded);
        }
    }

    fn database(unchanged: bool) -> TestDatabase {
        TestDatabase::new()
            .rows(
                "SELECT page.slug, file.name",
                [row([
                    ("slug", Value::from("scp-173")),
                    ("name", Value::from("kept.png")),
                ])],
            )
            .rows(
                "AS unchanged",
                [row([("unchanged", Value::from(unchanged))])],
            )
    }

    const HTML: &str = concat!(
        r#"<img src="/local--files/scp-173/kept.png">"#,
        r#"<img src="/local--files/scp-173/gone.png">"#,
        r#"<img src="/local--files/SCP-173/gone.png">"#,
    );

    #[tokio::test]
    async fn references_to_files_that_do_not_exist_are_stored_with_their_count() {
        let runtime = database(false).start().await;
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                update_missing_files(ctx, 1, 10, "scp-wiki", HTML).await
            })
            .await;
        assert_eq!(failed, 4);
        for statement in [
            "INSERT INTO page_file_missing",
            "DELETE FROM page_file_missing",
        ] {
            assert_eq!(
                runtime.count([
                    statement,
                    "ARRAY ['scp-173']",
                    "ARRAY ['gone.png']",
                    "ARRAY [2]",
                ]),
                1
            );
        }
    }

    #[tokio::test]
    async fn an_unchanged_list_is_not_written_again() {
        let runtime = database(true).start().await;
        update_missing_files(&runtime.ctx(), 1, 10, "scp-wiki", HTML)
            .await
            .unwrap();
        assert_eq!(runtime.count("INSERT INTO page_file_missing"), 0);
        assert_eq!(runtime.count("DELETE FROM page_file_missing"), 0);
    }

    #[tokio::test]
    async fn a_page_without_files_skips_the_file_lookup() {
        let runtime = database(false).start().await;
        update_missing_files(&runtime.ctx(), 1, 10, "scp-wiki", "<p>text</p>")
            .await
            .unwrap();
        assert_eq!(runtime.count("SELECT page.slug, file.name"), 0);
        assert_eq!(runtime.count("DELETE FROM page_file_missing"), 1);
    }

    #[tokio::test]
    async fn a_comparison_without_an_answer_is_an_error() {
        let runtime = TestDatabase::new().start().await;
        let error = update_missing_files(&runtime.ctx(), 1, 10, "scp-wiki", HTML)
            .await
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::PageLink);
        assert_eq!(runtime.count("INSERT INTO page_file_missing"), 0);
    }

    #[tokio::test]
    async fn an_uploaded_file_is_cleared_under_its_normalized_page_slug() {
        let runtime = TestDatabase::new()
            .affects("DELETE FROM \"page_file_missing\"", 1)
            .start()
            .await;
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                clear_missing_file_target(ctx, 1, "SCP 173", "gone.png").await
            })
            .await;
        assert_eq!(failed, 1);
        assert_eq!(
            runtime.count([
                "\"to_site_id\" = 1",
                "\"to_page_slug\" = 'scp-173'",
                "\"file_name\" = 'gone.png'",
            ]),
            1
        );
    }
}
