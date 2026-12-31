/*
 * services/filter/badwords.rs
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

use super::service::FilterService;
use super::structs::CreateFilter;
use crate::error::exn_any_error;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::types::{FilterMatchKind, FilterSeverity};
use serde::{Deserialize, Serialize};
use std::path::Path;

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BadwordEntry {
    pub text: String,
    pub severity: FilterSeverity,
    pub reason: String,
    #[serde(default = "default_true")]
    pub affects_user: bool,
    #[serde(default)]
    pub affects_email: bool,
    #[serde(default = "default_true")]
    pub affects_page: bool,
    #[serde(default)]
    pub affects_file: bool,
    #[serde(default = "default_true")]
    pub affects_forum: bool,
    #[serde(default = "default_true")]
    pub affects_message: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct BadwordsConfig {
    #[serde(default)]
    pub entries: Vec<BadwordEntry>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct BadwordsSyncSummary {
    pub created: usize,
    pub skipped: usize,
}

pub fn parse_badwords_toml(toml_content: &str) -> Result<Vec<BadwordEntry>> {
    let config: BadwordsConfig = toml::from_str(toml_content).or_raise(|| {
        Error::new(
            "failed to parse badwords TOML configuration",
            ErrorType::BadRequest,
        )
    })?;
    for entry in &config.entries {
        if entry.text.trim().is_empty() {
            bail!(Error::new(
                "badwords entry text cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        if entry.severity == FilterSeverity::Block && entry.reason.trim().is_empty() {
            bail!(Error::new(
                "blocking badwords entry must specify a non-empty reason",
                ErrorType::BadRequest,
            ));
        }
    }
    Ok(config.entries)
}

#[derive(Debug)]
pub struct BadwordsService;

impl BadwordsService {
    pub fn load_from_file(path: &Path) -> Result<Vec<BadwordEntry>> {
        let content = std::fs::read_to_string(path).or_raise(|| {
            Error::new(
                format!("failed to read badwords file '{}'", path.display()),
                ErrorType::Filter,
            )
        })?;
        parse_badwords_toml(&content)
    }

    pub async fn sync_entries(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
        entries: Vec<BadwordEntry>,
    ) -> Result<BadwordsSyncSummary> {
        let mut created = 0usize;
        let mut skipped = 0usize;
        for entry in entries {
            let reason = entry.reason.trim().to_owned();
            let create_input = CreateFilter {
                affects_user: entry.affects_user,
                affects_email: entry.affects_email,
                affects_page: entry.affects_page,
                affects_file: entry.affects_file,
                affects_forum: entry.affects_forum,
                affects_message: entry.affects_message,
                match_kind: FilterMatchKind::Substring,
                severity: entry.severity,
                public_reason: if reason.is_empty() {
                    None
                } else {
                    Some(reason.clone())
                },
                case_sensitive: false,
                regex: entry.text,
                description: if reason.is_empty() {
                    str!("Imported from badwords configuration")
                } else {
                    reason
                },
            };
            match FilterService::create(ctx, site_id, create_input).await {
                Ok(_) => created += 1,
                Err(err)
                    if exn_any_error(&err, |cause| {
                        cause.error_type == ErrorType::FilterExists
                    }) =>
                {
                    skipped += 1;
                }
                Err(err) => return Err(err),
            }
        }
        Ok(BadwordsSyncSummary { created, skipped })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::filter::Model as FilterModel;
    use crate::services::filter::{FilterMatcher, FilterSummary};
    use crate::services::user::test_support::Script;
    use regex::RegexSet;
    use time::OffsetDateTime;

    #[test]
    fn parse_badwords_toml_supports_tiered_flag_and_block_entries() {
        let raw = r#"
[[entries]]
text = "apple"
severity = "flag"
reason = "Windows products only"

[[entries]]
text = "slur"
severity = "block"
reason = "No slurs"
"#;
        let entries = parse_badwords_toml(raw).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].text, "apple");
        assert_eq!(entries[0].severity, FilterSeverity::Flag);
        assert_eq!(entries[0].reason, "Windows products only");
        assert!(entries[0].affects_user);
        assert!(entries[0].affects_page);
        assert!(entries[0].affects_forum);
        assert!(entries[0].affects_message);

        assert_eq!(entries[1].text, "slur");
        assert_eq!(entries[1].severity, FilterSeverity::Block);
        assert_eq!(entries[1].reason, "No slurs");
    }

    #[test]
    fn parse_badwords_toml_rejects_empty_text_or_missing_block_reason() {
        let empty_text = r#"
[[entries]]
text = "   "
severity = "flag"
reason = "nope"
"#;
        assert!(parse_badwords_toml(empty_text).is_err());

        let empty_block_reason = r#"
[[entries]]
text = "slur"
severity = "block"
reason = "  "
"#;
        assert!(parse_badwords_toml(empty_block_reason).is_err());
    }

    #[test]
    fn malformed_toml_and_unreadable_files_are_errors() {
        for malformed in ["[[entries]]", "entries = 3", "["] {
            let error = parse_badwords_toml(malformed).unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest, "{malformed}");
        }
        let missing = Path::new("/nonexistent/badwords.toml");
        let error = BadwordsService::load_from_file(missing).unwrap_err();
        assert_eq!(error.error_type, ErrorType::Filter);
        assert!(error.message.contains("/nonexistent/badwords.toml"));
    }

    #[test]
    fn the_shipped_example_file_loads() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("badwords.example.toml");
        let entries = BadwordsService::load_from_file(&path).unwrap();
        let severities: Vec<_> = entries.iter().map(|entry| entry.severity).collect();
        assert_eq!(severities, [FilterSeverity::Flag, FilterSeverity::Block]);
    }

    fn entry(text: &str, severity: FilterSeverity, reason: &str) -> BadwordEntry {
        BadwordEntry {
            text: str!(text),
            severity,
            reason: str!(reason),
            affects_user: true,
            affects_email: false,
            affects_page: true,
            affects_file: false,
            affects_forum: true,
            affects_message: false,
        }
    }

    fn stored(regex: &str) -> FilterModel {
        FilterModel {
            filter_id: 3,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            site_id: Some(1),
            affects_user: true,
            affects_email: false,
            affects_page: true,
            affects_file: false,
            affects_forum: true,
            affects_message: false,
            match_kind: FilterMatchKind::Substring,
            severity: FilterSeverity::Flag,
            public_reason: None,
            regex: str!(regex),
            description: str!("test filter"),
        }
    }

    async fn sync(ctx: &ServiceContext<'_>) -> Result<BadwordsSyncSummary> {
        let entries = vec![
            entry("Known", FilterSeverity::Flag, ""),
            entry("Apple", FilterSeverity::Flag, " "),
            entry("Slur", FilterSeverity::Block, " No slurs "),
        ];
        BadwordsService::sync_entries(ctx, Some(1), entries).await
    }

    #[tokio::test]
    async fn syncing_skips_existing_words_and_creates_the_others() {
        let script = Script::default()
            .rows([stored("known")])
            .no_rows()
            .rows([stored("apple")])
            .no_rows()
            .rows([stored("slur")]);
        let (summary, sql) = script.run(sync).await;
        let expected = BadwordsSyncSummary {
            created: 2,
            skipped: 1,
        };
        assert_eq!(summary.unwrap(), expected);
        assert!(sql[0].contains(r#""filter"."regex" = 'known'"#));
        assert!(sql[2].contains(
            "'substring', 'flag', NULL, 'apple', 'Imported from badwords configuration'"
        ));
        assert!(sql[4].contains("'substring', 'block', 'No slurs', 'slur', 'No slurs'"));
        for statement in [&sql[2], &sql[4]] {
            assert!(statement.starts_with(r#"INSERT INTO "filter""#));
            assert!(statement.contains("(1, TRUE, FALSE, TRUE, FALSE, TRUE, FALSE, "));
        }
        script
            .assert_failures_surface(ErrorType::Filter, sync)
            .await;
    }

    #[test]
    fn tiered_matcher_flags_applesauce_and_blocks_slurry() {
        let flag_summary = FilterSummary {
            filter_id: 1,
            site_id: None,
            match_kind: FilterMatchKind::Substring,
            severity: FilterSeverity::Flag,
            public_reason: Some(str!("Windows products only")),
            regex: str!("apple"),
            description: str!("Windows products only"),
        };
        let block_summary = FilterSummary {
            filter_id: 2,
            site_id: None,
            match_kind: FilterMatchKind::Substring,
            severity: FilterSeverity::Block,
            public_reason: Some(str!("No slurs")),
            regex: str!("slur"),
            description: str!("No slurs"),
        };
        let matcher = FilterMatcher::new(
            RegexSet::empty(),
            Vec::new(),
            vec![flag_summary, block_summary],
        );

        let apple_hits = matcher.matched_filters("AppleSauce");
        assert_eq!(apple_hits.len(), 1);
        assert_eq!(apple_hits[0].severity, FilterSeverity::Flag);
        assert_eq!(
            apple_hits[0].public_reason.as_deref(),
            Some("Windows products only")
        );

        let slur_hits = matcher.matched_filters("SLURRY");
        assert_eq!(slur_hits.len(), 1);
        assert_eq!(slur_hits[0].severity, FilterSeverity::Block);
        assert_eq!(slur_hits[0].public_reason.as_deref(), Some("No slurs"));
    }
}
