/*
 * services/site/service/tests.rs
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

use super::validation::{
    SITE_SLUG_MAX_BYTES, SiteIconSourceKind, is_reserved_platform_hostname_slug,
    is_reserved_platform_site_slug, is_site_owned_icon_source, is_valid_site_slug,
    validate_site_slug,
};
use wikidot_normalize::normalize;

#[test]
fn dns_related_platform_hostnames_are_reserved() {
    for slug in ["acme", "dns", "ech", "ACME", "Dns", "ECh"] {
        assert!(
            is_reserved_platform_hostname_slug(slug),
            "{slug} should be reserved",
        );
    }
}

#[test]
fn squatted_and_platform_site_slugs_are_reserved() {
    for slug in [
        "support", "help", "admin", "api", "blog", "mail", "staff", "official", "login",
        "register", "static", "app", "cdn", "security", "abuse", "www", "files",
        "SUPPORT", "Admin", "api.",
    ] {
        assert!(
            is_reserved_platform_site_slug(slug),
            "{slug} should be a reserved platform site slug",
        );
    }
}

#[test]
fn ordinary_site_slugs_are_not_reserved() {
    for slug in [
        "scp-wiki",
        "my-wiki",
        "support-group",
        "helpdesk",
        "admins",
        "static-site",
        "example",
        "test",
    ] {
        assert!(
            !is_reserved_platform_site_slug(slug),
            "{slug} should not be a reserved platform site slug",
        );
    }
}

#[test]
fn unrelated_site_slugs_are_not_reserved_hostnames() {
    for slug in ["example", "secure", "static", "service"] {
        assert!(
            !is_reserved_platform_hostname_slug(slug),
            "{slug} should not be reserved by the DNS hostname guard",
        );
    }
}

#[test]
fn canonical_dns_hostname_variants_are_reserved_after_slug_normalization() {
    let mut slug = String::from("ｄｎｓ");
    normalize(&mut slug);

    assert_eq!(slug, "dns");
    assert!(is_reserved_platform_hostname_slug(&slug));
}

#[test]
fn wikidot_windows_tile_source_is_site_owned() {
    // Refs #2086: Wikidot sites declare their Windows tile under
    // /local--wp8icon/ (msapplication-TileImage); an imported site's
    // tile source on its own Wikidot host is a site-owned imported
    // resource, like the favicon and iOS routes.
    assert!(is_site_owned_icon_source(
        "scp-jp",
        true,
        "https://scp-jp.wikidot.com/local--wp8icon/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
    assert!(!is_site_owned_icon_source(
        "scp-jp",
        true,
        "https://scp-wiki.wikidot.com/local--wp8icon/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
    assert!(!is_site_owned_icon_source(
        "scp-jp",
        true,
        "https://scp-jp.wikidot.com/local--files/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
    assert!(!is_site_owned_icon_source(
        "scp-jp",
        false,
        "https://scp-jp.wikidot.com/local--wp8icon/wp8icon.png",
        SiteIconSourceKind::Windows,
    ));
}

#[test]
fn valid_site_slugs_are_dns_safe() {
    for slug in [
        "a",
        "0",
        "www",
        "scp-wiki",
        "my-site-2",
        "a1-b2",
        "wanderers-library",
    ] {
        assert!(
            is_valid_site_slug(slug),
            "{slug} should be a valid site slug"
        );
        validate_site_slug(slug).expect("valid site slug should validate");
    }

    let max_slug = "a".repeat(SITE_SLUG_MAX_BYTES);
    assert!(
        is_valid_site_slug(&max_slug),
        "63-byte slug should be valid"
    );
}

#[test]
fn invalid_site_slugs_are_not_dns_safe() {
    for slug in [
        "",
        "pentest:x",
        "Pentest",
        "PENTEST-X",
        "white space",
        "-leading-hyphen",
        "trailing-hyphen-",
        "under_score",
        "_leading-underscore",
        "dot.name",
        "slash/name",
        "site--name?",
        "サイト",
        "ｻｲﾄ",
        "emoji-🎉",
    ] {
        assert!(
            !is_valid_site_slug(slug),
            "{slug} should not be a valid site slug",
        );
        validate_site_slug(slug).expect_err("invalid site slug should not validate");
    }

    let too_long = "a".repeat(SITE_SLUG_MAX_BYTES + 1);
    assert!(
        !is_valid_site_slug(&too_long),
        "64-byte slug should be invalid"
    );
}

#[test]
fn page_tags_help_copy_normalization_trims_and_bounds_length() {
    assert_eq!(
        super::validation::normalize_page_tags_help_copy(None).unwrap(),
        None
    );
    assert_eq!(
        super::validation::normalize_page_tags_help_copy(Some("   \n  ")).unwrap(),
        None
    );
    assert_eq!(
        super::validation::normalize_page_tags_help_copy(Some("  Use lowercase tags.  "))
            .unwrap(),
        Some("Use lowercase tags.".to_owned())
    );
    let too_long = "x".repeat(super::validation::MAX_PAGE_TAGS_HELP_COPY_CHARS + 1);
    assert!(super::validation::normalize_page_tags_help_copy(Some(&too_long)).is_err());
}

mod exists_tests {
    use super::super::SiteService;
    use crate::models::alias;
    use crate::services::ServiceContext;
    use crate::services::context::test_state::state_with_database;
    use crate::services::render::wikidot_site;
    use crate::types::{AliasType, Reference};
    use sea_orm::{
        DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, TransactionTrait, Value,
    };
    use std::borrow::Cow;
    use std::collections::BTreeMap;
    use time::OffsetDateTime;

    fn exists_row() -> MockRow {
        BTreeMap::from([("expr", Value::from(1i32))]).into_mock_row()
    }

    fn site_alias(target_id: i64, slug: &str) -> alias::Model {
        alias::Model {
            alias_id: 1,
            alias_type: AliasType::Site,
            created_at: OffsetDateTime::UNIX_EPOCH,
            created_by: 1,
            target_id,
            slug: slug.to_owned(),
        }
    }

    fn statements_from(database: sea_orm::DatabaseConnection) -> Vec<String> {
        database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql != "BEGIN" && sql != "COMMIT")
            .collect()
    }

    #[tokio::test]
    async fn exists_returns_true_from_site_read_cache_without_querying() {
        let database = MockDatabase::new(DbBackend::Postgres).into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(42, &wikidot_site("cached-site", None));

        let exists = SiteService::exists(&ctx, Reference::Id(42)).await.unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();

        assert!(exists);
        assert!(statements_from(database).is_empty());
    }

    #[tokio::test]
    async fn exists_by_id_queries_select_one_without_loading_full_model() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[exists_row()]])
            .append_query_results([Vec::<MockRow>::new()])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let present = SiteService::exists(&ctx, Reference::Id(7)).await.unwrap();
        let missing = SiteService::exists(&ctx, Reference::Id(8)).await.unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();

        assert!(present);
        assert!(!missing);
        let statements = statements_from(database);
        assert_eq!(statements.len(), 2, "{statements:?}");
        for sql in statements {
            assert!(sql.starts_with(r#"SELECT 1 FROM "site""#), "{sql}");
            assert!(sql.contains("LIMIT"), "{sql}");
            assert!(!sql.contains(r#""site"."slug""#), "{sql}");
        }
    }

    #[tokio::test]
    async fn exists_by_slug_filters_deleted_sites_when_unaliased() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<alias::Model>::new()])
            .append_query_results([[exists_row()]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let exists = SiteService::exists(&ctx, Reference::Slug(Cow::Borrowed("sample")))
            .await
            .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();

        assert!(exists);
        let statements = statements_from(database);
        assert_eq!(statements.len(), 2, "{statements:?}");
        assert!(statements[0].contains(r#"FROM "alias""#), "{statements:?}");
        assert!(
            statements[1].starts_with(r#"SELECT 1 FROM "site""#),
            "{statements:?}"
        );
        assert!(
            statements[1].contains(r#""site"."deleted_at" IS NULL"#),
            "{statements:?}"
        );
        assert!(statements[1].contains("LIMIT"), "{statements:?}");
    }

    #[tokio::test]
    async fn exists_by_slug_follows_alias_to_target_site_id() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[site_alias(99, "old-slug")]])
            .append_query_results([[exists_row()]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let exists =
            SiteService::exists(&ctx, Reference::Slug(Cow::Borrowed("old-slug")))
                .await
                .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();

        assert!(exists);
        let statements = statements_from(database);
        assert_eq!(statements.len(), 2, "{statements:?}");
        assert!(
            statements[1].starts_with(r#"SELECT 1 FROM "site""#),
            "{statements:?}"
        );
        assert!(
            statements[1].contains(r#""site"."site_id" = "#),
            "{statements:?}"
        );
        assert!(!statements[1].contains("deleted_at"), "{statements:?}");
    }

    #[tokio::test]
    async fn exists_wraps_database_errors() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("boom".to_owned())])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);

        let err = SiteService::exists(&ctx, Reference::Id(7))
            .await
            .expect_err("database error should propagate");
        drop(ctx);
        transaction.rollback().await.unwrap();

        assert!(
            err.to_string().contains("failed to check if site exists"),
            "{err}"
        );
    }
}

mod create_tests {
    use super::super::SiteService;
    use crate::constants::SYSTEM_USER_ID;
    use crate::error::ErrorType;
    use crate::models::{alias, relation, site, user, wikidot_user};
    use crate::services::ServiceContext;
    use crate::services::context::test_state::{
        inserted_id_row, sample_site, sample_user, state_with_database,
    };
    use crate::services::site::CreateSite;
    use crate::types::{
        AccessPolicy, License, RelationObjectType, RelationType, UserType,
    };
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait};
    use std::net::{IpAddr, Ipv4Addr};
    use time::OffsetDateTime;

    #[tokio::test]
    async fn create_provisions_the_site_user() {
        let site_id = 42;
        let site_user_id = 77;
        let site_user = user::Model {
            user_id: site_user_id,
            user_type: UserType::Site,
            name: str!("site:imported-site"),
            slug: str!("site:imported-site"),
            email: String::new(),
            email_verified_at: None,
            ..sample_user(site_user_id)
        };
        let site_user_relation = relation::Model {
            relation_id: 9,
            relation_type: RelationType::SiteUser,
            dest_type: RelationObjectType::Site,
            dest_id: site_id,
            from_type: RelationObjectType::User,
            from_id: site_user_id,
            metadata: serde_json::json!({}),
            created_by: SYSTEM_USER_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        };
        let created_site = site::Model {
            site_id,
            slug: str!("imported-site"),
            name: str!("Imported Site"),
            tagline: str!("Imported tagline"),
            description: str!("Imported description"),
            locale: str!("en"),
            ..sample_site()
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<site::Model>::new()])
            .append_query_results([[created_site]])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([[inserted_id_row("user_id", site_user_id)]])
            .append_query_results([Vec::<wikidot_user::Model>::new()])
            .append_query_results([Vec::<user::Model>::new()])
            .append_query_results([Vec::<alias::Model>::new()])
            .append_query_results([[inserted_id_row("user_id", site_user_id)]])
            .append_query_results([[inserted_id_row("event_id", 1)]])
            .append_query_results([[site_user.clone()]])
            .append_query_results([[site_user.clone()]])
            .append_query_results([[inserted_id_row("event_id", 2)]])
            .append_query_results([[site_user.clone()]])
            .append_query_results([[site_user.clone()]])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([Vec::<relation::Model>::new()])
            .append_query_results([[site_user_relation]])
            .append_query_results([[inserted_id_row("event_id", 3)]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let output = SiteService::create(
            &ctx,
            CreateSite {
                slug: str!("imported-site"),
                name: str!("Imported Site"),
                tagline: str!("Imported tagline"),
                description: str!("Imported description"),
                default_page: None,
                layout: None,
                license: License::CcBySa40,
                locale: str!("en"),
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                access_policy: AccessPolicy::Open,
            },
            None,
        )
        .await
        .unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();

        assert_eq!(output.site_id, site_id);
        assert_eq!(output.site_user_id, site_user_id);
        assert_eq!(output.slug, "imported-site");
        let sql: Vec<String> = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql != "BEGIN" && sql != "COMMIT")
            .collect();
        assert!(
            sql.iter()
                .any(|sql| sql.starts_with(r#"INSERT INTO "known_user""#)),
            "{sql:#?}"
        );
        assert!(
            sql.iter().any(|sql| {
                sql.starts_with(r#"INSERT INTO "relation""#)
                    && sql.contains("'site', 42, 'user', 77")
            }),
            "{sql:#?}"
        );
        assert!(
            sql.iter().any(|sql| sql.contains("'site.create'")),
            "{sql:#?}"
        );
    }

    #[tokio::test]
    async fn ensure_site_user_propagates_relation_query_errors() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom(str!("boom"))])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let error = SiteService::ensure_site_user(
            &ctx,
            42,
            "imported-site",
            "Imported description",
            "en",
            IpAddr::V4(Ipv4Addr::LOCALHOST),
        )
        .await
        .expect_err("relation query failure must propagate");
        drop(ctx);
        transaction.rollback().await.unwrap();

        assert_eq!(error.error_type, ErrorType::Relation);
    }
}

mod update_tests {
    use super::super::SiteService;
    use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
    use crate::error::{ErrorType, exn_error_to_rpc_error};
    use crate::models::relation;
    use crate::services::context::test_state::{sample_site, sample_user};
    use crate::services::site::UpdateSiteBody;
    use crate::services::user::test_support::Script;
    use crate::types::{Maybe, Reference, RelationObjectType, RelationType};
    use std::net::{IpAddr, Ipv4Addr};
    use time::OffsetDateTime;

    fn site_user_relation() -> relation::Model {
        relation::Model {
            relation_id: 9,
            relation_type: RelationType::SiteUser,
            dest_type: RelationObjectType::Site,
            dest_id: 1,
            from_type: RelationObjectType::User,
            from_id: 77,
            metadata: serde_json::json!({}),
            created_by: SYSTEM_USER_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    fn update_body() -> UpdateSiteBody {
        UpdateSiteBody {
            default_page: Maybe::Set(str!("start")),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn updating_only_site_fields_skips_site_user_relation() {
        let script = Script::default()
            .rows([sample_site()])
            .value("event_id", 1i64)
            .rows([sample_site()]);
        let (result, sql) = script
            .run(async |ctx| {
                SiteService::update(
                    ctx,
                    Reference::Id(1),
                    update_body(),
                    None,
                    ADMIN_USER_ID,
                    IpAddr::V4(Ipv4Addr::LOCALHOST),
                )
                .await
            })
            .await;
        let site = result.unwrap();
        assert_eq!(site.default_page, "start");
        assert!(
            sql.iter().all(|sql| !sql.contains(r#""relation""#)),
            "{sql:#?}"
        );
        assert!(
            sql.iter().all(|sql| !sql.starts_with(r#"UPDATE "user""#)),
            "{sql:#?}"
        );
    }

    #[tokio::test]
    async fn updating_site_user_fields_requires_the_site_user_relation() {
        let script = Script::default()
            .rows([sample_site()])
            .value("event_id", 1i64)
            .rows([sample_site()])
            .no_rows();
        let (result, sql) = script
            .run(async |ctx| {
                SiteService::update(
                    ctx,
                    Reference::Id(1),
                    UpdateSiteBody {
                        description: Maybe::Set(str!("New description")),
                        ..Default::default()
                    },
                    None,
                    ADMIN_USER_ID,
                    IpAddr::V4(Ipv4Addr::LOCALHOST),
                )
                .await
            })
            .await;
        let error = result.expect_err("missing site user relation must fail");
        assert_eq!(
            exn_error_to_rpc_error(error).code(),
            ErrorType::SiteUserRelation.code()
        );
        assert!(
            sql.iter()
                .any(|sql| sql.contains(r#"FROM "relation""#)
                    && sql.contains("'site-user'")),
            "{sql:#?}"
        );
    }

    #[tokio::test]
    async fn updating_site_user_fields_updates_the_provisioned_site_user() {
        let user = sample_user(77);
        let script = Script::default()
            .rows([sample_site()])
            .value("event_id", 1i64)
            .rows([sample_site()])
            .rows([site_user_relation()])
            .rows([user.clone()])
            .rows([user.clone()])
            .value("event_id", 2i64)
            .rows([user]);
        let (result, sql) = script
            .run(async |ctx| {
                SiteService::update(
                    ctx,
                    Reference::Id(1),
                    UpdateSiteBody {
                        description: Maybe::Set(str!("New description")),
                        ..Default::default()
                    },
                    None,
                    ADMIN_USER_ID,
                    IpAddr::V4(Ipv4Addr::LOCALHOST),
                )
                .await
            })
            .await;
        result.unwrap();
        assert!(
            sql.iter().any(|sql| sql.starts_with(r#"UPDATE "user""#)
                && sql.contains("New description")),
            "{sql:#?}"
        );
    }
}
