use super::*;
use crate::error::exn_any_error;
use crate::models::{alias, page, site, text};
use crate::services::context::test_database::{
    REDIS_ERROR, REDIS_ONE, TestDatabase, row,
};
use crate::services::context::test_state::{
    sample_page, sample_revision, sample_site, sample_text, state_with_redis_reply,
};
use crate::services::settings::ThemeSetting;
use crate::services::view::structs::PageRoute;
use crate::types::{Action, Permission, Resource};
use sea_orm::{DbBackend, IntoMockRow, MockDatabase, MockRow, TransactionTrait, Value};
use std::collections::BTreeMap;

fn metadata_key_row(source: &str) -> MockRow {
    changed_metadata_key_row(source, [])
}

fn changed_metadata_key_row<const N: usize>(
    source: &str,
    changes: [(&'static str, Value); N],
) -> MockRow {
    let mut columns = BTreeMap::from([
        ("page_id", Value::from(11_i64)),
        ("site_slug", Value::from("current-site")),
        ("page_slug", Value::from("start")),
        (
            "page_updated_at",
            Value::TimeDateTimeWithTimeZone(Some(OffsetDateTime::UNIX_EPOCH)),
        ),
        ("latest_revision_id", Value::from(13_i64)),
        ("from_wikidot", Value::from(true)),
        ("page_layout", Value::String(None)),
        ("site_layout", Value::String(None)),
        ("theme_kind", Value::from("inherit")),
        ("theme_builtin_id", Value::BigInt(None)),
        ("theme_external_url", Value::String(None)),
        ("theme_custom_css", Value::String(None)),
        ("compiled_body_html_hash", Value::Bytes(None)),
        ("compiled_body_styles_hash", Value::Bytes(None)),
        ("compiled_top_bar_html_hash", Value::Bytes(None)),
        ("compiled_side_bar_html_hash", Value::Bytes(None)),
        (
            "revision_tags",
            Value::Array(sea_orm::sea_query::ArrayType::String, None),
        ),
        ("source_contents", Value::from(source)),
    ]);
    columns.extend(changes);
    columns.into_mock_row()
}

fn sample_metadata_input(locales: Vec<String>) -> GetPageView {
    GetPageView {
        site_id: 1,
        session_token: None,
        route: None,
        locales,
    }
}

fn site_row(site_id: i64, slug: &str) -> site::Model {
    let mut site = sample_site();
    site.site_id = site_id;
    site.slug = slug.to_owned();
    site
}

fn foreign_page_row(
    site_id: i64,
    page_id: i64,
    slug: &str,
    latest_revision_id: i64,
    source_restricted: bool,
) -> page::Model {
    let mut page = sample_page();
    page.site_id = site_id;
    page.page_id = page_id;
    page.slug = slug.to_owned();
    page.latest_revision_id = Some(latest_revision_id);
    page.source_restricted = source_restricted;
    page
}

fn allow_anon_site_view(ctx: &ServiceContext<'_>, site_id: i64) {
    ctx.cache_category_scoped_permission(site_id, Resource::Page, 5, Action::View, false);
    ctx.cache_user_permissions_without_page_roles(
        None,
        site_id,
        &HashSet::from([Permission {
            resource_type: Resource::Page,
            resource_category: None,
            action: Action::View,
        }]),
    );
}

#[test]
fn article_include_targets_skip_literal_regions() {
    let targets = article_include_targets(
        "[[code]]\n[[include :ignored:inside-code]]\n[[/code]]\n[[include component:kept]]",
    );
    assert_eq!(targets, vec!["component:kept".to_owned()]);
}

#[test]
fn article_include_target_normalization_covers_params_and_builtins() {
    assert_eq!(
        normalize_article_include_target(":other-site:component:box{param}"),
        Some(":other-site:component:box".to_owned()),
    );
    assert_eq!(
        normalize_article_include_target("component:box:"),
        Some("component:box".to_owned()),
    );
    assert!(normalize_article_include_target(":onlysite").is_none());
    assert!(is_builtin_cross_site_include(
        &PageRef::parse_include(":drizzles:raven").unwrap()
    ));
    assert!(is_builtin_cross_site_include(
        &PageRef::parse_include(":crom:pixel").unwrap()
    ));
    assert!(!is_builtin_cross_site_include(
        &PageRef::parse_include("component:box").unwrap()
    ));
}

#[tokio::test]
async fn article_cache_metadata_denies_missing_cross_site_include_pages() {
    use super::super::service::page_text_batch_tests::read_view;

    let (metadata, _queries) = read_view(
        [
            vec![metadata_key_row(
                "[[include :missing-site:component:license-box]]\nBody.",
            )],
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ],
        async |ctx| {
            ArticlePageCache::metadata(
                ctx,
                ArticlePageCacheMetadataInput {
                    page_view: &sample_metadata_input(vec!["en".to_owned()]),
                    public_content_cache_fence: Some("29".to_owned()),
                },
            )
            .await
        },
    )
    .await;
    assert!(metadata.unwrap().is_none());
}

#[tokio::test]
async fn article_cache_metadata_uses_template_source_without_cross_site_includes() {
    let mut template_page = sample_page();
    template_page.page_id = 30;
    template_page.slug = "_template".to_owned();
    let database = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[metadata_key_row("Body.")]])
        .append_query_results([[template_page]])
        .append_query_results([[sample_revision()]])
        .append_query_results([[sample_text("Template\n%%content%%")]])
        .append_query_results([Vec::<MockRow>::new()])
        .into_connection();
    let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    let page_view = sample_metadata_input(vec!["en".to_owned()]);

    let metadata = ArticlePageCache::metadata(
        &ctx,
        ArticlePageCacheMetadataInput {
            page_view: &page_view,
            public_content_cache_fence: Some("29".to_owned()),
        },
    )
    .await
    .unwrap()
    .expect("static templated page should produce cache metadata");

    assert!(!metadata.cache_key.contains(":template=:"));
    assert!(!metadata.cache_key.contains(":cross-site="));
    drop(ctx);
    transaction.commit().await.unwrap();
}

#[tokio::test]
async fn article_cache_metadata_caches_transitive_public_cross_site_includes() {
    let current_site = site_row(1, "current-site");
    let other_site = site_row(2, "other-site");
    let outer_page = foreign_page_row(2, 20, "component:outer", 200, false);
    let inner_page = foreign_page_row(2, 21, "component:inner", 201, false);
    let outer_text = sample_text(
        "[[include component:inner]]\n[[include :other-site:component:outer]]",
    );
    let inner_text = sample_text("Leaf.");
    let source = concat!(
        "[[include :bad!site:page]]\n",
        "[[include :snippets:html5player]]\n",
        "[[include :current-site:component:local]]\n",
        "[[include component:local]]\n",
        "[[include :other-site:component:outer]]\n",
        "[[include :other-site:component:outer]]",
    );

    let database = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[metadata_key_row(source)]])
        .append_query_results([Vec::<page::Model>::new()])
        .append_query_results([Vec::<MockRow>::new()])
        .append_query_results([Vec::<alias::Model>::new()])
        .append_query_results([Vec::<site::Model>::new()])
        .append_query_results([Vec::<alias::Model>::new()])
        .append_query_results([[current_site.clone()]])
        .append_query_results([Vec::<alias::Model>::new()])
        .append_query_results([[other_site.clone()]])
        .append_query_results([[outer_page.clone()]])
        .append_query_results([[other_site.clone()]])
        .append_query_results([[outer_text.clone()]])
        .append_query_results([[inner_page]])
        .append_query_results([[other_site.clone()]])
        .append_query_results([[inner_text]])
        .append_query_results([Vec::<alias::Model>::new()])
        .append_query_results([[other_site.clone()]])
        .append_query_results([[outer_page]])
        .append_query_results([[other_site.clone()]])
        .append_query_results([[outer_text]])
        .append_query_results([Vec::<text::Model>::new()])
        .into_connection();
    let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    ctx.cache_site_by_id(1, &current_site);
    ctx.cache_site_by_id(2, &other_site);
    allow_anon_site_view(&ctx, 2);

    let metadata = ArticlePageCache::metadata(
        &ctx,
        ArticlePageCacheMetadataInput {
            page_view: &sample_metadata_input(vec!["en".to_owned()]),
            public_content_cache_fence: Some("29".to_owned()),
        },
    )
    .await
    .unwrap()
    .expect("public transitive foreign include should be cacheable");

    assert!(metadata.cache_key.contains(":cross-site="));
    drop(ctx);
    transaction.commit().await.unwrap();
}

#[tokio::test]
async fn article_cache_metadata_denies_uneligible_cross_site_include_variants() {
    let page_view = sample_metadata_input(vec!["en".to_owned()]);
    let other_site = site_row(2, "other-site");

    for source in [
        "[[include :other-site:component:box@rev=10]]\n[[include :other-site:component:ok]]",
        "[[include :onlysite]]\n[[include :other-site:component:ok]]",
    ] {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[metadata_key_row(source)]])
            .append_query_results([Vec::<page::Model>::new()])
            .append_query_results([Vec::<MockRow>::new()])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let metadata = ArticlePageCache::metadata(
            &ctx,
            ArticlePageCacheMetadataInput {
                page_view: &page_view,
                public_content_cache_fence: Some("29".to_owned()),
            },
        )
        .await
        .unwrap();
        assert!(metadata.is_none(), "{source}");
        drop(ctx);
        transaction.commit().await.unwrap();
    }

    let cases = [
        (None, Vec::new()),
        (
            Some(foreign_page_row(2, 20, "component:box", 200, true)),
            Vec::new(),
        ),
        (
            Some(foreign_page_row(2, 20, "component:box", 200, false)),
            Vec::<text::Model>::new(),
        ),
    ];

    for (foreign_page, wikitext_rows) in cases {
        let mut database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[metadata_key_row(
                "[[include :other-site:component:box]]",
            )]])
            .append_query_results([Vec::<page::Model>::new()])
            .append_query_results([Vec::<MockRow>::new()])
            .append_query_results([Vec::<alias::Model>::new()])
            .append_query_results([[other_site.clone()]])
            .append_query_results([foreign_page.clone().into_iter().collect::<Vec<_>>()]);
        if foreign_page.is_some() {
            database = database.append_query_results([[other_site.clone()]]);
        }
        let database = database
            .append_query_results([wikitext_rows])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b"$1\r\n1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        ctx.cache_site_by_id(2, &other_site);
        allow_anon_site_view(&ctx, 2);
        let metadata = ArticlePageCache::metadata(
            &ctx,
            ArticlePageCacheMetadataInput {
                page_view: &page_view,
                public_content_cache_fence: Some("29".to_owned()),
            },
        )
        .await
        .unwrap();
        assert!(metadata.is_none());
        drop(ctx);
        transaction.commit().await.unwrap();
    }
}

#[tokio::test]
async fn article_cache_metadata_propagates_foreign_fence_errors() {
    use crate::config::Config;
    use crate::locales::Localizations;
    use crate::middleware::RpcTokenDigest;
    use crate::runtime::{ServerStateInner, ServerStateParts};
    use crate::services::blob::MimeAnalyzer;
    use crate::services::email::EmailMailer;
    use redis::aio::MultiplexedConnection;
    use redis::{AsyncConnectionConfig, RedisConnectionInfo};
    use rsmq_async::Rsmq;
    use s3::bucket::Bucket;
    use s3::creds::Credentials;
    use s3::region::Region;
    use std::sync::Arc;
    use tokio::io::AsyncWriteExt;
    use tokio::sync::Semaphore;

    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let (client, mut server) = tokio::io::duplex(1024);
    tokio::spawn(async move {
        let mut decoder = Default::default();
        while let Ok(command) =
            redis::parse_redis_value_async(&mut decoder, &mut server).await
        {
            let is_foreign_public_fence = matches!(
                &command,
                redis::Value::Array(items)
                    if matches!(
                        items.get(1),
                        Some(redis::Value::BulkString(key))
                            if key == b"deepwell:public-content:site:2:version"
                    )
            );
            let reply: &[u8] = if is_foreign_public_fence {
                b"-ERR unavailable\r\n"
            } else {
                b"$1\r\n1\r\n"
            };
            server.write_all(reply).await.unwrap();
        }
    });
    let (redis, driver) = MultiplexedConnection::new_with_config(
        &RedisConnectionInfo::default(),
        client,
        AsyncConnectionConfig::default(),
    )
    .await
    .unwrap();
    tokio::spawn(driver);
    let other_site = site_row(2, "other-site");
    let database = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[metadata_key_row(
            "[[include :other-site:component:box]]",
        )]])
        .append_query_results([Vec::<page::Model>::new()])
        .append_query_results([Vec::<MockRow>::new()])
        .append_query_results([Vec::<alias::Model>::new()])
        .append_query_results([[other_site.clone()]])
        .append_query_results([[foreign_page_row(2, 20, "component:box", 200, false)]])
        .append_query_results([[other_site.clone()]])
        .append_query_results([[sample_text("Leaf.")]])
        .into_connection();
    let config = Config::integration_testing();
    let bucket = Bucket::new(
        "unit-test",
        Region::UsEast1,
        Credentials::anonymous().unwrap(),
    )
    .unwrap();
    let state = Arc::new(ServerStateInner::new(ServerStateParts {
        rpc_token_digest: RpcTokenDigest::parse(&"a".repeat(64)).unwrap(),
        database: database.clone(),
        rsmq: Rsmq::new_with_connection(redis.clone(), false, None)
            .await
            .unwrap(),
        redis,
        localizations: Localizations::open(&config.localization_path)
            .await
            .unwrap(),
        mime_analyzer: MimeAnalyzer::spawn(),
        s3_files_bucket: bucket.clone(),
        s3_tblocks_bucket: bucket,
        mailcheck_api_client: reqwest::Client::new(),
        email_mailer: EmailMailer::local(),
        render_permits: Arc::new(Semaphore::new(1)),
        config,
    }));
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    ctx.cache_site_by_id(2, &other_site);
    allow_anon_site_view(&ctx, 2);

    let err = ArticlePageCache::metadata(
        &ctx,
        ArticlePageCacheMetadataInput {
            page_view: &sample_metadata_input(vec!["en".to_owned()]),
            public_content_cache_fence: Some("29".to_owned()),
        },
    )
    .await
    .err()
    .expect("Redis fence failure should propagate");
    assert!(err.to_string().contains("cache fence"));
    drop(ctx);
    transaction.commit().await.unwrap();
}

const KEY_QUERY: &str = "source_text.contents AS source_contents";

async fn anonymous_metadata(
    ctx: &ServiceContext<'_>,
    page_view: &GetPageView,
) -> Result<Option<ArticlePageCacheMetadata>> {
    ArticlePageCache::metadata(
        ctx,
        ArticlePageCacheMetadataInput {
            page_view,
            public_content_cache_fence: None,
        },
    )
    .await
}

#[tokio::test]
async fn personal_admin_and_rerender_views_never_ask_for_a_cache_key() {
    let runtime = TestDatabase::new().start().await;
    for (session_token, slug, extra) in [
        (Some("token".to_owned()), "start", ""),
        (None, "/_ADMIN", ""),
        (None, "start", "/rerender"),
    ] {
        let page_view = GetPageView {
            session_token,
            route: Some(PageRoute {
                slug: slug.to_owned(),
                extra: extra.to_owned(),
            }),
            ..sample_metadata_input(Vec::new())
        };
        let metadata = anonymous_metadata(&runtime.ctx(), &page_view)
            .await
            .unwrap();
        assert!(metadata.is_none(), "{slug}{extra}");
    }
    assert_eq!(runtime.statements(), ["BEGIN"]);
}

#[tokio::test]
async fn pages_without_a_wikidot_revision_or_a_known_layout_are_not_cached() {
    let page_view = sample_metadata_input(Vec::new());
    let runtime = TestDatabase::new().start().await;
    let metadata = anonymous_metadata(&runtime.ctx(), &page_view)
        .await
        .unwrap();
    assert!(metadata.is_none());

    for change in [
        ("latest_revision_id", Value::BigInt(None)),
        ("from_wikidot", Value::from(false)),
        ("page_layout", Value::from("unknown")),
    ] {
        let name = change.0;
        let runtime = TestDatabase::new()
            .rows(KEY_QUERY, [changed_metadata_key_row("Body.", [change])])
            .start()
            .await;
        let metadata = anonymous_metadata(&runtime.ctx(), &page_view)
            .await
            .unwrap();
        assert!(metadata.is_none(), "{name}");
        assert_eq!(runtime.count(KEY_QUERY), 1);
    }
}

fn wikidot_page_in_category_with_layout(layout: &str) -> TestDatabase {
    TestDatabase::new()
        .rows(
            KEY_QUERY,
            [metadata_key_row("[[include component:license-box]]")],
        )
        .rows(
            "FROM page_category",
            [row([
                ("slug", Value::from("_default")),
                ("theme_kind", Value::from("inherit")),
                ("theme_builtin_id", Value::BigInt(None)),
                ("theme_external_url", Value::String(None)),
                ("theme_custom_css", Value::String(None)),
                ("layout", Value::from(layout)),
            ])],
        )
}

#[tokio::test]
async fn the_category_layout_decides_whether_an_include_can_be_cached() {
    let page_view = sample_metadata_input(vec!["en".to_owned()]);
    for (layout, cacheable) in [("wikidot", true), ("wikijump", false)] {
        let runtime = wikidot_page_in_category_with_layout(layout).start().await;
        let metadata = anonymous_metadata(&runtime.ctx(), &page_view)
            .await
            .unwrap();
        assert_eq!(
            metadata.map(|metadata| metadata.cache_key.contains(":public=0:")),
            cacheable.then_some(true),
            "{layout}",
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                anonymous_metadata(ctx, &page_view).await
            })
            .await;
        assert_eq!(failed, 3);
    }

    let runtime = wikidot_page_in_category_with_layout("wikidot")
        .redis(REDIS_ERROR)
        .start()
        .await;
    let error = anonymous_metadata(&runtime.ctx(), &page_view)
        .await
        .err()
        .expect("a missing fence must not produce a key");
    assert!(error.to_string().contains("cache fence"));
}

#[test]
fn style_modules_beside_list_pages_keep_the_short_lived_cache() {
    assert_eq!(
        anonymous_article_cache_eligibility(concat!(
            "[[module CSS]]\n.box { color: red; }\n[[/module]]\n",
            "[[module ListPages category=\"fragment\"]]%%title_linked%%[[/module]]",
        )),
        Some(AnonymousArticleCacheEligibility::DynamicListPages),
    );
}

fn found_view(page: page::Model) -> GetPageViewOutput {
    GetPageViewOutput::Found {
        options: Box::default(),
        page: Box::new(page),
        page_revision: Box::new(sample_revision()),
        wikidot_snapshot: None,
        wikidot_breadcrumbs: Vec::new(),
        attributions: Vec::new(),
        authorship: None,
        page_reading_time: None,
        meta_tags: Vec::new(),
        page_rating: Default::default(),
        page_discussion: Default::default(),
        data_form: None,
        legacy_actions: Vec::new(),
        rate_actions: None,
        membership_actions: Vec::new(),
        content_warning_matches: Default::default(),
        reading_time: None,
        component_deprecations: Vec::new(),
        content_gate: None,
        has_inline_title_block: false,
        page_lock_status: None,
        can_view_source: false,
        can_view_history: false,
        theme_previewer_no_ui: false,
        theme_previewer_blank: false,
        theme_previewer_url: None,
        compiled_stylesheet_links: Vec::new(),
        manage_site_takeover: false,
        redirect_page: None,
        redirect_kind: None,
        wikitext: "source".to_owned(),
        compiled_body_html: "<p>body</p>".to_owned(),
        compiled_body_styles: Vec::new(),
        compiled_top_bar_html: None,
        compiled_side_bar_html: None,
        theme: ThemeSetting::default(),
    }
}

#[tokio::test]
async fn a_cached_view_is_returned_and_old_entries_leave_source_and_history_open() {
    let mut cached = serde_json::to_value(found_view(sample_page())).unwrap();
    let data = cached["data"].as_object_mut().unwrap();
    assert_eq!(data.remove("can_view_source"), Some(false.into()));
    assert_eq!(data.remove("can_view_history"), Some(false.into()));
    let cached = cached.to_string();
    let reply = format!("${}\r\n{cached}\r\n", cached.len());

    let runtime = TestDatabase::new()
        .redis(reply.leak().as_bytes())
        .start()
        .await;
    let page = ArticlePageCache::get(&runtime.ctx(), "key")
        .await
        .unwrap()
        .expect("the entry is cached");
    let page = serde_json::to_value(page).unwrap();
    assert_eq!(page["data"]["compiled_body_html"], "<p>body</p>");
    assert_eq!(page["data"]["can_view_source"], true);
    assert_eq!(page["data"]["can_view_history"], true);
}

fn is_redis_failure(error: &crate::error::ExnError, message: &str) -> bool {
    exn_any_error(error, |error| {
        matches!(error.error_type, ErrorType::RedisQuery) && error.message == message
    })
}

#[tokio::test]
async fn reading_the_cache_tells_a_miss_from_a_failure() {
    let runtime = TestDatabase::new().start().await;
    let missed = ArticlePageCache::get(&runtime.ctx(), "key").await.unwrap();
    assert!(missed.is_none());

    for (redis, message) in [
        (REDIS_ERROR, "failed to read cached article page view"),
        (REDIS_ONE, "failed to parse cached article page view"),
    ] {
        let runtime = TestDatabase::new().redis(redis).start().await;
        let error = ArticlePageCache::get(&runtime.ctx(), "key")
            .await
            .unwrap_err();
        assert!(is_redis_failure(&error, message), "{error:?}");
    }
}

#[tokio::test]
async fn storing_a_view_reports_what_could_not_be_written() {
    const REDIS_OK: &[u8] = b"+OK\r\n";
    let undatable = page::Model {
        created_at: OffsetDateTime::UNIX_EPOCH.replace_year(-1).unwrap(),
        ..sample_page()
    };
    for (redis, page, failure) in [
        (REDIS_OK, sample_page(), None),
        (
            REDIS_ERROR,
            sample_page(),
            Some("failed to write cached article page view"),
        ),
        (
            REDIS_OK,
            undatable,
            Some("failed to serialize article page view for cache"),
        ),
    ] {
        let runtime = TestDatabase::new().redis(redis).start().await;
        let stored =
            ArticlePageCache::set(&runtime.ctx(), "key", &found_view(page), 60).await;
        assert_eq!(stored.is_err(), failure.is_some());
        assert!(
            stored
                .err()
                .zip(failure)
                .is_none_or(|(error, message)| is_redis_failure(&error, message)),
        );
    }
}
