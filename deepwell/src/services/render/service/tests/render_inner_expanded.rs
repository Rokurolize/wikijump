use super::super::pipeline::RenderInnerExpandedArgs;
use super::*;
use crate::locales::Localizations;
use crate::middleware::RpcTokenDigest;
use crate::runtime::{ServerState, ServerStateInner, ServerStateParts};
use crate::services::ServiceContext;
use crate::services::blob::MimeAnalyzer;
use crate::services::email::EmailMailer;
use crate::services::render::IncludeMode;
use crate::services::render::service::{
    RenderExpansionOptions, SharedExpandedIncludeCache,
};
use redis::RedisConnectionInfo;
use redis::aio::MultiplexedConnection;
use rsmq_async::Rsmq;
use s3::Region;
use s3::bucket::Bucket;
use s3::creds::Credentials;
use sea_orm::{DatabaseConnection, DbBackend, MockDatabase, TransactionTrait};
use std::sync::Arc;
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
    let config = Config::integration_testing();
    let database = MockDatabase::new(DbBackend::Postgres).into_connection();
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
    let state = Arc::new(ServerStateInner::new(ServerStateParts {
        rpc_token_digest: RpcTokenDigest::parse(&"0".repeat(64)).expect("token digest"),
        database: database.clone(),
        redis,
        rsmq,
        localizations,
        mime_analyzer: MimeAnalyzer::spawn(),
        s3_files_bucket: make_bucket("test-files"),
        s3_tblocks_bucket: make_bucket("test-tblocks"),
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
    })
    .await
    .expect("render_inner_expanded");

    assert_eq!(output.html_output.body, EXPECTED_BODY);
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
async fn render_inner_expanded_oversized_page_uses_the_compatibility_fallback() {
    let (state, database) = test_state().await;
    let transaction = database.begin().await.expect("mock transaction");
    let ctx = ServiceContext::new(&state, &transaction);

    let mut source = String::from("[[html]]\n<b>fallback raw block</b>\n[[/html]]\n\n");
    let filler = "The quick brown fox jumps over the lazy dog.\n\n";
    while source.len() < 5_600_000 {
        source.push_str(filler);
    }
    let page_info = fallback_test_page_info("oversized-page", "Oversized Page");
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let output = RenderService::render_inner_expanded(render_args(
        &ctx,
        expanded_wikitext(&source),
        &page_info,
        &settings,
    ))
    .await
    .expect("render_inner_expanded");

    assert!(output.html_output.body.contains("wikidot-compat-fallback"));
    assert!(output.html_output.body.contains("html-block-iframe"));
    assert!(output.html_output.body.contains("quick brown fox"));
    assert!(!output.html_output.body.contains("[[html]]"));
}

pub(super) fn expansion_options() -> RenderExpansionOptions<'static> {
    RenderExpansionOptions {
        current_site_id: None,
        current_category_id: None,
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
