use super::super::pipeline::RenderInnerExpandedArgs;
use super::*;
use crate::locales::Localizations;
use crate::middleware::RpcTokenDigest;
use crate::models::page;
use crate::runtime::{ServerState, ServerStateInner, ServerStateParts};
use crate::services::ServiceContext;
use crate::services::blob::MimeAnalyzer;
use crate::services::context::RenderAheadCache;
use crate::services::context::test_state::{sample_category, sample_site};
use crate::services::email::EmailMailer;
use crate::services::render::IncludeMode;
use crate::services::render::render_options::{
    RenderContext, RenderDeadline, RenderInnerOptions, RenderPageOptions,
};
use crate::services::render::service::{
    RenderExpansionOptions, SharedExpandedIncludeCache,
};
use crate::services::render::{CorpusRenderScope, CorpusRenderTrace};
use crate::types::PageId;
use crate::types::PageVisibilityPolicy;
use redis::RedisConnectionInfo;
use redis::aio::MultiplexedConnection;
use rsmq_async::Rsmq;
use s3::Region;
use s3::bucket::Bucket;
use s3::creds::Credentials;
use sea_orm::Value;
use sea_orm::{DatabaseConnection, DbBackend, MockDatabase, TransactionTrait};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::Semaphore;

const FAKE_SCRIPT_SHA: &[u8] = b"$40\r\n0123456789abcdef0123456789abcdef01234567\r\n";

fn find_crlf(buffer: &[u8], start: usize) -> Option<usize> {
    buffer
        .get(start..)?
        .windows(2)
        .position(|pair| pair == b"\r\n")
        .map(|offset| start + offset)
}

fn resp_command(buffer: &[u8]) -> Option<(usize, Vec<u8>)> {
    if buffer.first() != Some(&b'*') {
        return None;
    }
    let line_end = find_crlf(buffer, 0)?;
    let count: usize = std::str::from_utf8(&buffer[1..line_end])
        .ok()?
        .parse()
        .ok()?;
    let mut pos = line_end + 2;
    let mut first_arg = Vec::new();
    for index in 0..count {
        if buffer.get(pos) != Some(&b'$') {
            return None;
        }
        let header_end = find_crlf(buffer, pos)?;
        let len: usize = std::str::from_utf8(&buffer[pos + 1..header_end])
            .ok()?
            .parse()
            .ok()?;
        let data_start = header_end + 2;
        let data_end = data_start + len;
        if buffer.len() < data_end + 2 {
            return None;
        }
        if index == 0 {
            first_arg = buffer[data_start..data_end].to_vec();
        }
        pos = data_end + 2;
    }
    Some((pos, first_arg))
}

async fn fake_redis_responder(mut stream: DuplexStream) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16_384];
    loop {
        while let Some((consumed, command)) = resp_command(&buffer) {
            buffer.drain(..consumed);
            let reply: &[u8] = if command.eq_ignore_ascii_case(b"SCRIPT") {
                FAKE_SCRIPT_SHA
            } else {
                b"+OK\r\n"
            };
            if stream.write_all(reply).await.is_err() {
                return;
            }
        }
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
    }
}

async fn duplex_redis_connection() -> MultiplexedConnection {
    let (client_stream, server_stream) = tokio::io::duplex(65_536);
    tokio::spawn(fake_redis_responder(server_stream));
    let connection_info: &'static RedisConnectionInfo =
        Box::leak(Box::new(RedisConnectionInfo::default()));
    let (connection, driver) = MultiplexedConnection::new(connection_info, client_stream)
        .await
        .expect("in-memory Redis connection");
    tokio::spawn(driver);
    connection
}

pub(super) async fn test_state() -> (ServerState, DatabaseConnection) {
    test_state_with_database(MockDatabase::new(DbBackend::Postgres).into_connection())
        .await
}

async fn test_state_with_database(
    database: DatabaseConnection,
) -> (ServerState, DatabaseConnection) {
    test_state_with_database_and_config(database, Config::integration_testing()).await
}

async fn test_state_with_config(config: Config) -> (ServerState, DatabaseConnection) {
    test_state_with_database_and_config(
        MockDatabase::new(DbBackend::Postgres).into_connection(),
        config,
    )
    .await
}

async fn test_state_with_database_and_config(
    database: DatabaseConnection,
    config: Config,
) -> (ServerState, DatabaseConnection) {
    test_state_with_tblocks_endpoint(database, config, None).await
}

async fn test_state_with_tblocks_endpoint(
    database: DatabaseConnection,
    config: Config,
    tblocks_endpoint: Option<String>,
) -> (ServerState, DatabaseConnection) {
    let redis = duplex_redis_connection().await;
    let rsmq_connection = duplex_redis_connection().await;
    let rsmq = Rsmq::new_with_connection(rsmq_connection, false, Some("rsmq"))
        .await
        .expect("RSMQ over in-memory Redis");
    let localizations = Localizations::open(&config.localization_path)
        .await
        .expect("repository localizations");
    let region = Region::Custom {
        region: "test".to_owned(),
        endpoint: "http://127.0.0.1:9".to_owned(),
    };
    let make_bucket = |name: &str| {
        Bucket::new(
            name,
            region.clone(),
            Credentials::anonymous().expect("anonymous credentials"),
        )
        .expect("in-memory S3 bucket handle")
    };
    let tblocks_bucket = match tblocks_endpoint {
        Some(endpoint) => Bucket::new(
            "test-tblocks",
            Region::Custom {
                region: "test".to_owned(),
                endpoint,
            },
            Credentials::anonymous().expect("anonymous credentials"),
        )
        .expect("fake S3 bucket handle")
        .with_path_style(),
        None => make_bucket("test-tblocks"),
    };
    let state = Arc::new(ServerStateInner::new(ServerStateParts {
        rpc_token_digest: RpcTokenDigest::parse(&"0".repeat(64)).expect("token digest"),
        database: database.clone(),
        redis,
        rsmq,
        localizations,
        mime_analyzer: MimeAnalyzer::spawn(),
        s3_files_bucket: make_bucket("test-files"),
        s3_tblocks_bucket: tblocks_bucket,
        mailcheck_api_client: mailcheck_client(),
        email_mailer: EmailMailer::local(),
        render_permits: Arc::new(Semaphore::new(4)),
        config,
    }));
    (state, database)
}

#[tokio::test]
async fn render_inner_expanded_renders_colour_spans_links_and_toc() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let source = "[[toc]]\n\n+ ##green|Section One##\n\nSome **bold** text and ##blue|a plain colour span## here.\n\n**##red|[[[inner-page|the inner page]]]##**\n\nA normal [[[other-page|link]]] and **##orange|bold coloured text##**.\n";
    let page_info = fallback_test_page_info("colour-page", "Colour Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let output = RenderService::render_inner_expanded(RenderInnerExpandedArgs {
        ctx: &ctx,
        expanded: super::super::ExpandedRenderWikitext {
            theme_previewer_blank: false,
            theme_previewer_url: None,
            wikidot_compat_html: CompatHtmlFragments::new(source),
            wikidot_compat_text: CompatTextFragments::new(source),
            wikitext: source.to_owned(),
            included_pages: Vec::new(),
            expanded_include_count: 0,
            nested_list_pages_suppressed: false,
            url_offset_list_pages_content_bytes: 0,
            runtime_css_insertions: Vec::new(),
        },
        page_info: &page_info,
        settings: &settings,
        current_site_id: None,
        current_category_id: None,
        current_page_id: None,
        viewer_user_id: None,
        text_block_page_id: None,
        html_block_owner_slug: None,
        hosted_code_source: None,
        allow_wikidot_styleframe: false,
        page_preview: false,
        current_site: None,
        trace: None,
        persist_compiled_text: false,
        trusted_corpus_render: false,
        observed_user_info: Some(Vec::new()),
        defer_residual_marker_cleanup: false,
        deadline: RenderDeadline::new(Duration::from_secs(60)),
    })
    .await
    .expect("render_inner_expanded");

    assert_eq!(output.html_output.body, EXPECTED_BODY);
}

#[tokio::test]
async fn corpus_replay_expansion_disallows_wikidot_styleframes() {
    let (state, database) = test_state_with_database(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([vec![sample_site()]])
            .into_connection(),
    )
    .await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("corpus-page", "Corpus Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let expanded = RenderService::expand_corpus_replay_wikitext(
        &ctx,
        "Body".to_owned(),
        page_info,
        settings,
        PageId {
            site_id: 1,
            category_id: 5,
            page_id: 1,
        },
    )
    .await
    .expect("corpus replay expansion");

    assert!(!expanded.wikidot_compat_html.allow_wikidot_styleframe());
}

#[tokio::test]
async fn render_inner_expanded_records_worker_queue_time_when_tracing() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let source = "A traced render.";
    let page_info = fallback_test_page_info("traced-page", "Traced Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let trace = CorpusRenderTrace::new();
    let mut args = render_args(&ctx, expanded_wikitext(source), &page_info, &settings);
    args.trace = Some((&trace, CorpusRenderScope::Body));

    RenderService::render_inner_expanded(args)
        .await
        .expect("render_inner_expanded");

    assert!(trace.snapshot().timings.contains_key("body.worker_queue"));
}

#[tokio::test]
async fn nested_list_revisions_modules_stay_literal_in_any_case() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let source = "[[module ListRevisions]]\n[[MODULE ListRevisions]]\n%%title%%\n[[/module]]\n[[/module]]";
    let page_info = fallback_test_page_info("nested", "Nested");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);

    let output = crate::services::render::list_revisions::expand_list_revisions_modules(
        &ctx,
        source.to_owned(),
        &settings,
        Some(1),
        None,
        false,
        &page_info,
        Default::default(),
        &mut CompatHtmlFragments::new(source),
        &mut CompatTextFragments::new(source),
    )
    .await
    .expect("a nested module needs no query");

    assert_eq!(output, source);
}

const EXPECTED_BODY: &str = "<table style=\"margin:0; padding:0\"><tr><td style=\"margin:0; padding:0\"><div id=\"toc\"><div id=\"toc-action-bar\"><a href=\"javascript:;\" onclick=\"WIKIDOT.page.listeners.foldToc(event)\">Fold</a><a style=\"display: none\" href=\"javascript:;\" onclick=\"WIKIDOT.page.listeners.unfoldToc(event)\">Unfold</a></div><div class=\"title\">Table of Contents</div><div id=\"toc-list\"><div style=\"margin-left: 1em;\"><a href=\"#toc0\">Section One</a></div></div></div></td></tr></table><h1 id=\"toc0\"><span><span style=\"color: green\">Section One</span></span></h1><p>Some <strong>bold</strong> text and <span style=\"color: blue\">a plain colour span</span> here.</p><p><strong><span style=\"color: red\"><a href=\"/inner-page\">the inner page</a></span></strong></p><p>A normal <a href=\"/other-page\">link</a> and <strong><span style=\"color: orange\">bold coloured text</span></strong>.</p>";

fn mailcheck_client() -> reqwest::Client {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    reqwest::Client::new()
}

pub(super) fn render_args<'a, 'b, 'c>(
    ctx: &'a ServiceContext<'b>,
    expanded: super::super::ExpandedRenderWikitext,
    page_info: &'a ftml::data::PageInfo<'c>,
    settings: &'a WikitextSettings,
) -> RenderInnerExpandedArgs<'a, 'b, 'c> {
    RenderInnerExpandedArgs {
        ctx,
        expanded,
        page_info,
        settings,
        current_site_id: None,
        current_category_id: None,
        current_page_id: None,
        viewer_user_id: None,
        text_block_page_id: None,
        html_block_owner_slug: None,
        hosted_code_source: None,
        allow_wikidot_styleframe: false,
        page_preview: false,
        current_site: None,
        trace: None,
        persist_compiled_text: false,
        trusted_corpus_render: false,
        observed_user_info: Some(Vec::new()),
        defer_residual_marker_cleanup: false,
        deadline: RenderDeadline::new(Duration::from_secs(60)),
    }
}

fn expanded_wikitext(source: &str) -> super::super::ExpandedRenderWikitext {
    super::super::ExpandedRenderWikitext {
        theme_previewer_blank: false,
        theme_previewer_url: None,
        wikidot_compat_html: CompatHtmlFragments::new(source),
        wikidot_compat_text: CompatTextFragments::new(source),
        wikitext: source.to_owned(),
        included_pages: Vec::new(),
        expanded_include_count: 0,
        nested_list_pages_suppressed: false,
        url_offset_list_pages_content_bytes: 0,
        runtime_css_insertions: Vec::new(),
    }
}

#[tokio::test]
async fn render_inner_expanded_restores_html_blocks_beside_a_table_of_contents() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let source = "[[toc]]\n\n+ Section One\n\n[[html]]\n<b>raw block</b>\n[[/html]]\n\nBody <span style=\"color: red\">red text</span>.\n";
    let page_info = fallback_test_page_info("html-page", "Html Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let output = RenderService::render_inner_expanded(render_args(
        &ctx,
        expanded_wikitext(source),
        &page_info,
        &settings,
    ))
    .await
    .expect("render_inner_expanded");

    assert!(output.html_output.body.contains("html-block-iframe"));
    assert!(output.html_output.body.contains("Section One"));
    assert!(output.html_output.body.contains("toc-list"));
    assert!(output.html_output.body.contains("red text"));
}

#[tokio::test]
async fn render_inner_expanded_oversized_page_fails_closed_on_ftml_budget() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let source = oversized_budget_source();
    let page_info = fallback_test_page_info("oversized-page", "Oversized Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut args = render_args(&ctx, expanded_wikitext(&source), &page_info, &settings);
    args.current_site_id = Some(1);
    args.current_site = Some(syntax_test_site(1, "fallback-site"));
    let output = RenderService::render_inner_expanded(args)
        .await
        .expect("render_inner_expanded");

    assert!(
        output
            .errors
            .iter()
            .any(|error| error.kind() == ftml::parsing::ParseErrorKind::InputTooLarge)
    );
    assert!(output.html_output.body.contains("quick brown fox"));
    assert!(
        output
            .html_output
            .body
            .contains("&lt;b&gt;fallback raw block&lt;/b&gt;")
    );
    assert!(
        !output
            .html_output
            .body
            .contains("<b>fallback raw block</b>")
    );
    assert_eq!(state.render_permits.available_permits(), 4);
    assert!(output.html_output.body.contains("[[html]]"));
}

#[tokio::test]
async fn render_inner_expanded_work_budget_exceeded_fails_closed() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let source = concat!(
        "[[html]]\n<b>raw block</b>\n[[/html]]\n",
        "<iframe src=\"/-/wikidot-interwiki/styleFrame.html?priority=1\" style=\"display: none\"></iframe>\n",
        "<iframe src=\"javascript:alert(1)\"></iframe>",
    );
    let page_info = fallback_test_page_info("work-budget-page", "Work Budget Page");
    let mut settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    settings.max_work_units = Some(0);
    let output = RenderService::render_inner_expanded(render_args(
        &ctx,
        expanded_wikitext(source),
        &page_info,
        &settings,
    ))
    .await
    .expect("render_inner_expanded");

    assert!(output.errors.iter().any(|error| {
        error.kind() == ftml::parsing::ParseErrorKind::WorkBudgetExceeded
    }));
    assert!(
        output
            .html_output
            .body
            .contains("&lt;b&gt;raw block&lt;/b&gt;")
    );
    assert!(output.html_output.body.contains("&lt;iframe"));
    assert!(!output.html_output.body.contains("<iframe"));
    assert!(!output.html_output.body.contains("src=\"javascript:"));
    assert_eq!(state.render_permits.available_permits(), 4);
}

#[tokio::test]
async fn render_inner_expanded_loads_current_page_images_for_first_attachment() {
    let (state, database) = test_state_with_database(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<page::Model>::new()])
            .into_connection(),
    )
    .await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("image-page", "Image Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut args = render_args(
        &ctx,
        expanded_wikitext("[[image :first]]\n\nHello **world**"),
        &page_info,
        &settings,
    );
    args.current_site_id = Some(1);
    args.current_page_id = Some(1);
    args.current_site = Some(syntax_test_site(1, "image-site"));
    let output = RenderService::render_inner_expanded(args)
        .await
        .expect("render_inner_expanded");
    assert!(output.html_output.body.contains("world"));
}

fn oversized_budget_source() -> String {
    let mut source = String::from(
        "[[code]]\nfallback code block\n[[/code]]\n\n[[html]]\n<b>fallback raw block</b>\n[[/html]]\n\n",
    );
    let filler = "The quick brown fox jumps over the lazy dog.\n\n";
    while source.len() < 5_600_000 {
        source.push_str(filler);
    }
    source
}

#[tokio::test]
async fn oversized_parse_waits_for_a_render_permit() {
    let mut config = Config::integration_testing();
    config.render_queue_timeout = Duration::from_millis(1);
    let (state, database) = test_state_with_config(config).await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let _held = state
        .render_permits
        .clone()
        .acquire_many_owned(4)
        .await
        .expect("hold every render permit");

    let source = oversized_budget_source();
    let page_info = fallback_test_page_info("oversized-page", "Oversized Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let error = RenderService::render_inner_expanded(render_args(
        &ctx,
        expanded_wikitext(&source),
        &page_info,
        &settings,
    ))
    .await
    .expect_err("a saturated permit pool must stop the parse");
    assert!(
        format!("{error:?}")
            .contains("timed out waiting for a free wikitext render slot"),
        "{error:?}"
    );
}

#[tokio::test]
async fn oversized_parse_deadline_exhaustion_is_a_render_timeout() {
    let mut config = Config::integration_testing();
    config.preprocess_timeout = Duration::ZERO;
    config.render_timeout = Duration::ZERO;
    let (state, database) = test_state_with_config(config).await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let source = oversized_budget_source();
    let page_info = fallback_test_page_info("oversized-page", "Oversized Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut args = render_args(&ctx, expanded_wikitext(&source), &page_info, &settings);
    args.deadline = RenderDeadline::new(Duration::ZERO);
    let error = RenderService::render_inner_expanded(args)
        .await
        .expect_err("an exhausted deadline must stop the parse");
    assert!(
        format!("{error:?}").contains("render deadline exhausted before wikitext parse"),
        "{error:?}"
    );
    assert_eq!(state.render_permits.available_permits(), 4);
}

pub(super) fn expansion_options() -> RenderExpansionOptions<'static> {
    RenderExpansionOptions {
        current_site: None,
        current_site_id: None,
        current_page_id: None,
        viewer_user_id: None,
        viewer_identity_is_actual: false,
        current_page_data_form_values: None,
        inflight_include_wikitext: None,
        max_include_expansions: 1,
        include_mode: IncludeMode::All,
        trusted_corpus_render: false,
        render_cost_budget: RenderCostBudget::new_default(),
        expanded_include_cache: SharedExpandedIncludeCache::default(),
        trace: None,
        url: UrlArguments::default(),
        list_pages_pager_route:
            crate::services::render::list_pages::ListPagesPagerRoute::SavedPage,
        page_preview: false,
        allow_wikidot_styleframe: false,
        suppress_nested_list_pages: false,
        view_independent_compiled: false,
    }
}

#[tokio::test]
async fn expansion_strips_page_metadata_modules() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("metadata-page", "Metadata Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let expanded = RenderService::expand_render_wikitext(
        &ctx,
        "[[module Preview]]\nSummary\n[[/module]]\n[[module NoIndex]]\nBody".to_owned(),
        &page_info,
        &settings,
        expansion_options(),
    )
    .await
    .expect("expansion without a database");
    assert_eq!(expanded.wikitext.trim(), "Body");
}

fn component_expansion_options(
    current_site_id: Option<i64>,
    render_cost_budget: Arc<RenderCostBudget>,
) -> RenderExpansionOptions<'static> {
    RenderExpansionOptions {
        current_site: None,
        current_site_id,
        current_page_id: None,
        viewer_user_id: None,
        viewer_identity_is_actual: false,
        current_page_data_form_values: None,
        inflight_include_wikitext: None,
        max_include_expansions: 8,
        include_mode: IncludeMode::All,
        trusted_corpus_render: false,
        render_cost_budget,
        expanded_include_cache: SharedExpandedIncludeCache::default(),
        trace: None,
        url: UrlArguments::default(),
        list_pages_pager_route:
            crate::services::render::list_pages::ListPagesPagerRoute::SavedPage,
        page_preview: false,
        allow_wikidot_styleframe: true,
        suppress_nested_list_pages: false,
        view_independent_compiled: false,
    }
}

fn component_page_model() -> page::Model {
    page::Model {
        page_id: 42,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
        from_wikidot: false,
        site_id: 1,
        latest_revision_id: Some(43),
        page_category_id: 5,
        slug: "component:card".to_owned(),
        discussion_thread_id: None,
        layout: None,
        theme_kind: "inherit".to_owned(),
        theme_builtin_id: None,
        theme_external_url: None,
        theme_custom_css: None,
        rating_disabled: false,
        source_restricted: false,
        history_restricted: false,
        visibility_policy: PageVisibilityPolicy::Default,
        license: None,
        license_other: None,
        bot_access: None,
        base_theme_page_id: None,
        source_revision_count: None,
        history_import_mode: "none".to_owned(),
        watchers_imported_at: None,
        max_source_length_override: None,
    }
}

fn component_batch_row(source: &str) -> BTreeMap<String, Value> {
    BTreeMap::from([
        ("a".to_owned(), Value::BigInt(Some(42))),
        ("b".to_owned(), Value::String(Some("Card".to_owned()))),
        ("c".to_owned(), Value::String(Some(source.to_owned()))),
    ])
}

fn primed_component_database(external_source: &str) -> MockDatabase {
    MockDatabase::new(DbBackend::Postgres)
        .append_query_results([Vec::<BTreeMap<String, Value>>::new()])
        .append_query_results([[component_page_model()]])
        .append_query_results([[component_batch_row(external_source)]])
}

#[tokio::test]
async fn expansion_expands_inline_components_without_a_site() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("component-page", "Component Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let source = "[[define-component name=\"callout\"]]\n[[param name=\"title\" type=\"string\" default=\"Notice\"]]\n== {{$title}} ==\n[[/define-component]]\n[[component callout | title=\"Hello\"]]";
    let expanded = RenderService::expand_render_wikitext(
        &ctx,
        source.to_owned(),
        &page_info,
        &settings,
        component_expansion_options(None, RenderCostBudget::new_default()),
    )
    .await
    .expect("inline component expansion");
    assert!(
        expanded.wikitext.contains("== Hello =="),
        "{}",
        expanded.wikitext
    );
    assert!(!expanded.wikitext.contains("[[component"));
}

#[tokio::test]
async fn expansion_loads_external_components_within_the_load_budget() {
    let external_source =
        "[[param name=\"title\" type=\"string\" required=\"true\"]]\n[Card: {{$title}}]";
    let (state, database) = test_state_with_database(
        primed_component_database(external_source).into_connection(),
    )
    .await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("component-page", "Component Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let expanded = RenderService::expand_render_wikitext(
        &ctx,
        "[[component component:card | title=\"SCP-173\"]]".to_owned(),
        &page_info,
        &settings,
        component_expansion_options(Some(1), RenderCostBudget::new_default()),
    )
    .await
    .expect("external component expansion");
    assert!(
        expanded.wikitext.contains("[Card: SCP-173]"),
        "{}",
        expanded.wikitext
    );
}

#[tokio::test]
async fn expansion_rejects_external_component_over_the_load_budget() {
    let oversized = "x".repeat(768 * 1024 + 1);
    let (state, database) =
        test_state_with_database(primed_component_database(&oversized).into_connection())
            .await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("component-page", "Component Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let error = RenderService::expand_render_wikitext(
        &ctx,
        "[[component component:card]]".to_owned(),
        &page_info,
        &settings,
        component_expansion_options(Some(1), RenderCostBudget::new_default()),
    )
    .await
    .expect_err("an oversized external component source must fail the expansion");
    assert!(
        format!("{error:?}").contains("render cost budget exhausted"),
        "{error:?}"
    );
}

#[tokio::test]
async fn expansion_component_budget_error_is_a_render_error() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("component-page", "Component Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let items = (0..256)
        .map(|index| format!("item{index}"))
        .collect::<Vec<_>>()
        .join(",");
    let source = format!(
        "[[define-component name=\"amp\"]]\n[[param name=\"items\" type=\"list\"]]\n[[foreach entry in items]]<p>{{$entry}} with a long repeated template body</p>\n[[/foreach]][[/define-component]]\n[[component amp | items=\"{items}\"]]"
    );
    let budget = RenderCostBudget::with_expanded_byte_budget(1_000_000, 2_048);
    let error = RenderService::expand_render_wikitext(
        &ctx,
        source,
        &page_info,
        &settings,
        component_expansion_options(None, budget),
    )
    .await
    .expect_err("amplified component output must fail the expansion");
    assert!(
        format!("{error:?}").contains("render cost budget exhausted"),
        "{error:?}"
    );
}

#[test]
fn render_deadline_tracks_remaining_budget() {
    let deadline = RenderDeadline::new(Duration::from_secs(60));
    assert!(deadline.remaining() <= Duration::from_secs(60));
    assert!(deadline.remaining() > Duration::from_secs(59));
    deadline.check("wikitext parse").expect("budget remains");

    let extended = deadline.with_budget_at_least(Duration::from_secs(120));
    assert!(extended.remaining() > Duration::from_secs(119));
    let unshrunk = extended.with_budget_at_least(Duration::from_secs(1));
    assert!(unshrunk.remaining() > Duration::from_secs(119));

    let expired = RenderDeadline::new(Duration::ZERO);
    assert_eq!(expired.remaining(), Duration::ZERO);
    let error = expired
        .check("wikitext parse")
        .expect_err("an exhausted deadline must fail the checkpoint");
    assert!(
        format!("{error:?}").contains("render deadline exhausted before wikitext parse"),
        "{error:?}"
    );
}

#[tokio::test]
async fn render_deadline_run_bounds_stage_futures() {
    let deadline = RenderDeadline::new(Duration::from_secs(60));
    let value = deadline
        .run("timed out", async { Ok::<_, &str>(7) })
        .await
        .expect("a ready stage future completes");
    assert_eq!(value, 7);

    let expired = RenderDeadline::new(Duration::ZERO);
    let error = expired
        .run("timed out", std::future::pending::<Result<(), &str>>())
        .await
        .expect_err("a pending stage future must hit the deadline");
    assert_eq!(error, "timed out");
}

#[tokio::test]
async fn render_permit_wait_classifies_deadline_vs_queue_timeout() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let _held = state
        .render_permits
        .clone()
        .acquire_many_owned(4)
        .await
        .expect("hold every render permit");
    let error =
        RenderService::acquire_render_permit(&ctx, RenderDeadline::new(Duration::ZERO))
            .await
            .expect_err("an exhausted deadline must not wait for a permit");
    assert!(
        format!("{error:?}").contains(
            "render deadline exhausted waiting for a free wikitext render slot"
        ),
        "{error:?}"
    );
    drop(_held);

    let mut config = Config::integration_testing();
    config.render_queue_timeout = Duration::from_millis(1);
    let (state, database) = test_state_with_config(config).await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let _held = state
        .render_permits
        .clone()
        .acquire_many_owned(4)
        .await
        .expect("hold every render permit");
    let error = RenderService::acquire_render_permit(
        &ctx,
        RenderDeadline::new(Duration::from_secs(60)),
    )
    .await
    .expect_err("a saturated permit pool must hit the queue timeout");
    assert!(
        format!("{error:?}")
            .contains("timed out waiting for a free wikitext render slot"),
        "{error:?}"
    );
}

#[tokio::test]
async fn exhausted_parse_deadline_defuses_protection_instead_of_panicking() {
    let mut config = Config::integration_testing();
    config.preprocess_timeout = Duration::ZERO;
    config.render_timeout = Duration::ZERO;
    let (state, database) = test_state_with_config(config).await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("deadline-page", "Deadline Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut args = render_args(
        &ctx,
        expanded_wikitext("Hello **world**"),
        &page_info,
        &settings,
    );
    args.deadline = RenderDeadline::new(Duration::ZERO);
    let error = RenderService::render_inner_expanded(args)
        .await
        .expect_err("an exhausted deadline must stop the parse stage");
    assert!(
        format!("{error:?}").contains("render deadline exhausted before wikitext parse"),
        "{error:?}"
    );
}

#[tokio::test]
async fn permit_wait_failure_defuses_protection_instead_of_panicking() {
    let mut config = Config::integration_testing();
    config.render_queue_timeout = Duration::from_millis(1);
    let (state, database) = test_state_with_config(config).await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let _held = state
        .render_permits
        .clone()
        .acquire_many_owned(4)
        .await
        .expect("hold every render permit");
    let page_info = fallback_test_page_info("deadline-page", "Deadline Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let args = render_args(
        &ctx,
        expanded_wikitext("Hello **world**"),
        &page_info,
        &settings,
    );
    let error = RenderService::render_inner_expanded(args)
        .await
        .expect_err("a saturated permit pool must fail the parse stage");
    assert!(
        format!("{error:?}")
            .contains("timed out waiting for a free wikitext render slot"),
        "{error:?}"
    );
}

#[tokio::test]
async fn cancelling_permit_wait_defuses_protection_instead_of_panicking() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let _held = state
        .render_permits
        .clone()
        .acquire_many_owned(4)
        .await
        .expect("hold every render permit");
    let page_info = fallback_test_page_info("deadline-page", "Deadline Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let args = render_args(
        &ctx,
        expanded_wikitext("Hello **world**"),
        &page_info,
        &settings,
    );
    // Dropping the render future while it waits for a permit models the
    // expansion timeout cancelling a nested render: the armed protection
    // bundle must be defused, not panic in Drop.
    let outcome = tokio::time::timeout(
        Duration::from_millis(50),
        RenderService::render_inner_expanded(args),
    )
    .await;
    assert!(outcome.is_err(), "the permit wait must still be pending");
}

#[tokio::test]
async fn render_inner_renders_within_one_deadline() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("deadline-page", "Deadline Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let output = RenderService::render_inner(
        &ctx,
        "Hello **world**".to_owned(),
        &page_info,
        &settings,
        RenderInnerOptions {
            observed_user_info: Some(Vec::new()),
            render_context: RenderContext::none(),
            viewer_user_id: None,
            viewer_identity_is_actual: false,
            current_page_data_form_values: None,
            inflight_include_wikitext: None,
            max_include_expansions: 1,
            include_mode: IncludeMode::All,
            trusted_corpus_render: false,
            render_cost_budget: RenderCostBudget::new_default(),
            expanded_include_cache: SharedExpandedIncludeCache::default(),
            trace: None,
            persist_compiled_text: false,
            url: UrlArguments::default(),
        },
    )
    .await
    .expect("render_inner within the deadline");
    assert!(output.html_output.body.contains("world"));
}

#[tokio::test]
async fn render_wikidot_syntax_inner_renders_within_one_deadline() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("syntax-page", "Syntax Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let output = RenderService::render_wikidot_syntax_inner(
        &ctx,
        "Hello **world**".to_owned(),
        &page_info,
        &settings,
        1,
        None,
        syntax_test_site(1, "syntax-site"),
    )
    .await
    .expect("syntax render within the deadline");
    assert!(output.html_output.body.contains("world"));
}

fn syntax_test_site(site_id: i64, slug: &str) -> crate::models::site::Model {
    let ts = OffsetDateTime::from_unix_timestamp(1_700_000_000 + site_id)
        .expect("valid timestamp");
    crate::models::site::Model {
        site_id,
        created_at: ts,
        updated_at: Some(ts),
        deleted_at: None,
        from_wikidot: false,
        access_policy: crate::types::AccessPolicy::Open,
        slug: slug.to_string(),
        name: format!("Site {site_id}"),
        tagline: "Default tagline".to_string(),
        description: "Default description".to_string(),
        locale: "en".to_string(),
        default_page: "start".to_string(),
        top_bar_page: "nav:top".to_string(),
        side_bar_page: "nav:side".to_string(),
        preferred_domain: None,
        layout: None,
        license: crate::types::License::CcBySa40,
        forum_max_nest_level: 3,
        favicon_source: None,
        ios_icon_source: None,
        windows_tile_source: None,
        settings_revision: 1,
        welcome_page: "system:welcome".to_string(),
        google_analytics_enabled: false,
        google_analytics_profile: None,
        show_top_toolbar: true,
        show_bottom_toolbar: true,
        promote_on_other_sites: false,
        membership_by_application: false,
        membership_by_password: false,
        ban_search_enabled: false,
        forum_enabled: true,
        mailto_enabled: false,
        forum_signatures_enabled: true,
        forum_allow_self_delete: false,
        forum_necropost_threshold_days: None,
        forum_necropost_block: false,
        forum_collapsible_word_limit: None,
        block_cross_site_includes: false,
        enable_legacy_includes: true,
        allow_ad_hoc_tags: true,
        enable_section_editing: true,
        enable_append_editing: false,
        enable_data_forms: true,
        page_tags_help_copy: None,
        initial_score: 0,
        require_deletion_message: false,
        restrict_new_category_creation: false,
        exclude_deleted_user_votes: false,
        exclude_banned_user_votes: false,
        exclude_departed_user_votes: false,
        nice_score_easter_egg: false,
        custom_js_enabled: false,
        custom_js: None,
        delete_fragments_with_parent: false,
        hide_individual_votes: false,
        karma_enabled: false,
        max_image_file_size_bytes: None,
        max_image_width: None,
        max_image_height: None,
        forum_summary_wrap_length: None,
        forum_post_wrap_length: None,
        hide_score_before_vote: false,
        self_vote_blocked_values: vec![],
        editor_layout: None,
        deny_empty_pages: false,
        drafts_enabled: true,
        draft_expiry_days: None,
        draft_require_discard_confirm: false,
        membership_password_hash: None,
        membership_application_passcode: None,
        membership_application_decline_message: None,
        membership_minimum_age: None,
        membership_application_cooldown_days: None,
        membership_application_instructions: None,
        membership_required_read_page: None,
        master_admin_user_id: Some(1),
        educational: false,
        educational_organization: None,
        educational_purpose: None,
        watchers_imported_at: None,
    }
}

#[tokio::test]
async fn render_inner_expanded_wikijump_layout_rewrites_images_and_javascript_anchors() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let source = "[[toc]]\n\n+ Section One\n\n[[image https://example.com/a.png]]\n";
    let page_info = fallback_test_page_info("wikijump-layout-page", "Wikijump Layout");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
    let output = RenderService::render_inner_expanded(render_args(
        &ctx,
        expanded_wikitext(source),
        &page_info,
        &settings,
    ))
    .await
    .expect("render_inner_expanded");

    assert!(
        output
            .html_output
            .body
            .contains(r#"crossorigin="anonymous""#),
        "{}",
        output.html_output.body
    );
    assert!(
        output.html_output.body.contains("<button"),
        "{}",
        output.html_output.body
    );
    assert!(
        !output.html_output.body.contains("javascript:;"),
        "{}",
        output.html_output.body
    );

    let plain = RenderService::render_inner_expanded(render_args(
        &ctx,
        expanded_wikitext("Plain **text** only.\n"),
        &page_info,
        &settings,
    ))
    .await
    .expect("render_inner_expanded plain");
    assert!(plain.html_output.body.contains("Plain"));
    assert!(!plain.html_output.body.contains("crossorigin"));
    assert!(!plain.html_output.body.contains("<button"));
}

#[tokio::test]
async fn render_inner_expanded_persists_hosted_code_from_the_source_scan() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("fake S3 listener");
    let endpoint = format!("http://{}", listener.local_addr().expect("listener addr"));
    let uploads = Arc::new(AtomicUsize::new(0));
    let server_uploads = uploads.clone();
    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let uploads = server_uploads.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0_u8; 4096];
                loop {
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                    let Some(header_end) =
                        request.windows(4).position(|window| window == b"\r\n\r\n")
                    else {
                        continue;
                    };
                    let headers =
                        String::from_utf8_lossy(&request[..header_end]).to_lowercase();
                    let content_length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if request.len() >= header_end + 4 + content_length {
                        break;
                    }
                }
                if request.starts_with(b"PUT ") {
                    uploads.fetch_add(1, Ordering::SeqCst);
                }
                let _ = socket
                    .write_all(
                        b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\netag: \"fake\"\r\nconnection: close\r\n\r\n",
                    )
                    .await;
            });
        }
    });

    let (state, database) = test_state_with_tblocks_endpoint(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([
                Vec::<sea_orm::MockRow>::new(),
                Vec::<sea_orm::MockRow>::new(),
            ])
            .append_query_results([vec![crate::models::text_block::Model {
                block_type: crate::types::TextBlockType::Code,
                page_id: 1,
                block_index: 1,
                s3_filename: "text-blocks/1/code/fake".to_owned(),
                block_name: None,
                text_type: Some("css".to_owned()),
                wikidot_sha1: None,
            }]])
            .append_exec_results([
                sea_orm::MockExecResult {
                    last_insert_id: 0,
                    rows_affected: 0,
                },
                sea_orm::MockExecResult {
                    last_insert_id: 0,
                    rows_affected: 1,
                },
            ])
            .into_connection(),
        Config::integration_testing(),
        Some(endpoint),
    )
    .await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let source = "[[code type=\"css\"]]\n.hosted { color: red; }\n[[/code]]\n";
    let page_info = fallback_test_page_info("hosted-code-page", "Hosted Code");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut args = render_args(&ctx, expanded_wikitext(source), &page_info, &settings);
    args.text_block_page_id = Some(1);
    args.hosted_code_source = Some(
        super::super::scan_hosted_code_blocks(source)
            .expect("scan own-source code blocks"),
    );
    let output = RenderService::render_inner_expanded(args)
        .await
        .expect("render_inner_expanded");

    assert!(output.html_output.body.contains("hosted"));
    assert_eq!(uploads.load(Ordering::SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn pages_in_one_batch_reuse_the_rendered_navigation() {
    let (state, database) = test_state_with_database(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results(vec![Vec::<sea_orm::MockRow>::new(); 8])
            .into_connection(),
    )
    .await;
    let transaction = database.begin().await.expect("mock transaction");
    let batch = Arc::new(RenderAheadCache::default());
    for (slug, source) in [("nav:top", "**top menu**"), ("nav:side", "//side menu//")] {
        batch
            .nav_source(1, slug, async { Ok(Some(source.into())) })
            .await
            .expect("navigation source");
    }
    let group = Arc::default();
    let page_info = fallback_test_page_info("nav-page", "Nav Page");
    let mut outputs = Vec::new();
    for page_id in [10, 11] {
        let ctx = ServiceContext::new(&state, &transaction)
            .with_render_ahead_cache(Arc::clone(&batch))
            .with_render_ahead_nav_group(Arc::clone(&group));
        ctx.cache_site_by_id(1, &wikidot_site("scp-wiki", None));
        ctx.cache_category_by_id(1, 5, &sample_category("_default"));
        let output = RenderService::render_page_with_include_limit(
            &ctx,
            "Body".to_owned(),
            &page_info,
            Layout::Wikidot,
            PageId {
                site_id: 1,
                category_id: 5,
                page_id,
            },
            RenderPageOptions {
                max_include_expansions: 8,
                trusted_corpus_render: false,
                viewer_user_id: None,
                viewer_identity_is_actual: false,
                current_page_data_form_values: None,
                inflight_include_wikitext: None,
                persist_page_artifacts: true,
                parent_render_cost_budget: None,
                url: UrlArguments::default(),
                trace: None,
            },
        )
        .await
        .expect("page render");
        let texts = ctx.take_pending_text_writes().expect("pending texts");
        outputs.push((output, texts.into_iter().collect::<BTreeMap<_, _>>()));
    }

    let (first, first_texts) = &outputs[0];
    let (second, second_texts) = &outputs[1];
    let top = first.compiled_top_bar_html_hash.expect("top bar");
    let side = first.compiled_side_bar_html_hash.expect("side bar");
    assert!(first_texts[&top].contains("<strong>top menu</strong>"));
    assert!(first_texts[&side].contains("<em>side menu</em>"));
    assert_eq!(second.compiled_top_bar_html_hash, Some(top));
    assert_eq!(second.compiled_side_bar_html_hash, Some(side));
    assert!(!second_texts.contains_key(&top));
    assert!(!second_texts.contains_key(&side));
}

#[tokio::test]
async fn render_inner_expanded_prefetches_rate_context_only_when_invoked() {
    let source_without_rate = "Plain text without rate module.";
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    let page_info = fallback_test_page_info("no-rate", "No Rate");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut args = render_args(
        &ctx,
        expanded_wikitext(source_without_rate),
        &page_info,
        &settings,
    );
    args.current_site_id = Some(1);
    args.current_category_id = Some(5);
    args.current_page_id = Some(10);
    let output = RenderService::render_inner_expanded(args)
        .await
        .expect("render without rate module should not query rating settings");
    assert!(!output.html_output.body.contains("page-rate-widget"));

    let mut footnote_args = render_args(
        &ctx,
        expanded_wikitext("[[footnote]]\n[[module Rate]]\n[[/footnote]]"),
        &page_info,
        &settings,
    );
    footnote_args.current_site_id = Some(1);
    footnote_args.current_category_id = Some(5);
    footnote_args.current_page_id = Some(10);
    let footnote_output = RenderService::render_inner_expanded(footnote_args)
        .await
        .expect("literal Rate source inside a footnote should not query rating settings");
    assert!(
        footnote_output.html_output.body.contains("[[module Rate]]"),
        "{}",
        footnote_output.html_output.body,
    );

    let mut preview_args = render_args(
        &ctx,
        expanded_wikitext("[[module Rate]]\n"),
        &page_info,
        &settings,
    );
    preview_args.page_preview = true;
    preview_args.current_page_id = Some(10);
    let preview_output = RenderService::render_inner_expanded(preview_args)
        .await
        .expect("preview with rate module uses defaults without site/category");
    assert!(
        preview_output
            .html_output
            .body
            .contains(r#"class="page-rate-widget-box""#),
        "{}",
        preview_output.html_output.body,
    );
}

#[tokio::test]
async fn render_inner_expanded_uses_render_ahead_cache_and_defuses_on_rate_error() {
    let cache = Arc::new(RenderAheadCache::default());
    cache
        .inputs
        .set(Some(
            crate::services::page_revision::RenderAheadInputs::for_rate_test(
                std::collections::HashMap::from([(
                    10,
                    ftml::data::ScoreValue::Integer(69),
                )]),
                BTreeMap::from([(10, 4)]),
            ),
        ))
        .expect("fresh cache accepts test inputs");
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction)
        .with_render_ahead_cache(Arc::clone(&cache));
    let mut site = wikidot_site("scp-wiki", None);
    site.nice_score_easter_egg = true;
    ctx.cache_site_by_id(1, &site);
    let mut category = sample_category("_default");
    category.rating_type = Some("plus-minus".to_owned());
    ctx.cache_category_by_id(1, 5, &category);

    let page_info = fallback_test_page_info("cached-rate", "Cached Rate");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let mut args = render_args(
        &ctx,
        expanded_wikitext("[[module Rate]]\n"),
        &page_info,
        &settings,
    );
    args.current_site_id = Some(1);
    args.current_category_id = Some(5);
    args.current_page_id = Some(10);
    let output = RenderService::render_inner_expanded(args)
        .await
        .expect("cached rate context should render without DB queries");
    assert!(
        output.html_output.body.contains("+69 (nice)"),
        "{}",
        output.html_output.body,
    );

    let (err_state, err_database) = test_state_with_database(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([sea_orm::DbErr::Custom("rating boom".to_owned())])
            .into_connection(),
    )
    .await;
    let err_transaction = err_database.begin().await.expect("mock transaction");
    let err_ctx = ServiceContext::new(&err_state, &err_transaction);
    let mut err_args = render_args(
        &err_ctx,
        expanded_wikitext("[[module Rate]]\n"),
        &page_info,
        &settings,
    );
    err_args.current_site_id = Some(1);
    err_args.current_category_id = Some(5);
    err_args.current_page_id = Some(10);
    let result = RenderService::render_inner_expanded(err_args).await;
    assert!(result.is_err(), "DB error should propagate cleanly");
}

#[tokio::test]
async fn load_rate_module_context_queries_score_and_votes_on_cache_miss() {
    let vote_row = BTreeMap::from([("votes", Value::from(9_i64))]);
    let page_row = BTreeMap::from([
        ("page_id", Value::from(10_i64)),
        ("created_at", Value::from(OffsetDateTime::UNIX_EPOCH)),
        ("from_wikidot", Value::from(false)),
        ("site_id", Value::from(1_i64)),
        ("page_category_id", Value::from(5_i64)),
        ("slug", Value::from("db-rate")),
        ("theme_kind", Value::from("inherit")),
        ("rating_disabled", Value::from(false)),
        ("source_restricted", Value::from(false)),
        ("history_restricted", Value::from(false)),
        ("visibility_policy", PageVisibilityPolicy::Default.into()),
        ("history_import_mode", Value::from("none")),
    ]);
    let score_row = BTreeMap::from([
        ("sum", Value::from(Some(126_i64))),
        ("count", Value::from(3_i64)),
    ]);
    let (state, database) = test_state_with_database(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page_row]])
            .append_query_results([[score_row]])
            .append_query_results([[vote_row]])
            .into_connection(),
    )
    .await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);
    ctx.cache_site_by_id(1, &wikidot_site("scp-wiki", None));
    let mut category = sample_category("_default");
    category.rating_type = Some("stars".to_owned());
    ctx.cache_category_by_id(1, 5, &category);

    let page_info = fallback_test_page_info("db-rate", "DB Rate");
    let loaded = RenderService::load_rate_module_context(
        &ctx,
        Some(1),
        Some(5),
        Some(10),
        false,
        &page_info,
    )
    .await
    .expect("DB fallback should load score and votes");
    assert_eq!(
        loaded.rating_type,
        crate::services::settings::PageRatingType::Stars
    );
    assert_eq!(loaded.score, ftml::data::ScoreValue::Float(42.0));
    assert_eq!(loaded.rating_votes, Some(9));

    let (score_err_state, score_err_db) = test_state_with_database(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([sea_orm::DbErr::Custom("score boom".to_owned())])
            .into_connection(),
    )
    .await;
    let score_err_tx = score_err_db.begin().await.expect("mock transaction");
    let score_err_ctx = ServiceContext::new(&score_err_state, &score_err_tx);
    assert!(
        RenderService::load_rate_module_context(
            &score_err_ctx,
            None,
            None,
            Some(10),
            false,
            &page_info,
        )
        .await
        .is_err()
    );

    let cache = Arc::new(RenderAheadCache::default());
    cache
        .inputs
        .set(Some(
            crate::services::page_revision::RenderAheadInputs::for_rate_test(
                std::collections::HashMap::from([(
                    10,
                    ftml::data::ScoreValue::Integer(7),
                )]),
                BTreeMap::new(),
            ),
        ))
        .expect("fresh cache accepts test inputs");
    let (vote_err_state, vote_err_db) = test_state_with_database(
        MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([sea_orm::DbErr::Custom("vote boom".to_owned())])
            .into_connection(),
    )
    .await;
    let vote_err_tx = vote_err_db.begin().await.expect("mock transaction");
    let vote_err_ctx =
        ServiceContext::new(&vote_err_state, &vote_err_tx).with_render_ahead_cache(cache);
    assert!(
        RenderService::load_rate_module_context(
            &vote_err_ctx,
            None,
            None,
            Some(10),
            false,
            &page_info,
        )
        .await
        .is_err()
    );
}
