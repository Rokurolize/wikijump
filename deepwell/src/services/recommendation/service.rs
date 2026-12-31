/*
 * services/recommendation/service.rs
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

use super::structs::{
    CandidateArticle, RecommendationReason, RecommendedPage, SimilarPagesInput,
    UserRecommendationsInput,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::page_vote::{self, Entity as PageVote};
use crate::services::ServiceContext;
use crate::services::render::ViewablePageRef;
use crate::services::search::SearchService;
use sea_orm::{
    ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const DEFAULT_RECOMMENDATION_LIMIT: usize = 10;
const MAX_RECOMMENDATION_LIMIT: usize = 50;
const MAX_CANDIDATE_PAGES: u64 = 1_000;
const TAG_SIMILARITY_WEIGHT: f64 = 0.55;
const VOTER_SIMILARITY_WEIGHT: f64 = 0.45;

pub fn normalize_recommendation_limit(limit: Option<usize>) -> usize {
    limit
        .unwrap_or(DEFAULT_RECOMMENDATION_LIMIT)
        .clamp(1, MAX_RECOMMENDATION_LIMIT)
}

fn public_tag_set(tags: &[String]) -> BTreeSet<String> {
    tags.iter()
        .map(|tag| tag.trim().to_ascii_lowercase())
        .filter(|tag| !tag.is_empty() && !tag.starts_with('_'))
        .collect()
}

fn compare_recommendations(a: &RecommendedPage, b: &RecommendedPage) -> Ordering {
    b.score
        .partial_cmp(&a.score)
        .unwrap_or(Ordering::Equal)
        .then_with(|| a.page_id.cmp(&b.page_id))
}

/// Ranks articles similar to `seed` using public-tag Jaccard overlap and
/// positive-voter cosine similarity.
pub fn rank_similar_articles(
    seed: &CandidateArticle,
    candidates: &[CandidateArticle],
    limit: usize,
) -> Vec<RecommendedPage> {
    let limit = normalize_recommendation_limit(Some(limit));
    let seed_tags = public_tag_set(&seed.tags);
    let mut results = Vec::new();

    for candidate in candidates {
        if candidate.page_id == seed.page_id {
            continue;
        }
        let cand_tags = public_tag_set(&candidate.tags);
        let shared_tags: Vec<String> =
            seed_tags.intersection(&cand_tags).cloned().collect();
        let union_tags = seed_tags.union(&cand_tags).count();
        let tag_score = if union_tags > 0 {
            shared_tags.len() as f64 / union_tags as f64
        } else {
            0.0
        };

        let shared_voters = seed
            .upvoter_ids
            .intersection(&candidate.upvoter_ids)
            .count();
        let voter_denom =
            ((seed.upvoter_ids.len() * candidate.upvoter_ids.len()) as f64).sqrt();
        let voter_score = if voter_denom > 0.0 {
            shared_voters as f64 / voter_denom
        } else {
            0.0
        };

        let combined =
            (tag_score * TAG_SIMILARITY_WEIGHT) + (voter_score * VOTER_SIMILARITY_WEIGHT);
        if combined <= 0.0 {
            continue;
        }

        let mut reasons = Vec::new();
        if !shared_tags.is_empty() {
            reasons.push(RecommendationReason::SharedTags { tags: shared_tags });
        }
        if shared_voters > 0 {
            reasons.push(RecommendationReason::SimilarVoters {
                overlap_count: shared_voters,
            });
        }

        results.push(RecommendedPage {
            page_id: candidate.page_id,
            slug: candidate.slug.clone(),
            title: candidate.title.clone(),
            tags: candidate.tags.clone(),
            score: (combined * 10_000.0).round() / 10_000.0,
            reasons,
        });
    }

    results.sort_by(compare_recommendations);
    results.truncate(limit);
    results
}

/// Recommends unread/unvoted articles for `user_id` based on the pages they
/// previously upvoted (`liked`), combining tag affinity and co-voter overlap.
pub fn rank_user_recommendations(
    liked: &[&CandidateArticle],
    candidates: &[CandidateArticle],
    user_id: i64,
    exclude_authored: bool,
    limit: usize,
) -> Vec<RecommendedPage> {
    if liked.is_empty() {
        return Vec::new();
    }
    let limit = normalize_recommendation_limit(Some(limit));
    let liked_ids: BTreeSet<i64> = liked.iter().map(|page| page.page_id).collect();

    let mut tag_weights: BTreeMap<String, f64> = BTreeMap::new();
    let mut peer_voter_weights: HashMap<i64, f64> = HashMap::new();

    for page in liked {
        for tag in public_tag_set(&page.tags) {
            *tag_weights.entry(tag).or_insert(0.0) += 1.0;
        }
        for &voter_id in &page.upvoter_ids {
            if voter_id != user_id {
                *peer_voter_weights.entry(voter_id).or_insert(0.0) += 1.0;
            }
        }
    }

    let total_tag_weight: f64 = tag_weights.values().sum();
    let total_peer_weight: f64 = peer_voter_weights.values().sum();
    let mut results = Vec::new();

    for candidate in candidates {
        if liked_ids.contains(&candidate.page_id)
            || candidate.upvoter_ids.contains(&user_id)
        {
            continue;
        }
        if exclude_authored && candidate.author_user_id == Some(user_id) {
            continue;
        }

        let cand_tags = public_tag_set(&candidate.tags);
        let mut matched_tags = Vec::new();
        let mut matched_tag_weight = 0.0;
        for tag in &cand_tags {
            if let Some(&weight) = tag_weights.get(tag) {
                matched_tags.push(tag.clone());
                matched_tag_weight += weight;
            }
        }
        let tag_score = if total_tag_weight > 0.0 && !cand_tags.is_empty() {
            (matched_tag_weight / total_tag_weight).min(1.0)
        } else {
            0.0
        };

        let mut overlap_count = 0usize;
        let mut matched_peer_weight = 0.0;
        for &voter_id in &candidate.upvoter_ids {
            if let Some(&weight) = peer_voter_weights.get(&voter_id) {
                overlap_count += 1;
                matched_peer_weight += weight;
            }
        }
        let voter_score = if total_peer_weight > 0.0 {
            (matched_peer_weight / total_peer_weight).min(1.0)
        } else {
            0.0
        };

        let combined = (tag_score * 0.5) + (voter_score * 0.5);
        if combined <= 0.0 {
            continue;
        }

        let mut reasons = Vec::new();
        if !matched_tags.is_empty() {
            reasons.push(RecommendationReason::SharedTags { tags: matched_tags });
        }
        if overlap_count > 0 {
            reasons.push(RecommendationReason::SimilarVoters { overlap_count });
        }

        results.push(RecommendedPage {
            page_id: candidate.page_id,
            slug: candidate.slug.clone(),
            title: candidate.title.clone(),
            tags: candidate.tags.clone(),
            score: (combined * 10_000.0).round() / 10_000.0,
            reasons,
        });
    }

    results.sort_by(compare_recommendations);
    results.truncate(limit);
    results
}

#[derive(Debug)]
pub struct RecommendationService;

impl RecommendationService {
    async fn load_site_candidates(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<CandidateArticle>> {
        let make_error = || {
            Error::new(
                format!("failed to load recommendation candidates for site ID {site_id}"),
                ErrorType::Page,
            )
        };
        let txn = ctx.transaction();
        let mut pages = Page::find()
            .filter(page::Column::SiteId.eq(site_id))
            .filter(page::Column::DeletedAt.is_null())
            .filter(page::Column::LatestRevisionId.is_not_null())
            .order_by_desc(page::Column::PageId)
            .limit(MAX_CANDIDATE_PAGES)
            .select_only()
            .columns([
                page::Column::PageId,
                page::Column::Slug,
                page::Column::LatestRevisionId,
                page::Column::PageCategoryId,
            ])
            .into_tuple::<(i64, String, i64, i64)>()
            .all(txn)
            .await
            .or_raise(make_error)?;

        let scanned = pages
            .iter()
            .map(|(page_id, slug, _, category_id)| ViewablePageRef {
                page_id: *page_id,
                site_id,
                page_category_id: Some(*category_id),
                slug: Some(slug.clone()),
            })
            .collect::<Vec<_>>();
        let mut viewable =
            SearchService::page_view_decisions(ctx, ctx.request().user_id, &scanned)
                .await
                .or_raise(make_error)?
                .into_iter();
        pages.retain(|_| viewable.next() == Some(true));

        if pages.is_empty() {
            return Ok(Vec::new());
        }

        let revision_ids = pages.iter().map(|(_, _, revision_id, _)| *revision_id);
        let page_ids = pages.iter().map(|(page_id, ..)| *page_id);

        let mut revisions: HashMap<i64, (String, Vec<String>, i64)> =
            PageRevision::find()
                .filter(page_revision::Column::RevisionId.is_in(revision_ids))
                .select_only()
                .columns([
                    page_revision::Column::RevisionId,
                    page_revision::Column::Title,
                    page_revision::Column::Tags,
                    page_revision::Column::UserId,
                ])
                .into_tuple::<(i64, String, Vec<String>, i64)>()
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|(revision_id, title, tags, user_id)| {
                    (revision_id, (title, tags, user_id))
                })
                .collect();

        let votes = PageVote::find()
            .filter(
                Condition::all()
                    .add(page_vote::Column::PageId.is_in(page_ids))
                    .add(page_vote::Column::DeletedAt.is_null())
                    .add(page_vote::Column::DisabledAt.is_null())
                    .add(page_vote::Column::Value.gt(0)),
            )
            .select_only()
            .columns([page_vote::Column::PageId, page_vote::Column::UserId])
            .into_tuple::<(i64, i64)>()
            .all(txn)
            .await
            .or_raise(make_error)?;
        let mut upvoters_by_page: HashMap<i64, BTreeSet<i64>> = HashMap::new();
        for (page_id, user_id) in votes {
            upvoters_by_page.entry(page_id).or_default().insert(user_id);
        }

        let mut candidates = Vec::with_capacity(pages.len());
        for (page_id, slug, revision_id, _) in pages {
            let Some((title, tags, user_id)) = revisions.remove(&revision_id) else {
                continue;
            };
            candidates.push(CandidateArticle {
                page_id,
                slug,
                title,
                tags,
                upvoter_ids: upvoters_by_page.remove(&page_id).unwrap_or_default(),
                author_user_id: Some(user_id),
            });
        }
        Ok(candidates)
    }

    pub async fn similar_pages(
        ctx: &ServiceContext<'_>,
        input: SimilarPagesInput,
    ) -> Result<Vec<RecommendedPage>> {
        let candidates = Self::load_site_candidates(ctx, input.site_id).await?;
        let Some(seed) = candidates.iter().find(|c| c.page_id == input.page_id) else {
            return Ok(Vec::new());
        };
        let limit = normalize_recommendation_limit(input.limit);
        Ok(rank_similar_articles(seed, &candidates, limit))
    }

    pub async fn recommend_for_user(
        ctx: &ServiceContext<'_>,
        input: UserRecommendationsInput,
    ) -> Result<Vec<RecommendedPage>> {
        let candidates = Self::load_site_candidates(ctx, input.site_id).await?;
        let liked: Vec<&CandidateArticle> = candidates
            .iter()
            .filter(|c| c.upvoter_ids.contains(&input.user_id))
            .collect();
        let limit = normalize_recommendation_limit(input.limit);
        Ok(rank_user_recommendations(
            &liked,
            &candidates,
            input.user_id,
            input.exclude_authored,
            limit,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{sample_site, state_with_database};
    use crate::types::{Action, Permission, Resource};
    use sea_orm::{
        DatabaseTransaction, DbBackend, IntoMockRow, MockDatabase, MockRow,
        TransactionTrait, Value,
    };
    use std::collections::HashSet;

    fn row<const N: usize>(cells: [(&'static str, Value); N]) -> MockRow {
        BTreeMap::from(cells).into_mock_row()
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    async fn statements(
        state: ServerState,
        transaction: DatabaseTransaction,
    ) -> Vec<String> {
        transaction.commit().await.unwrap();
        state
            .database
            .clone()
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql != "BEGIN" && sql != "COMMIT")
            .collect()
    }

    fn article(
        page_id: i64,
        slug: &str,
        tags: &[&str],
        upvoters: &[i64],
        author: Option<i64>,
    ) -> CandidateArticle {
        CandidateArticle {
            page_id,
            slug: slug.to_owned(),
            title: slug.to_uppercase(),
            tags: tags.iter().map(|s| (*s).to_owned()).collect(),
            upvoter_ids: upvoters.iter().copied().collect(),
            author_user_id: author,
        }
    }

    #[test]
    fn similar_articles_ranks_by_tag_and_voter_overlap_ignoring_hidden_tags() {
        let seed = article(
            1,
            "scp-173",
            &["scp", "euclid", "statue", "_cc"],
            &[10, 20, 30],
            Some(100),
        );
        let strong_match = article(
            2,
            "scp-096",
            &["scp", "euclid", "humanoid", "_cc"],
            &[10, 20, 40],
            Some(101),
        );
        let tag_only = article(3, "scp-049", &["scp", "euclid"], &[99], Some(102));
        let unrelated = article(4, "essay-writing", &["essay", "_cc"], &[88], Some(103));

        let recs = rank_similar_articles(
            &seed,
            &[seed.clone(), unrelated, tag_only, strong_match],
            5,
        );
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].page_id, 2);
        assert_eq!(recs[1].page_id, 3);
        assert!(recs[0].score > recs[1].score);
        assert!(recs[0].reasons.iter().any(|r| matches!(
            r,
            RecommendationReason::SharedTags { tags } if tags == &vec!["euclid".to_owned(), "scp".to_owned()]
        )));
        assert!(recs[0].reasons.iter().any(|r| matches!(
            r,
            RecommendationReason::SimilarVoters { overlap_count: 2 }
        )));
    }

    #[test]
    fn user_recommendations_exclude_already_liked_and_authored_pages() {
        let liked_a = article(1, "tale-a", &["tale", "horror"], &[1, 2, 3], Some(50));
        let liked_b = article(2, "tale-b", &["tale", "mystery"], &[1, 2], Some(51));
        let authored = article(3, "my-tale", &["tale", "horror"], &[2, 3], Some(1));
        let candidate_best =
            article(4, "tale-c", &["tale", "horror"], &[2, 3, 4], Some(52));
        let candidate_weaker = article(5, "tale-d", &["mystery"], &[9], Some(53));

        let all = vec![
            liked_a.clone(),
            liked_b.clone(),
            authored,
            candidate_best,
            candidate_weaker,
        ];
        let recs = rank_user_recommendations(&[&liked_a, &liked_b], &all, 1, true, 10);
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].page_id, 4);
        assert_eq!(recs[1].page_id, 5);
        assert!(recs[0].score > recs[1].score);
    }

    #[test]
    fn user_recommendations_returns_empty_on_cold_start() {
        let all = vec![article(1, "scp-001", &["scp"], &[2, 3], Some(50))];
        assert!(rank_user_recommendations(&[], &all, 1, true, 10).is_empty());
    }

    #[test]
    fn recommendation_limit_clamps_to_safe_bounds() {
        assert_eq!(normalize_recommendation_limit(None), 10);
        assert_eq!(normalize_recommendation_limit(Some(0)), 1);
        assert_eq!(normalize_recommendation_limit(Some(999)), 50);
    }

    #[tokio::test]
    async fn loading_candidates_reads_only_the_ranked_columns() {
        let candidate_rows = || {
            [
                vec![
                    row([
                        ("0", Value::from(2i64)),
                        ("1", Value::from("scp-096")),
                        ("2", Value::from(22i64)),
                        ("3", Value::from(5i64)),
                    ]),
                    row([
                        ("0", Value::from(1i64)),
                        ("1", Value::from("scp-173")),
                        ("2", Value::from(21i64)),
                        ("3", Value::from(5i64)),
                    ]),
                    row([
                        ("0", Value::from(3i64)),
                        ("1", Value::from("no-revision")),
                        ("2", Value::from(23i64)),
                        ("3", Value::from(5i64)),
                    ]),
                ],
                Vec::new(),
                [(21i64, "SCP-173"), (22, "SCP-096")]
                    .map(|(revision_id, title)| {
                        row([
                            ("0", Value::from(revision_id)),
                            ("1", Value::from(title)),
                            ("2", Value::from(vec!["euclid".to_owned()])),
                            ("3", Value::from(9i64)),
                        ])
                    })
                    .to_vec(),
                [(1i64, 42i64), (1, 50), (2, 50)]
                    .map(|(page_id, user_id)| {
                        row([("0", Value::from(page_id)), ("1", Value::from(user_id))])
                    })
                    .to_vec(),
            ]
        };
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results(candidate_rows())
                .append_query_results(candidate_rows()),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(1, &sample_site());
        ctx.cache_user_permissions_without_page_roles(
            None,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            }]),
        );
        ctx.cache_category_scoped_permission(1, Resource::Page, 5, Action::View, false);

        let similar = RecommendationService::similar_pages(
            &ctx,
            SimilarPagesInput {
                site_id: 1,
                page_id: 1,
                limit: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(similar.len(), 1);
        assert_eq!(similar[0].title, "SCP-096");

        let personal = RecommendationService::recommend_for_user(
            &ctx,
            UserRecommendationsInput {
                site_id: 1,
                user_id: 42,
                limit: None,
                exclude_authored: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(personal.len(), 1);
        assert_eq!(personal[0].page_id, 2);

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert_eq!(statements.len(), 8);
        assert!(!statements[0].contains("theme_custom_css"));
        assert!(!statements[2].contains("compiled_body_html_hash"));
    }
}
