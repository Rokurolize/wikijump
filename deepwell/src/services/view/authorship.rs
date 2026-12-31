/*
 * services/view/authorship.rs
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

use super::service::ViewService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::user::{self, Entity as User};
use crate::models::wikidot_user::{self, Entity as WikidotUser};
use crate::services::permission::PermissionService;
use crate::services::relation::{
    GetPageAttributions, PageAttribution, PageAttributionKind, RelationService,
};
use crate::services::{PageService, ServiceContext};
use crate::types::Reference;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use std::collections::{HashMap, HashSet};
use time::{Date, OffsetDateTime};

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageAuthorshipView<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageAuthorRoleEntry {
    pub user_id: i64,
    pub username: Option<String>,
    pub slug: Option<String>,
    pub attribution_type: PageAttributionKind,
    pub attribution_date: Date,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageCreatorInfo {
    pub user_id: i64,
    pub username: Option<String>,
    pub slug: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PageAuthorshipView {
    pub current_authors: Vec<PageAuthorRoleEntry>,
    pub publication_date: Option<Date>,
    pub other_roles: Vec<PageAuthorRoleEntry>,
    pub creator: Option<PageCreatorInfo>,
    pub has_explicit_attributions: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUserIdentity {
    pub username: Option<String>,
    pub slug: Option<String>,
}

/// Builds a unified, accessible authorship view separating current authors and
/// publication date, non-primary authorship roles (such as translators and
/// maintainers), and the original page creator and creation date.
pub fn build_page_authorship_view(
    attributions: &[PageAttribution],
    creator_raw: Option<(i64, OffsetDateTime)>,
    users: &HashMap<i64, ResolvedUserIdentity>,
) -> PageAuthorshipView {
    let lookup = |user_id: i64| -> (Option<String>, Option<String>) {
        match users.get(&user_id) {
            Some(identity) => (identity.username.clone(), identity.slug.clone()),
            None => (None, None),
        }
    };

    let creator = creator_raw.map(|(user_id, created_at)| {
        let (username, slug) = lookup(user_id);
        PageCreatorInfo {
            user_id,
            username,
            slug,
            created_at,
        }
    });

    let active_attributions = attributions
        .iter()
        .filter(|entry| entry.deleted_at.is_none() && entry.overwritten_at.is_none())
        .collect::<Vec<_>>();

    let has_explicit_attributions = !active_attributions.is_empty();
    let mut current_authors = Vec::new();
    let mut other_roles = Vec::new();

    for attribution in active_attributions {
        let (username, slug) = lookup(attribution.user_id);
        let role_entry = PageAuthorRoleEntry {
            user_id: attribution.user_id,
            username,
            slug,
            attribution_type: attribution.metadata.attribution_type,
            attribution_date: attribution.metadata.attribution_date,
        };

        if attribution.metadata.attribution_type.is_current_author() {
            current_authors.push(role_entry);
        } else {
            other_roles.push(role_entry);
        }
    }

    current_authors.sort_by(|left, right| {
        left.attribution_type
            .cmp(&right.attribution_type)
            .then_with(|| left.attribution_date.cmp(&right.attribution_date))
            .then_with(|| left.user_id.cmp(&right.user_id))
    });
    other_roles.sort_by(|left, right| {
        left.attribution_type
            .cmp(&right.attribution_type)
            .then_with(|| left.attribution_date.cmp(&right.attribution_date))
            .then_with(|| left.user_id.cmp(&right.user_id))
    });

    if current_authors.is_empty()
        && let Some(creator_info) = creator.as_ref()
    {
        current_authors.push(PageAuthorRoleEntry {
            user_id: creator_info.user_id,
            username: creator_info.username.clone(),
            slug: creator_info.slug.clone(),
            attribution_type: PageAttributionKind::Author,
            attribution_date: creator_info.created_at.date(),
        });
    }

    let publication_date = current_authors
        .iter()
        .filter(|entry| entry.attribution_type == PageAttributionKind::Author)
        .map(|entry| entry.attribution_date)
        .min()
        .or_else(|| {
            current_authors
                .iter()
                .map(|entry| entry.attribution_date)
                .min()
        })
        .or_else(|| creator.as_ref().map(|info| info.created_at.date()));

    PageAuthorshipView {
        current_authors,
        publication_date,
        other_roles,
        creator,
        has_explicit_attributions,
    }
}

async fn resolve_user_identities(
    ctx: &ServiceContext<'_>,
    user_ids: impl IntoIterator<Item = i64>,
) -> Result<HashMap<i64, ResolvedUserIdentity>> {
    let ids = user_ids.into_iter().collect::<HashSet<_>>();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    let make_error = || {
        Error::new(
            "failed to resolve authorship user identities",
            ErrorType::PageAttributionRelation,
        )
    };
    let txn = ctx.transaction();

    let wikijump_rows = User::find()
        .select_only()
        .column(user::Column::UserId)
        .column(user::Column::Name)
        .column(user::Column::Slug)
        .filter(user::Column::UserId.is_in(ids.iter().copied()))
        .into_tuple::<(i64, String, String)>()
        .all(txn)
        .await
        .or_raise(make_error)?;

    let mut identities = wikijump_rows
        .into_iter()
        .map(|(user_id, name, slug)| {
            (
                user_id,
                ResolvedUserIdentity {
                    username: Some(name),
                    slug: Some(slug),
                },
            )
        })
        .collect::<HashMap<_, _>>();

    let missing_wikidot_ids = ids
        .into_iter()
        .filter(|id| !identities.contains_key(id))
        .filter_map(|id| i32::try_from(id).ok())
        .collect::<Vec<_>>();

    if !missing_wikidot_ids.is_empty() {
        let wikidot_rows = WikidotUser::find()
            .select_only()
            .column(wikidot_user::Column::UserId)
            .column(wikidot_user::Column::Name)
            .column(wikidot_user::Column::Slug)
            .filter(wikidot_user::Column::UserId.is_in(missing_wikidot_ids))
            .into_tuple::<(i32, Option<String>, Option<String>)>()
            .all(txn)
            .await
            .or_raise(make_error)?;

        for (user_id, name, slug) in wikidot_rows {
            identities.insert(
                i64::from(user_id),
                ResolvedUserIdentity {
                    username: name,
                    slug,
                },
            );
        }
    }

    Ok(identities)
}

async fn fetch_page_creator_raw(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
) -> Result<Option<(i64, OffsetDateTime)>> {
    let make_error = || {
        Error::new(
            format!("failed to load creator revision for page ID {page_id}"),
            ErrorType::PageRevision,
        )
    };
    let row = PageRevision::find()
        .select_only()
        .column(page_revision::Column::UserId)
        .column(page_revision::Column::CreatedAt)
        .filter(page_revision::Column::SiteId.eq(site_id))
        .filter(page_revision::Column::PageId.eq(page_id))
        .order_by_asc(page_revision::Column::RevisionNumber)
        .limit(1)
        .into_tuple::<(i64, OffsetDateTime)>()
        .one(ctx.transaction())
        .await
        .or_raise(make_error)?;
    Ok(row)
}

impl ViewService {
    pub(super) async fn build_authorship_for_page(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        attributions: &[PageAttribution],
    ) -> Result<PageAuthorshipView> {
        let creator_raw = fetch_page_creator_raw(ctx, site_id, page_id).await?;
        let mut user_ids = attributions
            .iter()
            .map(|entry| entry.user_id)
            .collect::<Vec<_>>();
        if let Some((creator_id, _)) = creator_raw {
            user_ids.push(creator_id);
        }
        let identities = resolve_user_identities(ctx, user_ids).await?;
        Ok(build_page_authorship_view(
            attributions,
            creator_raw,
            &identities,
        ))
    }

    pub async fn authorship(
        ctx: &ServiceContext<'_>,
        input: GetPageAuthorshipView<'_>,
    ) -> Result<PageAuthorshipView> {
        let make_error =
            || Error::new("failed to get page authorship view", ErrorType::Page);
        let Some(page) = PageService::get_optional(ctx, input.site_id, input.page)
            .await
            .or_raise(make_error)?
        else {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        };
        let can_view = PermissionService::check_user_can_view_page(
            ctx,
            ctx.request().user_id,
            &page,
        )
        .await
        .or_raise(make_error)?;
        if !can_view {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        }

        let attributions = RelationService::get_page_attributions(
            ctx,
            GetPageAttributions {
                site_id: input.site_id,
                page: Reference::Id(page.page_id),
            },
        )
        .await
        .or_raise(make_error)?;

        Self::build_authorship_for_page(ctx, input.site_id, page.page_id, &attributions)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GetPageAuthorshipView, PageAuthorRoleEntry, PageAuthorshipView, PageCreatorInfo,
        ResolvedUserIdentity, ViewService, build_page_authorship_view,
        resolve_user_identities,
    };
    use crate::error::exn_any_error;
    use crate::error::prelude::{ErrorType, Result};
    use crate::models::relation;
    use crate::services::context::test_database::{TestDatabase, row};
    use crate::services::context::test_state::{sample_page, sample_site};
    use crate::services::context::{RequestContext, ServiceContext};
    use crate::services::relation::{
        PageAttribution, PageAttributionKind, PageAttributionMetadata,
    };
    use crate::types::{Action, Reference, RelationObjectType, RelationType, Resource};
    use sea_orm::Value;
    use std::collections::HashMap;
    use time::OffsetDateTime;
    use time::macros::{date, datetime};

    fn make_attribution(
        user_id: i64,
        kind: PageAttributionKind,
        attribution_date: time::Date,
    ) -> PageAttribution {
        PageAttribution {
            relation_id: user_id,
            page_id: 42,
            user_id,
            created_by: 1,
            created_at: datetime!(2026-01-01 00:00:00 UTC),
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
            metadata: PageAttributionMetadata {
                attribution_type: kind,
                attribution_date,
            },
        }
    }

    #[test]
    fn separates_current_authors_other_roles_and_creator() {
        let mut users = HashMap::new();
        users.insert(
            1,
            ResolvedUserIdentity {
                username: Some("StaffPoster".to_owned()),
                slug: Some("staffposter".to_owned()),
            },
        );
        users.insert(
            2,
            ResolvedUserIdentity {
                username: Some("OriginalAuthor".to_owned()),
                slug: Some("originalauthor".to_owned()),
            },
        );
        users.insert(
            3,
            ResolvedUserIdentity {
                username: Some("RewriteAuthor".to_owned()),
                slug: Some("rewriteauthor".to_owned()),
            },
        );
        users.insert(
            4,
            ResolvedUserIdentity {
                username: Some("JpTranslator".to_owned()),
                slug: Some("jptranslator".to_owned()),
            },
        );

        let attributions = vec![
            make_attribution(4, PageAttributionKind::Translator, date!(2025 - 04 - 10)),
            make_attribution(3, PageAttributionKind::Rewrite, date!(2024 - 08 - 01)),
            make_attribution(2, PageAttributionKind::Author, date!(2020 - 03 - 15)),
        ];
        let view = build_page_authorship_view(
            &attributions,
            Some((1, datetime!(2020-03-14 23:00:00 UTC))),
            &users,
        );

        assert!(view.has_explicit_attributions);
        assert_eq!(view.publication_date, Some(date!(2020 - 03 - 15)));
        assert_eq!(
            view.current_authors,
            vec![
                PageAuthorRoleEntry {
                    user_id: 2,
                    username: Some("OriginalAuthor".to_owned()),
                    slug: Some("originalauthor".to_owned()),
                    attribution_type: PageAttributionKind::Author,
                    attribution_date: date!(2020 - 03 - 15),
                },
                PageAuthorRoleEntry {
                    user_id: 3,
                    username: Some("RewriteAuthor".to_owned()),
                    slug: Some("rewriteauthor".to_owned()),
                    attribution_type: PageAttributionKind::Rewrite,
                    attribution_date: date!(2024 - 08 - 01),
                },
            ]
        );
        assert_eq!(
            view.other_roles,
            vec![PageAuthorRoleEntry {
                user_id: 4,
                username: Some("JpTranslator".to_owned()),
                slug: Some("jptranslator".to_owned()),
                attribution_type: PageAttributionKind::Translator,
                attribution_date: date!(2025 - 04 - 10),
            }]
        );
        assert_eq!(
            view.creator,
            Some(PageCreatorInfo {
                user_id: 1,
                username: Some("StaffPoster".to_owned()),
                slug: Some("staffposter".to_owned()),
                created_at: datetime!(2020-03-14 23:00:00 UTC),
            })
        );
    }

    #[test]
    fn falls_back_to_creator_when_no_explicit_attributions_exist() {
        let mut users = HashMap::new();
        users.insert(
            9,
            ResolvedUserIdentity {
                username: Some("Creator".to_owned()),
                slug: Some("creator".to_owned()),
            },
        );

        let view = build_page_authorship_view(
            &[],
            Some((9, datetime!(2026-06-01 12:00:00 UTC))),
            &users,
        );

        assert!(!view.has_explicit_attributions);
        assert_eq!(view.publication_date, Some(date!(2026 - 06 - 01)));
        assert_eq!(view.current_authors.len(), 1);
        assert_eq!(view.current_authors[0].user_id, 9);
        assert!(view.other_roles.is_empty());
        assert_eq!(view.creator.as_ref().map(|c| c.user_id), Some(9));
    }

    #[test]
    fn credits_of_one_day_are_listed_by_user() {
        let day = date!(2025 - 04 - 10);
        let attributions = [
            (4, PageAttributionKind::Maintainer),
            (2, PageAttributionKind::Author),
            (3, PageAttributionKind::Maintainer),
            (1, PageAttributionKind::Author),
        ]
        .map(|(user_id, kind)| make_attribution(user_id, kind, day));
        let view = build_page_authorship_view(&attributions, None, &HashMap::new());

        let ids = |entries: &[PageAuthorRoleEntry]| -> Vec<i64> {
            entries.iter().map(|entry| entry.user_id).collect()
        };
        assert_eq!(ids(&view.current_authors), [1, 2]);
        assert_eq!(ids(&view.other_roles), [3, 4]);
        assert_eq!(view.current_authors[0].username, None);
        assert_eq!(view.publication_date, Some(day));
        assert_eq!(view.creator, None);
    }

    #[test]
    fn a_page_credited_only_for_rewrites_was_published_with_the_first_of_them() {
        let attributions = [
            (4, PageAttributionKind::Translator, date!(2019 - 01 - 01)),
            (3, PageAttributionKind::Rewrite, date!(2024 - 08 - 01)),
            (2, PageAttributionKind::Rewrite, date!(2023 - 02 - 03)),
        ]
        .map(|(user_id, kind, day)| make_attribution(user_id, kind, day));
        let creator = Some((1, datetime!(2020-03-14 23:00:00 UTC)));
        let view = build_page_authorship_view(&attributions, creator, &HashMap::new());
        assert_eq!(view.current_authors.len(), 2);
        assert_eq!(view.publication_date, Some(date!(2023 - 02 - 03)));
    }

    #[test]
    fn a_page_without_revisions_or_credits_has_no_publication_date() {
        let view = build_page_authorship_view(&[], None, &HashMap::new());
        assert_eq!(view.publication_date, None);
        assert!(view.current_authors.is_empty());
        assert!(!view.has_explicit_attributions);
    }

    fn page_credited_to_user_3() -> TestDatabase {
        let credit = relation::Model {
            relation_id: 1,
            relation_type: RelationType::PageAttribution,
            dest_type: RelationObjectType::Page,
            dest_id: 10,
            from_type: RelationObjectType::User,
            from_id: 3,
            metadata: serde_json::json!({
                "attribution_type": "author",
                "attribution_date": "2026-01-01",
            }),
            created_by: 3,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        };
        TestDatabase::new()
            .rows("FROM \"page\"", [sample_page()])
            .rows("FROM \"site\"", [sample_site()])
            .rows(["FROM \"relation\"", "'page-attribution'"], [credit])
            .rows(
                "FROM \"page_revision\"",
                [row([
                    ("0", Value::from(4_i64)),
                    ("1", Value::from(OffsetDateTime::UNIX_EPOCH)),
                ])],
            )
            .rows(
                "FROM \"user\"",
                [row([
                    ("0", Value::from(3_i64)),
                    ("1", Value::from("Writer")),
                    ("2", Value::from("writer")),
                ])],
            )
            .rows(
                "FROM \"wikidot_user\"",
                [row([
                    ("0", Value::from(4_i32)),
                    ("1", Value::from("Importer")),
                    ("2", Value::from(None::<String>)),
                ])],
            )
            .request(RequestContext {
                user_id: Some(2),
                site_id: Some(1),
                ..Default::default()
            })
    }

    async fn authorship(ctx: &ServiceContext<'_>) -> Result<PageAuthorshipView> {
        ViewService::authorship(
            ctx,
            GetPageAuthorshipView {
                site_id: 1,
                page: Reference::Id(10),
            },
        )
        .await
    }

    #[tokio::test]
    async fn authorship_names_wikijump_authors_and_wikidot_creators() {
        let runtime = page_credited_to_user_3()
            .grants([(Resource::Page, Action::View)])
            .start()
            .await;
        let view = authorship(&runtime.ctx()).await.unwrap();
        assert_eq!(view.current_authors.len(), 1);
        assert_eq!(view.current_authors[0].username.as_deref(), Some("Writer"));
        assert_eq!(view.publication_date, Some(date!(2026 - 01 - 01)));
        assert_eq!(
            view.creator,
            Some(PageCreatorInfo {
                user_id: 4,
                username: Some("Importer".to_owned()),
                slug: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
            }),
        );
        assert_eq!(runtime.count(["FROM \"wikidot_user\"", "IN (4)"]), 1);

        let failed = runtime.assert_every_failure_is_reported(authorship).await;
        assert!(failed >= 6, "{failed}");
    }

    #[tokio::test]
    async fn authorship_of_a_missing_or_hidden_page_is_denied_alike() {
        for database in [TestDatabase::new(), page_credited_to_user_3()] {
            let runtime = database.start().await;
            let error = authorship(&runtime.ctx()).await.unwrap_err();
            assert!(exn_any_error(&error, |error| {
                matches!(error.error_type, ErrorType::PermissionDenied)
            }));
            assert_eq!(runtime.count("'page-attribution'"), 0);
        }
    }

    #[tokio::test]
    async fn no_users_need_no_lookup() {
        let runtime = TestDatabase::new().start().await;
        let users = resolve_user_identities(&runtime.ctx(), []).await.unwrap();
        assert!(users.is_empty());
        assert_eq!(runtime.statements(), ["BEGIN"]);
    }
}
