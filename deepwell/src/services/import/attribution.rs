/*
 * services/import/attribution.rs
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

use crate::error::prelude::{Error, ErrorType, Result};
use crate::services::import::ImportPageAttribution;
use crate::services::relation::PageAttributionKind;
use serde::Deserialize;
use std::collections::BTreeSet;
use time::{Date, OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ParsedAttributionMetadataRow {
    pub page_slug: String,
    pub user_name: String,
    pub attribution_type: PageAttributionKind,
    pub attribution_date: Date,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ParsedCromAttribution {
    pub page_url: Option<String>,
    pub user_name: Option<String>,
    pub wikidot_user_id: Option<i64>,
    pub attribution_type: PageAttributionKind,
    pub attribution_date: Option<Date>,
}

pub fn parse_attribution_kind(
    raw: &str,
) -> std::result::Result<PageAttributionKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "author" | "submitter" => Ok(PageAttributionKind::Author),
        "rewrite" => Ok(PageAttributionKind::Rewrite),
        "translator" | "translation" => Ok(PageAttributionKind::Translator),
        "maintainer" => Ok(PageAttributionKind::Maintainer),
        other => Err(format!("unknown attribution type '{other}'")),
    }
}

pub fn parse_attribution_date(raw: &str) -> std::result::Result<Date, String> {
    let trimmed = raw.trim();
    if let Ok(dt) = OffsetDateTime::parse(trimmed, &Rfc3339) {
        return Ok(dt.date());
    }

    let normalized = trimmed.replace('/', "-");
    let parts: Vec<&str> = normalized.split('-').collect();
    if parts.len() != 3 {
        return Err(format!("invalid attribution date '{trimmed}'"));
    }

    let year: i32 = parts[0]
        .parse()
        .map_err(|_| format!("invalid attribution year in '{trimmed}'"))?;
    let month_num: u8 = parts[1]
        .parse()
        .map_err(|_| format!("invalid attribution month in '{trimmed}'"))?;
    let day: u8 = parts[2]
        .parse()
        .map_err(|_| format!("invalid attribution day in '{trimmed}'"))?;
    let month = time::Month::try_from(month_num)
        .map_err(|_| format!("out-of-range attribution month in '{trimmed}'"))?;

    Date::from_calendar_date(year, month, day)
        .map_err(|_| format!("invalid calendar date '{trimmed}'"))
}

pub fn parse_attribution_metadata_page(
    source: &str,
) -> Result<Vec<ParsedAttributionMetadataRow>> {
    let mut rows = Vec::new();

    for (line_idx, raw_line) in source.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || !line.starts_with("||") || !line.ends_with("||") {
            continue;
        }

        let inner = &line[2..line.len() - 2];
        let cells: Vec<&str> = inner.split("||").map(str::trim).collect();
        if cells.len() < 4 || cells.iter().any(|cell| cell.starts_with('~')) {
            continue;
        }

        let page_slug = cells[0].to_owned();
        let user_name = cells[1].to_owned();
        if page_slug.is_empty() || user_name.is_empty() {
            bail!(Error::new(
                format!(
                    "attribution metadata line {} has empty page slug or user name",
                    line_idx + 1,
                ),
                ErrorType::DatabaseImport,
            ));
        }

        let attribution_type = parse_attribution_kind(cells[2]).map_err(|reason| {
            Error::new(
                format!(
                    "attribution metadata line {} invalid: {reason}",
                    line_idx + 1,
                ),
                ErrorType::DatabaseImport,
            )
        })?;
        let attribution_date = parse_attribution_date(cells[3]).map_err(|reason| {
            Error::new(
                format!(
                    "attribution metadata line {} invalid: {reason}",
                    line_idx + 1,
                ),
                ErrorType::DatabaseImport,
            )
        })?;

        rows.push(ParsedAttributionMetadataRow {
            page_slug,
            user_name,
            attribution_type,
            attribution_date,
        });
    }

    Ok(rows)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CromUserNode {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    wikidot_id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CromAttributionNode {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    user: Option<CromUserNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CromPageNode {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    attributions: Vec<CromAttributionNode>,
}

#[derive(Deserialize)]
struct CromPageEdge {
    node: CromPageNode,
}

#[derive(Deserialize)]
struct CromPagesConnection {
    edges: Vec<CromPageEdge>,
}

#[derive(Deserialize)]
struct CromDataEnvelope {
    #[serde(default)]
    page: Option<CromPageNode>,
    #[serde(default)]
    pages: Option<CromPagesConnection>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CromAttributionPayload {
    GraphQl { data: CromDataEnvelope },
    Page(CromPageNode),
    List(Vec<CromAttributionNode>),
}

fn convert_crom_node(
    page_url: Option<String>,
    node: CromAttributionNode,
) -> Result<ParsedCromAttribution> {
    let attribution_type = parse_attribution_kind(&node.kind).map_err(|reason| {
        Error::new(
            format!("invalid Crom attribution payload: {reason}"),
            ErrorType::DatabaseImport,
        )
    })?;
    let attribution_date = match node.date.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw_date) => Some(parse_attribution_date(raw_date).map_err(|reason| {
            Error::new(
                format!("invalid Crom attribution payload: {reason}"),
                ErrorType::DatabaseImport,
            )
        })?),
    };

    let (user_name, wikidot_user_id) = match node.user {
        Some(user) => (user.name, user.wikidot_id),
        None => (None, None),
    };

    Ok(ParsedCromAttribution {
        page_url,
        user_name,
        wikidot_user_id,
        attribution_type,
        attribution_date,
    })
}

pub fn parse_crom_attributions(json: &str) -> Result<Vec<ParsedCromAttribution>> {
    let payload: CromAttributionPayload = serde_json::from_str(json).map_err(|err| {
        Error::new(
            format!("failed to parse Crom attribution JSON: {err}"),
            ErrorType::DatabaseImport,
        )
    })?;

    let mut out = Vec::new();
    match payload {
        CromAttributionPayload::List(nodes) => {
            for node in nodes {
                out.push(convert_crom_node(None, node)?);
            }
        }
        CromAttributionPayload::Page(page) => {
            for node in page.attributions {
                out.push(convert_crom_node(page.url.clone(), node)?);
            }
        }
        CromAttributionPayload::GraphQl { data } => {
            if let Some(page) = data.page {
                for node in page.attributions {
                    out.push(convert_crom_node(page.url.clone(), node)?);
                }
            }
            if let Some(pages) = data.pages {
                for edge in pages.edges {
                    let url = edge.node.url;
                    for node in edge.node.attributions {
                        out.push(convert_crom_node(url.clone(), node)?);
                    }
                }
            }
        }
    }

    Ok(out)
}

pub fn validate_imported_attributions(
    attributions: &[ImportPageAttribution],
) -> std::result::Result<(), String> {
    let mut seen = BTreeSet::new();
    for entry in attributions {
        if entry.user_id <= 0 {
            return Err(format!("invalid user ID {}", entry.user_id));
        }
        if !seen.insert((
            entry.user_id,
            entry.attribution_type,
            entry.attribution_date,
        )) {
            return Err(format!(
                "duplicate attribution entry for user ID {} ({:?} @ {})",
                entry.user_id, entry.attribution_type, entry.attribution_date,
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Month;

    #[test]
    fn parses_wikidot_attribution_metadata_table() {
        let source = r#"
[!-- Attribution metadata table --]
||~ Page ||~ User ||~ Type ||~ Date ||
|| scp-173 || Moto42 || author || 2007-06-22 ||
|| scp-049 || djkaktus || rewrite || 2018/05/03 ||
|| scp-173-jp || Dr_K || translator || 2014-01-10 ||
|| component:theme || Woedenaz || maintainer || 2021-11-30 ||
"#;

        let rows = parse_attribution_metadata_page(source).expect("table should parse");
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[0],
            ParsedAttributionMetadataRow {
                page_slug: "scp-173".to_owned(),
                user_name: "Moto42".to_owned(),
                attribution_type: PageAttributionKind::Author,
                attribution_date: Date::from_calendar_date(2007, Month::June, 22)
                    .unwrap(),
            }
        );
        assert_eq!(rows[1].attribution_type, PageAttributionKind::Rewrite);
        assert_eq!(
            rows[1].attribution_date,
            Date::from_calendar_date(2018, Month::May, 3).unwrap()
        );
        assert_eq!(rows[2].attribution_type, PageAttributionKind::Translator);
        assert_eq!(rows[3].attribution_type, PageAttributionKind::Maintainer);
    }

    #[test]
    fn rejects_invalid_attribution_metadata_row() {
        let source = "|| scp-173 || Moto42 || coauthor || 2007-06-22 ||";
        assert!(parse_attribution_metadata_page(source).is_err());

        let bad_date = "|| scp-173 || Moto42 || author || 2007-99-22 ||";
        assert!(parse_attribution_metadata_page(bad_date).is_err());
    }

    #[test]
    fn parses_crom_graphql_attributions() {
        let json = r#"{
            "data": {
                "pages": {
                    "edges": [
                        {
                            "node": {
                                "url": "https://scp-wiki.wikidot.com/scp-173",
                                "attributions": [
                                    {
                                        "type": "AUTHOR",
                                        "date": "2007-06-22T00:00:00Z",
                                        "user": { "name": "Moto42", "wikidotId": 12345 }
                                    },
                                    {
                                        "type": "MAINTAINER",
                                        "date": null,
                                        "user": { "name": "StaffUser", "wikidotId": 67890 }
                                    }
                                ]
                            }
                        }
                    ]
                }
            }
        }"#;

        let parsed = parse_crom_attributions(json).expect("Crom JSON should parse");
        assert_eq!(parsed.len(), 2);
        assert_eq!(
            parsed[0],
            ParsedCromAttribution {
                page_url: Some("https://scp-wiki.wikidot.com/scp-173".to_owned()),
                user_name: Some("Moto42".to_owned()),
                wikidot_user_id: Some(12345),
                attribution_type: PageAttributionKind::Author,
                attribution_date: Some(
                    Date::from_calendar_date(2007, Month::June, 22).unwrap()
                ),
            }
        );
        assert_eq!(parsed[1].attribution_type, PageAttributionKind::Maintainer);
        assert_eq!(parsed[1].attribution_date, None);
    }

    #[test]
    fn parses_crom_direct_list() {
        let json = r#"[
            { "type": "TRANSLATOR", "date": "2020-03-14", "user": { "name": "C-take", "wikidotId": 42 } }
        ]"#;
        let parsed = parse_crom_attributions(json).expect("direct list should parse");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].attribution_type, PageAttributionKind::Translator);
        assert_eq!(parsed[0].wikidot_user_id, Some(42));
    }

    #[test]
    fn validates_imported_attributions_rejects_invalid_and_duplicates() {
        let date = Date::from_calendar_date(2024, Month::January, 1).unwrap();
        let valid = vec![
            ImportPageAttribution {
                user_id: 10,
                attribution_type: PageAttributionKind::Author,
                attribution_date: date,
            },
            ImportPageAttribution {
                user_id: 10,
                attribution_type: PageAttributionKind::Rewrite,
                attribution_date: date,
            },
        ];
        assert!(validate_imported_attributions(&valid).is_ok());

        let zero_user = vec![ImportPageAttribution {
            user_id: 0,
            attribution_type: PageAttributionKind::Author,
            attribution_date: date,
        }];
        assert!(validate_imported_attributions(&zero_user).is_err());

        let duplicate = vec![
            ImportPageAttribution {
                user_id: 10,
                attribution_type: PageAttributionKind::Author,
                attribution_date: date,
            },
            ImportPageAttribution {
                user_id: 10,
                attribution_type: PageAttributionKind::Author,
                attribution_date: date,
            },
        ];
        assert!(validate_imported_attributions(&duplicate).is_err());
    }
}
