/*
 * services/relation/page_translation.rs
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

use super::{RelationService, relation_type_condition};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::{page, page_revision, relation, site};
use crate::services::{PageService, ServiceContext};
use crate::types::{Reference, RelationObjectType, RelationType};
use crate::utils::now;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const MAX_TRANSLATION_CHAIN_DEPTH: usize = 16;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum PageTranslationKind {
    #[default]
    Translation,
    Adaptation,
    Mirror,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub struct PageTranslationMetadata {
    #[serde(default)]
    pub kind: PageTranslationKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision_number: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct SetPageTranslation<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    pub original_site_id: i64,
    pub original_page: Reference<'a>,
    pub updated_by: i64,
    #[serde(default)]
    pub metadata: PageTranslationMetadata,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RemovePageTranslation<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    pub removed_by: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageTranslations<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageTranslationEntry {
    pub page_id: i64,
    pub site_id: i64,
    pub site_slug: String,
    pub site_name: String,
    pub site_locale: String,
    pub language: String,
    pub page_slug: String,
    pub page_title: String,
    pub url: String,
    pub is_original: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<PageTranslationMetadata>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageTranslationGroup {
    pub queried_page_id: i64,
    pub original: Option<PageTranslationEntry>,
    pub translations: Vec<PageTranslationEntry>,
}

impl PageTranslationGroup {
    pub fn empty(queried_page_id: i64) -> Self {
        Self {
            queried_page_id,
            original: None,
            translations: Vec::new(),
        }
    }

    /// Returns all peer entries in this translation cluster excluding the queried page.
    pub fn peer_entries(&self) -> Vec<&PageTranslationEntry> {
        let mut peers = Vec::new();
        if let Some(original) = self.original.as_ref()
            && original.page_id != self.queried_page_id
        {
            peers.push(original);
        }
        for translation in &self.translations {
            if translation.page_id != self.queried_page_id {
                peers.push(translation);
            }
        }
        peers
    }
}

pub fn normalize_language_code(raw: Option<&str>, site_locale: &str) -> String {
    let candidate = raw
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| site_locale.trim());
    if candidate.is_empty() {
        String::from("und")
    } else {
        candidate.replace('_', "-").to_ascii_lowercase()
    }
}

pub fn build_cross_wiki_page_url(
    preferred_domain: Option<&str>,
    site_slug: &str,
    page_slug: &str,
) -> String {
    let trimmed_slug = page_slug.trim_start_matches('/');
    let domain = preferred_domain
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match domain {
        Some(host) if host.starts_with("http://") || host.starts_with("https://") => {
            format!("{}/{}", host.trim_end_matches('/'), trimmed_slug)
        }
        Some(host) => format!("https://{}/{}", host.trim_end_matches('/'), trimmed_slug),
        None => format!("https://{site_slug}.wikijump.com/{trimmed_slug}"),
    }
}

/// Validates that linking `translation_page_id -> original_page_id` creates no
/// self-reference or directed cycle given active `(from_page_id, dest_page_id)` edges.
pub fn validate_translation_link(
    translation_page_id: i64,
    original_page_id: i64,
    existing_edges: &[(i64, i64)],
) -> Result<()> {
    if translation_page_id == original_page_id {
        bail!(Error::new(
            "a page cannot be registered as a translation of itself",
            ErrorType::PageTranslationRelation,
        ));
    }

    let edge_map: HashMap<i64, i64> = existing_edges.iter().copied().collect();
    let mut cursor = original_page_id;
    let mut visited = HashSet::new();
    visited.insert(translation_page_id);

    for _ in 0..MAX_TRANSLATION_CHAIN_DEPTH {
        if !visited.insert(cursor) {
            bail!(Error::new(
                "linking these pages would create a translation cycle",
                ErrorType::PageTranslationRelation,
            ));
        }
        match edge_map.get(&cursor).copied() {
            Some(parent) => cursor = parent,
            None => return Ok(()),
        }
    }

    bail!(Error::new(
        "translation chain exceeds maximum supported depth",
        ErrorType::PageTranslationRelation,
    ))
}

pub fn sort_translation_entries(entries: &mut [PageTranslationEntry]) {
    entries.sort_by(|left, right| {
        left.language
            .cmp(&right.language)
            .then_with(|| left.site_slug.cmp(&right.site_slug))
            .then_with(|| left.page_slug.cmp(&right.page_slug))
            .then_with(|| left.page_id.cmp(&right.page_id))
    });
}

fn active_page_translation_condition() -> Condition {
    Condition::all()
        .add(relation_type_condition(RelationType::PageTranslation))
        .add(relation::Column::DestType.eq(RelationObjectType::Page))
        .add(relation::Column::FromType.eq(RelationObjectType::Page))
        .add(relation::Column::OverwrittenAt.is_null())
        .add(relation::Column::DeletedAt.is_null())
}

impl RelationService {
    async fn find_active_translation_parent(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Option<relation::Model>> {
        relation::Entity::find()
            .filter(active_page_translation_condition())
            .filter(relation::Column::FromId.eq(page_id))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to look up original page for translation page ID {page_id}"
                    ),
                    ErrorType::PageTranslationRelation,
                )
            })
    }

    async fn resolve_translation_root(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<i64> {
        let mut cursor = page_id;
        let mut visited = HashSet::new();

        for _ in 0..MAX_TRANSLATION_CHAIN_DEPTH {
            if !visited.insert(cursor) {
                break;
            }
            match Self::find_active_translation_parent(ctx, cursor).await? {
                Some(parent) => cursor = parent.dest_id,
                None => return Ok(cursor),
            }
        }

        Ok(cursor)
    }

    pub async fn set_page_translation(
        ctx: &ServiceContext<'_>,
        SetPageTranslation {
            site_id,
            page,
            original_site_id,
            original_page,
            updated_by,
            metadata,
        }: SetPageTranslation<'_>,
    ) -> Result<PageTranslationGroup> {
        let make_error = || {
            Error::new(
                "failed to persist cross-wiki page translation relation",
                ErrorType::PageTranslationRelation,
            )
        };

        let translation_model = PageService::get(ctx, site_id, page)
            .await
            .or_raise(make_error)?;
        let original_model = PageService::get(ctx, original_site_id, original_page)
            .await
            .or_raise(make_error)?;

        // Walk ancestor chain of original_model to detect cycles before writing.
        let mut existing_edges = Vec::new();
        let mut cursor = original_model.page_id;
        let mut seen = HashSet::new();
        for _ in 0..MAX_TRANSLATION_CHAIN_DEPTH {
            if !seen.insert(cursor) {
                break;
            }
            if let Some(rel) = Self::find_active_translation_parent(ctx, cursor).await? {
                existing_edges.push((rel.from_id, rel.dest_id));
                cursor = rel.dest_id;
            } else {
                break;
            }
        }

        validate_translation_link(
            translation_model.page_id,
            original_model.page_id,
            &existing_edges,
        )?;

        let txn = ctx.transaction();
        let timestamp = now();

        let existing_rows = relation::Entity::find()
            .filter(active_page_translation_condition())
            .filter(relation::Column::FromId.eq(translation_model.page_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        for existing in existing_rows {
            let mut active: relation::ActiveModel = existing.into();
            active.overwritten_by = Set(Some(updated_by));
            active.overwritten_at = Set(Some(timestamp));
            active.update(txn).await.or_raise(make_error)?;
        }

        let metadata_json = serde_json::to_value(&metadata).or_raise(make_error)?;
        let new_relation = relation::ActiveModel {
            relation_type: Set(RelationType::PageTranslation),
            dest_type: Set(RelationObjectType::Page),
            dest_id: Set(original_model.page_id),
            from_type: Set(RelationObjectType::Page),
            from_id: Set(translation_model.page_id),
            created_by: Set(updated_by),
            created_at: Set(timestamp),
            metadata: Set(metadata_json),
            ..Default::default()
        };
        new_relation.insert(txn).await.or_raise(make_error)?;

        Self::get_page_translations_by_id(ctx, translation_model.page_id).await
    }

    pub async fn remove_page_translation(
        ctx: &ServiceContext<'_>,
        RemovePageTranslation {
            site_id,
            page,
            removed_by,
        }: RemovePageTranslation<'_>,
    ) -> Result<bool> {
        let make_error = || {
            Error::new(
                "failed to remove cross-wiki page translation relation",
                ErrorType::PageTranslationRelation,
            )
        };

        let page_model = PageService::get(ctx, site_id, page)
            .await
            .or_raise(make_error)?;
        let txn = ctx.transaction();
        let existing_rows = relation::Entity::find()
            .filter(active_page_translation_condition())
            .filter(relation::Column::FromId.eq(page_model.page_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        if existing_rows.is_empty() {
            return Ok(false);
        }

        let timestamp = now();
        for existing in existing_rows {
            let mut active: relation::ActiveModel = existing.into();
            active.deleted_by = Set(Some(removed_by));
            active.deleted_at = Set(Some(timestamp));
            active.update(txn).await.or_raise(make_error)?;
        }

        Ok(true)
    }

    pub async fn get_page_translations(
        ctx: &ServiceContext<'_>,
        GetPageTranslations { site_id, page }: GetPageTranslations<'_>,
    ) -> Result<PageTranslationGroup> {
        let page_model = PageService::get(ctx, site_id, page).await.or_raise(|| {
            Error::new(
                "failed to resolve page for translation lookup",
                ErrorType::PageTranslationRelation,
            )
        })?;
        Self::get_page_translations_by_id(ctx, page_model.page_id).await
    }

    pub async fn get_page_translations_by_id(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<PageTranslationGroup> {
        let make_error = || {
            Error::new(
                format!("failed to fetch translations for page ID {page_id}"),
                ErrorType::PageTranslationRelation,
            )
        };

        let root_original_id = Self::resolve_translation_root(ctx, page_id).await?;
        let txn = ctx.transaction();

        let translation_rows = relation::Entity::find()
            .filter(active_page_translation_condition())
            .filter(relation::Column::DestId.eq(root_original_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        if translation_rows.is_empty() && root_original_id == page_id {
            return Ok(PageTranslationGroup::empty(page_id));
        }

        let mut page_ids = Vec::with_capacity(translation_rows.len() + 1);
        page_ids.push(root_original_id);
        let mut metadata_by_page_id: HashMap<i64, PageTranslationMetadata> =
            HashMap::new();
        for row in &translation_rows {
            page_ids.push(row.from_id);
            if let Ok(parsed) =
                serde_json::from_value::<PageTranslationMetadata>(row.metadata.clone())
            {
                metadata_by_page_id.insert(row.from_id, parsed);
            }
        }
        page_ids.sort_unstable();
        page_ids.dedup();

        let pages = page::Entity::find()
            .filter(page::Column::PageId.is_in(page_ids))
            .filter(page::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(make_error)?;

        if pages.is_empty() {
            return Ok(PageTranslationGroup::empty(page_id));
        }

        let mut site_ids: Vec<i64> = pages.iter().map(|p| p.site_id).collect();
        site_ids.sort_unstable();
        site_ids.dedup();
        let sites: HashMap<i64, site::Model> = site::Entity::find()
            .filter(site::Column::SiteId.is_in(site_ids))
            .filter(site::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|model| (model.site_id, model))
            .collect();

        let revision_ids: Vec<i64> =
            pages.iter().filter_map(|p| p.latest_revision_id).collect();
        let titles_by_revision: HashMap<i64, String> = if revision_ids.is_empty() {
            HashMap::new()
        } else {
            page_revision::Entity::find()
                .filter(page_revision::Column::RevisionId.is_in(revision_ids))
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|rev| (rev.revision_id, rev.title))
                .collect()
        };

        let mut original = None;
        let mut translations = Vec::new();

        for page_model in pages {
            let Some(site_model) = sites.get(&page_model.site_id) else {
                continue;
            };
            let is_original = page_model.page_id == root_original_id;
            let metadata = if is_original {
                None
            } else {
                metadata_by_page_id.get(&page_model.page_id).cloned()
            };
            let language = normalize_language_code(
                metadata.as_ref().and_then(|meta| meta.language.as_deref()),
                &site_model.locale,
            );
            let page_title = page_model
                .latest_revision_id
                .and_then(|rev_id| titles_by_revision.get(&rev_id).cloned())
                .unwrap_or_else(|| page_model.slug.clone());
            let url = build_cross_wiki_page_url(
                site_model.preferred_domain.as_deref(),
                &site_model.slug,
                &page_model.slug,
            );

            let entry = PageTranslationEntry {
                page_id: page_model.page_id,
                site_id: site_model.site_id,
                site_slug: site_model.slug.clone(),
                site_name: site_model.name.clone(),
                site_locale: site_model.locale.clone(),
                language,
                page_slug: page_model.slug,
                page_title,
                url,
                is_original,
                metadata,
            };

            if is_original {
                original = Some(entry);
            } else {
                translations.push(entry);
            }
        }

        sort_translation_entries(&mut translations);

        Ok(PageTranslationGroup {
            queried_page_id: page_id,
            original,
            translations,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PageTranslationEntry, PageTranslationGroup, PageTranslationKind,
        PageTranslationMetadata, build_cross_wiki_page_url, normalize_language_code,
        sort_translation_entries, validate_translation_link,
    };

    fn sample_entry(
        page_id: i64,
        site_slug: &str,
        language: &str,
        page_slug: &str,
        is_original: bool,
    ) -> PageTranslationEntry {
        PageTranslationEntry {
            page_id,
            site_id: page_id * 10,
            site_slug: site_slug.to_owned(),
            site_name: site_slug.to_owned(),
            site_locale: language.to_owned(),
            language: language.to_owned(),
            page_slug: page_slug.to_owned(),
            page_title: page_slug.to_owned(),
            url: build_cross_wiki_page_url(None, site_slug, page_slug),
            is_original,
            metadata: None,
        }
    }

    #[test]
    fn validates_self_link_and_transitive_cycles() {
        assert!(validate_translation_link(10, 10, &[]).is_err());
        assert!(validate_translation_link(20, 10, &[(10, 20)]).is_err());
        assert!(validate_translation_link(30, 20, &[(20, 10), (10, 30)]).is_err());
        assert!(validate_translation_link(30, 20, &[(20, 10)]).is_ok());
    }

    #[test]
    fn normalizes_language_codes_and_falls_back_to_site_locale() {
        assert_eq!(normalize_language_code(Some("  ZH_CN "), "ja"), "zh-cn");
        assert_eq!(normalize_language_code(Some("   "), "ja_JP"), "ja-jp");
        assert_eq!(normalize_language_code(None, ""), "und");
    }

    #[test]
    fn builds_cross_wiki_urls_from_preferred_domain_or_slug() {
        assert_eq!(
            build_cross_wiki_page_url(Some("scp-jp.wikijump.com"), "scp-jp", "scp-173"),
            "https://scp-jp.wikijump.com/scp-173"
        );
        assert_eq!(
            build_cross_wiki_page_url(
                Some("https://scp-wiki.wikijump.com/"),
                "scp-wiki",
                "/scp-173"
            ),
            "https://scp-wiki.wikijump.com/scp-173"
        );
        assert_eq!(
            build_cross_wiki_page_url(None, "scp-fr", "scp-173"),
            "https://scp-fr.wikijump.com/scp-173"
        );
    }

    #[test]
    fn sorts_entries_deterministically_and_filters_queried_page_from_peers() {
        let mut translations = vec![
            sample_entry(3, "scp-jp", "ja", "scp-173", false),
            sample_entry(2, "scp-fr", "fr", "scp-173", false),
            sample_entry(4, "scp-de", "de", "scp-173", false),
        ];
        sort_translation_entries(&mut translations);
        let langs: Vec<&str> = translations.iter().map(|e| e.language.as_str()).collect();
        assert_eq!(langs, vec!["de", "fr", "ja"]);

        let group = PageTranslationGroup {
            queried_page_id: 3,
            original: Some(sample_entry(1, "scp-wiki", "en", "scp-173", true)),
            translations,
        };
        let peer_ids: Vec<i64> = group.peer_entries().iter().map(|e| e.page_id).collect();
        assert_eq!(peer_ids, vec![1, 4, 2]);
    }

    #[test]
    fn translation_metadata_round_trips_json() {
        let meta = PageTranslationMetadata {
            kind: PageTranslationKind::Adaptation,
            language: Some(String::from("ja")),
            source_revision_number: Some(42),
            note: Some(String::from("Initial JP translation")),
        };
        let json = serde_json::to_string(&meta).expect("serialize metadata");
        let parsed: PageTranslationMetadata =
            serde_json::from_str(&json).expect("deserialize metadata");
        assert_eq!(parsed, meta);
    }
}
