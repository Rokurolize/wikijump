/*
 * services/short_link/service.rs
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
    EncodeShortLinkInput, EncodeShortLinkOutput, ResolvedShortLink, ShortLinkTarget,
    ShortLinkTargetType,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_category::{self, Entity as ForumCategory};
use crate::models::forum_thread::{self, Entity as ForumThread};
use crate::models::page::{self, Entity as Page};
use crate::services::ServiceContext;
use crate::services::forum_access::ForumAccessService;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Reference, Resource};
use data_encoding::BASE64URL_NOPAD;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

pub fn encode_short_id(id: i64) -> Result<String> {
    if id <= 0 {
        bail!(Error::new(
            format!("short link ID must be positive, got {id}"),
            ErrorType::BadRequest,
        ));
    }

    let bytes = (id as u64).to_be_bytes();
    let first_non_zero = bytes
        .iter()
        .position(|&byte| byte != 0)
        .unwrap_or(bytes.len() - 1);
    Ok(BASE64URL_NOPAD.encode(&bytes[first_non_zero..]))
}

pub fn decode_short_id(code: &str) -> Result<i64> {
    if code.is_empty() {
        bail!(Error::new(
            "short link code cannot be empty",
            ErrorType::BadRequest,
        ));
    }

    let bytes = BASE64URL_NOPAD.decode(code.as_bytes()).map_err(|_| {
        Error::new(
            format!("short link code '{code}' is not valid URL-safe base64"),
            ErrorType::BadRequest,
        )
    })?;

    if bytes.is_empty() || bytes.len() > 8 {
        bail!(Error::new(
            format!("short link code '{code}' has invalid byte length"),
            ErrorType::BadRequest,
        ));
    }

    if bytes[0] == 0 {
        bail!(Error::new(
            format!("short link code '{code}' is not in canonical form"),
            ErrorType::BadRequest,
        ));
    }

    let mut padded = [0u8; 8];
    padded[8 - bytes.len()..].copy_from_slice(&bytes);
    let raw = u64::from_be_bytes(padded);
    let id = i64::try_from(raw).map_err(|_| {
        Error::new(
            format!("short link code '{code}' overflows 64-bit signed ID"),
            ErrorType::BadRequest,
        )
    })?;

    Ok(id)
}

impl ShortLinkTarget {
    pub fn to_short_path(self) -> Result<String> {
        let code = encode_short_id(self.id())?;
        Ok(match self {
            Self::Page(_) => format!("/{code}"),
            Self::ForumThread(_) => format!("/t/{code}"),
            Self::ForumCategory(_) => format!("/c/{code}"),
        })
    }

    pub fn to_short_url(self, domain: &str) -> Result<String> {
        let domain = domain.trim().trim_end_matches('/');
        if domain.is_empty() {
            bail!(Error::new(
                "short link domain cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        let path = self.to_short_path()?;
        if domain.starts_with("http://") || domain.starts_with("https://") {
            Ok(format!("{domain}{path}"))
        } else {
            Ok(format!("https://{domain}{path}"))
        }
    }

    pub fn parse_short_path(path: &str) -> Result<Self> {
        let trimmed = path.trim().trim_matches('/');
        if trimmed.is_empty() {
            bail!(Error::new(
                "short link path cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        let segments = trimmed.split('/').collect::<Vec<_>>();
        match segments.as_slice() {
            [code] => Ok(Self::Page(decode_short_id(code)?)),
            ["t", code] => Ok(Self::ForumThread(decode_short_id(code)?)),
            ["c", code] => Ok(Self::ForumCategory(decode_short_id(code)?)),
            _ => bail!(Error::new(
                format!("unrecognized short link path '{path}'"),
                ErrorType::BadRequest,
            )),
        }
    }
}

#[derive(Debug)]
pub struct ShortLinkService;

impl ShortLinkService {
    pub fn encode(input: EncodeShortLinkInput) -> Result<EncodeShortLinkOutput> {
        let target = ShortLinkTarget::from_parts(input.target_type, input.id);
        let code = encode_short_id(input.id)?;
        let path = target.to_short_path()?;
        let url = match input.domain.as_deref() {
            Some(domain) => Some(target.to_short_url(domain)?),
            None => None,
        };
        Ok(EncodeShortLinkOutput {
            target_type: input.target_type,
            id: input.id,
            code,
            path,
            url,
        })
    }

    pub async fn resolve(
        ctx: &ServiceContext<'_>,
        path: &str,
    ) -> Result<ResolvedShortLink> {
        let target = ShortLinkTarget::parse_short_path(path)?;
        let txn = ctx.transaction();

        match target {
            ShortLinkTarget::Page(page_id) => {
                let page = Page::find_by_id(page_id)
                    .filter(page::Column::DeletedAt.is_null())
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new("failed to look up short-link page", ErrorType::Page)
                    })?
                    .ok_or_else(|| {
                        Error::new("short-link page not found", ErrorType::PageNotFound)
                    })?;

                let can_view = PermissionService::check_user_can_view_page(
                    ctx,
                    ctx.request().user_id,
                    &page,
                )
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to check short-link page permission",
                        ErrorType::Permission,
                    )
                })?;
                if !can_view {
                    bail!(Error::new(
                        "short-link page is not viewable",
                        ErrorType::PermissionDenied,
                    ));
                }

                Ok(ResolvedShortLink {
                    target_type: ShortLinkTargetType::Page,
                    id: page.page_id,
                    site_id: page.site_id,
                    canonical_path: format!("/{}", page.slug),
                })
            }
            ShortLinkTarget::ForumThread(thread_id) => {
                let thread = ForumThread::find_by_id(thread_id)
                    .filter(forum_thread::Column::DeletedAt.is_null())
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to look up short-link forum thread",
                            ErrorType::ForumThread,
                        )
                    })?
                    .ok_or_else(|| {
                        Error::new(
                            "short-link forum thread not found",
                            ErrorType::ForumThreadNotFound,
                        )
                    })?;

                ForumAccessService::require_enabled(ctx, thread.site_id).await?;
                let can_view = PermissionService::check_user_can(
                    ctx,
                    &CheckPermissionContext {
                        user_id: ctx.request().user_id,
                        site_id: thread.site_id,
                        page_reference: None,
                    },
                    Permission {
                        resource_type: Resource::ForumCategory,
                        resource_category: Some(Reference::Id(thread.forum_category_id)),
                        action: Action::View,
                    },
                )
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to check short-link forum thread permission",
                        ErrorType::Permission,
                    )
                })?;
                if !can_view {
                    bail!(Error::new(
                        "short-link forum thread is not viewable",
                        ErrorType::PermissionDenied,
                    ));
                }

                Ok(ResolvedShortLink {
                    target_type: ShortLinkTargetType::ForumThread,
                    id: thread.forum_thread_id,
                    site_id: thread.site_id,
                    canonical_path: format!("/forum/t-{}", thread.forum_thread_id),
                })
            }
            ShortLinkTarget::ForumCategory(category_id) => {
                let category = ForumCategory::find_by_id(category_id)
                    .filter(forum_category::Column::DeletedAt.is_null())
                    .one(txn)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to look up short-link forum category",
                            ErrorType::ForumCategory,
                        )
                    })?
                    .ok_or_else(|| {
                        Error::new(
                            "short-link forum category not found",
                            ErrorType::ForumCategoryNotFound,
                        )
                    })?;

                ForumAccessService::require_enabled(ctx, category.site_id).await?;
                let can_view = PermissionService::check_user_can(
                    ctx,
                    &CheckPermissionContext {
                        user_id: ctx.request().user_id,
                        site_id: category.site_id,
                        page_reference: None,
                    },
                    Permission {
                        resource_type: Resource::ForumCategory,
                        resource_category: Some(Reference::Id(
                            category.forum_category_id,
                        )),
                        action: Action::View,
                    },
                )
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to check short-link forum category permission",
                        ErrorType::Permission,
                    )
                })?;
                if !can_view {
                    bail!(Error::new(
                        "short-link forum category is not viewable",
                        ErrorType::PermissionDenied,
                    ));
                }

                Ok(ResolvedShortLink {
                    target_type: ShortLinkTargetType::ForumCategory,
                    id: category.forum_category_id,
                    site_id: category.site_id,
                    canonical_path: format!("/forum/c-{}", category.forum_category_id),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::RequestContext;
    use crate::services::context::test_database::TestDatabase;
    use crate::services::context::test_state::{sample_page, sample_site};
    use crate::utils::now;

    #[test]
    fn jira_spec_short_link_vectors_match_exactly() {
        assert_eq!(encode_short_id(1_234_000).unwrap(), "EtRQ");
        assert_eq!(encode_short_id(6_000).unwrap(), "F3A");
        assert_eq!(encode_short_id(1_000).unwrap(), "A-g");

        assert_eq!(
            ShortLinkTarget::Page(1_234_000)
                .to_short_url("do.main")
                .unwrap(),
            "https://do.main/EtRQ"
        );
        assert_eq!(
            ShortLinkTarget::ForumThread(6_000)
                .to_short_url("do.main")
                .unwrap(),
            "https://do.main/t/F3A"
        );
        assert_eq!(
            ShortLinkTarget::ForumCategory(1_000)
                .to_short_url("do.main")
                .unwrap(),
            "https://do.main/c/A-g"
        );
    }

    #[test]
    fn short_id_round_trips_across_boundaries() {
        for id in [
            1,
            2,
            63,
            64,
            255,
            256,
            1_000,
            6_000,
            65_535,
            65_536,
            1_234_000,
            i32::MAX as i64,
            i64::MAX,
        ] {
            let code = encode_short_id(id).expect("encoding positive ID should succeed");
            assert_eq!(
                decode_short_id(&code).expect("decoding should succeed"),
                id,
                "round-trip failed for id={id} code={code}",
            );
        }
    }

    #[test]
    fn parse_short_path_handles_pages_threads_and_categories() {
        assert_eq!(
            ShortLinkTarget::parse_short_path("/EtRQ").unwrap(),
            ShortLinkTarget::Page(1_234_000)
        );
        assert_eq!(
            ShortLinkTarget::parse_short_path("t/F3A").unwrap(),
            ShortLinkTarget::ForumThread(6_000)
        );
        assert_eq!(
            ShortLinkTarget::parse_short_path("/c/A-g/").unwrap(),
            ShortLinkTarget::ForumCategory(1_000)
        );
    }

    #[test]
    fn short_ids_decode_from_one_up_to_the_largest_signed_id() {
        assert_eq!(decode_short_id("AQ").unwrap(), 1);
        assert_eq!(decode_short_id("f_________8").unwrap(), i64::MAX);
        let error = decode_short_id("gAAAAAAAAAA").unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.contains("overflows 64-bit signed ID"));
    }

    #[test]
    fn invalid_short_ids_and_paths_are_rejected() {
        assert!(encode_short_id(0).is_err());
        assert!(encode_short_id(-42).is_err());

        assert!(decode_short_id("").is_err());
        assert!(decode_short_id("AA").is_err()); // 0x00 non-canonical
        assert!(decode_short_id("AAE").is_err()); // leading zero byte non-canonical
        assert!(decode_short_id("not*valid!").is_err());
        assert!(decode_short_id("gAAAAAAAAAA").is_err()); // > i64::MAX
        assert!(decode_short_id("AQAAAAAAAAAA").is_err());

        assert!(ShortLinkTarget::parse_short_path("").is_err());
        assert!(ShortLinkTarget::parse_short_path("/").is_err());
        assert!(ShortLinkTarget::parse_short_path("/x/EtRQ").is_err());
        assert!(ShortLinkTarget::parse_short_path("/t/F3A/extra").is_err());
    }

    #[test]
    fn short_urls_keep_a_given_scheme_and_need_a_domain() {
        let target = ShortLinkTarget::Page(1_000);
        for (domain, url) in [
            ("http://do.main/", "http://do.main/A-g"),
            ("https://do.main", "https://do.main/A-g"),
            (" do.main/ ", "https://do.main/A-g"),
        ] {
            assert_eq!(target.to_short_url(domain).unwrap(), url);
        }
        let error = target.to_short_url(" / ").unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }

    #[test]
    fn encoding_gives_a_path_and_a_url_only_for_a_domain() {
        for (target_type, path) in [
            (ShortLinkTargetType::Page, "/A-g"),
            (ShortLinkTargetType::ForumThread, "/t/A-g"),
            (ShortLinkTargetType::ForumCategory, "/c/A-g"),
        ] {
            for domain in [None, Some("do.main")] {
                let output = ShortLinkService::encode(EncodeShortLinkInput {
                    target_type,
                    id: 1_000,
                    domain: domain.map(str::to_owned),
                })
                .unwrap();
                assert_eq!(
                    output,
                    EncodeShortLinkOutput {
                        target_type,
                        id: 1_000,
                        code: "A-g".to_owned(),
                        path: path.to_owned(),
                        url: domain.map(|domain| format!("https://{domain}{path}")),
                    }
                );
            }
        }
    }

    const TARGETS: [(ShortLinkTarget, &str); 3] = [
        (ShortLinkTarget::Page(10), "/sample"),
        (ShortLinkTarget::ForumThread(30), "/forum/t-30"),
        (ShortLinkTarget::ForumCategory(40), "/forum/c-40"),
    ];

    fn visitor() -> TestDatabase {
        TestDatabase::new().request(RequestContext {
            user_id: Some(1),
            site_id: Some(1),
            ..Default::default()
        })
    }

    fn existing_targets(database: TestDatabase) -> TestDatabase {
        let thread = forum_thread::Model {
            forum_thread_id: 30,
            forum_category_id: 40,
            forum_group_id: 50,
            site_id: 1,
            page_id: None,
            created_by: 1,
            created_at: now(),
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            title: "Thread".to_owned(),
            description: String::new(),
            from_wikidot: false,
            sticky: false,
            pinned_author_post_id: None,
        };
        let category = forum_category::Model {
            forum_category_id: 40,
            forum_group_id: 50,
            site_id: 1,
            created_by: 1,
            created_at: now(),
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            name: "Category".to_owned(),
            description: String::new(),
            sort_index: 0,
            from_wikidot: false,
            max_nest_level: None,
            per_page_discussion: None,
            layout: None,
        };
        database
            .rows("FROM \"page\"", [sample_page()])
            .rows("FROM \"forum_thread\"", [thread])
            .rows("FROM \"forum_category\"", [category])
    }

    #[tokio::test]
    async fn a_short_link_resolves_to_what_the_visitor_may_view() {
        for (target, canonical_path) in TARGETS {
            let path = target.to_short_path().unwrap();
            let runtime = existing_targets(visitor())
                .rows("FROM \"site\"", [sample_site()])
                .grants([
                    (Resource::Page, Action::View),
                    (Resource::ForumCategory, Action::View),
                ])
                .start()
                .await;
            let resolved = ShortLinkService::resolve(&runtime.ctx(), &path)
                .await
                .unwrap();
            assert_eq!(
                ShortLinkTarget::from_parts(resolved.target_type, resolved.id),
                target,
            );
            assert_eq!(resolved.site_id, 1);
            assert_eq!(resolved.canonical_path, canonical_path);
            let failed = runtime
                .assert_every_failure_is_reported(async |ctx| {
                    ShortLinkService::resolve(ctx, &path).await
                })
                .await;
            assert!(failed > 2);
        }
    }

    #[tokio::test]
    async fn a_short_link_does_not_reveal_what_the_visitor_may_not_view() {
        let runtime = existing_targets(visitor())
            .rows("FROM \"site\"", [sample_site()])
            .start()
            .await;
        for (target, _) in TARGETS {
            let path = target.to_short_path().unwrap();
            let error = ShortLinkService::resolve(&runtime.ctx(), &path)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, ErrorType::PermissionDenied);
        }
    }

    #[tokio::test]
    async fn a_short_link_to_nothing_is_not_found() {
        let runtime = visitor().start().await;
        for (target, expected) in [
            (ShortLinkTarget::Page(10), ErrorType::PageNotFound),
            (
                ShortLinkTarget::ForumThread(30),
                ErrorType::ForumThreadNotFound,
            ),
            (
                ShortLinkTarget::ForumCategory(40),
                ErrorType::ForumCategoryNotFound,
            ),
        ] {
            let path = target.to_short_path().unwrap();
            let error = ShortLinkService::resolve(&runtime.ctx(), &path)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, expected);
        }
        assert_eq!(runtime.count("\"deleted_at\" IS NULL"), 3);
    }

    #[tokio::test]
    async fn forum_short_links_stop_working_when_the_forum_is_disabled() {
        let site = crate::models::site::Model {
            forum_enabled: false,
            ..sample_site()
        };
        let runtime = existing_targets(visitor())
            .rows("FROM \"site\"", [site])
            .grants([(Resource::ForumCategory, Action::View)])
            .start()
            .await;
        for path in ["/t/Hg", "/c/KA"] {
            let error = ShortLinkService::resolve(&runtime.ctx(), path)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, ErrorType::ForumDisabled);
        }
    }
}
