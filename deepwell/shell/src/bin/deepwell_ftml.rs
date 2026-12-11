/*
 * bin/deepwell_ftml.rs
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

//! Standalone FTML CLI binary (`deepwell-ftml`, WJ-545).
//!
//! Provides direct command-line access to FTML HTML/Markdown/whitespace
//! rendering, source-mapped HTML output, warning diagnostics, Unicode
//! identifier tokenization, forum HTML reverse rendering, standard CSS, and
//! JSON Schema export.

use clap::{Arg, ArgAction, Command};
use deepwell_core::services::render::{
    MarkdownFlavor, MarkdownRenderOptions, ReverseRenderOptions, SourceMapOptions,
    collect_parse_warnings, ftml_json_schema_string, ftml_standard_css,
    render_html_with_source_map, render_whitespace, render_wikitext_to_markdown,
    reverse_render_forum_html, tokenize_with_unicode_identifiers,
};
use ftml::data::{PageInfo, ScoreValue};
use ftml::layout::Layout;
use ftml::render::Render;
use ftml::render::html::HtmlRender;
use ftml::settings::{WikitextMode, WikitextSettings};
use std::borrow::Cow;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::ExitCode;

fn default_page_info() -> PageInfo<'static> {
    PageInfo {
        page: Cow::Borrowed("cli"),
        category: None,
        site: Cow::Borrowed("default"),
        title: Cow::Borrowed("CLI"),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    }
}

fn read_input(path: Option<&str>) -> io::Result<String> {
    if let Some(path) = path {
        return fs::read_to_string(Path::new(path));
    }
    let mut buf = String::new();
    io::stdin().read_to_string(&mut buf)?;
    Ok(buf)
}

fn parse_layout(raw: &str) -> Layout {
    if raw.eq_ignore_ascii_case("wikidot") {
        Layout::Wikidot
    } else {
        Layout::Wikijump
    }
}

fn parse_flavor(raw: &str) -> MarkdownFlavor {
    if raw.eq_ignore_ascii_case("github") {
        MarkdownFlavor::GitHub
    } else if raw.eq_ignore_ascii_case("discord") {
        MarkdownFlavor::Discord
    } else {
        MarkdownFlavor::CommonMark
    }
}

fn build_cli() -> Command {
    Command::new("deepwell-ftml")
        .about("Wikijump FTML CLI utility")
        .subcommand_required(true)
        .arg(
            Arg::new("input")
                .short('i')
                .long("input")
                .global(true)
                .help("Input file path (reads stdin when omitted)"),
        )
        .subcommand(
            Command::new("render-html")
                .about("Render wikitext to HTML")
                .arg(Arg::new("layout").long("layout").default_value("wikijump"))
                .arg(
                    Arg::new("source-map")
                        .long("source-map")
                        .action(ArgAction::SetTrue),
                )
                .arg(Arg::new("utf16").long("utf16").action(ArgAction::SetTrue)),
        )
        .subcommand(
            Command::new("render-markdown")
                .about("Render wikitext to Markdown")
                .arg(
                    Arg::new("flavor")
                        .long("flavor")
                        .default_value("commonmark"),
                )
                .arg(Arg::new("base-url").long("base-url")),
        )
        .subcommand(
            Command::new("render-whitespace")
                .about("Render wikitext to position-preserving whitespace"),
        )
        .subcommand(
            Command::new("parse-warnings")
                .about("Emit JSON parse warnings for wikitext")
                .arg(Arg::new("layout").long("layout").default_value("wikijump")),
        )
        .subcommand(
            Command::new("tokenize-unicode")
                .about("Tokenize wikitext with Unicode-letter identifiers (JSON)"),
        )
        .subcommand(
            Command::new("reverse-render")
                .about("Reverse-render Wikidot forum HTML back into wikitext")
                .arg(Arg::new("strict").long("strict").action(ArgAction::SetTrue)),
        )
        .subcommand(Command::new("standard-css").about("Print standard FTML wj-* CSS"))
        .subcommand(
            Command::new("json-schema").about("Print FTML Draft 2020-12 JSON Schema"),
        )
}

fn main() -> ExitCode {
    let matches = build_cli().get_matches();
    let input_path = matches.get_one::<String>("input").map(String::as_str);
    let page_info = default_page_info();

    match matches.subcommand() {
        Some(("standard-css", _)) => {
            print!("{}", ftml_standard_css());
            ExitCode::SUCCESS
        }
        Some(("json-schema", _)) => {
            println!("{}", ftml_json_schema_string());
            ExitCode::SUCCESS
        }
        Some(("render-html", sub)) => {
            let Ok(wikitext) = read_input(input_path) else {
                eprintln!("failed to read input");
                return ExitCode::FAILURE;
            };
            let layout = parse_layout(
                sub.get_one::<String>("layout")
                    .map_or("wikijump", String::as_str),
            );
            let source_map = sub.get_flag("source-map");
            let utf16 = sub.get_flag("utf16");
            let settings = WikitextSettings::from_mode(WikitextMode::Page, layout);
            if source_map {
                let html = render_html_with_source_map(
                    &wikitext,
                    &page_info,
                    &settings,
                    SourceMapOptions {
                        enable_utf16_columns: utf16,
                    },
                );
                println!("{html}");
            } else {
                let tokens = ftml::tokenize(&wikitext);
                let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
                let rendered = HtmlRender.render(&tree, &page_info, &settings);
                println!("{}", rendered.body);
            }
            ExitCode::SUCCESS
        }
        Some(("render-markdown", sub)) => {
            let Ok(wikitext) = read_input(input_path) else {
                eprintln!("failed to read input");
                return ExitCode::FAILURE;
            };
            let flavor = parse_flavor(
                sub.get_one::<String>("flavor")
                    .map_or("commonmark", String::as_str),
            );
            let settings =
                WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
            let mut options = MarkdownRenderOptions::new(flavor);
            if let Some(url) = sub.get_one::<String>("base-url") {
                options = options.with_base_url(url.clone());
            }
            println!(
                "{}",
                render_wikitext_to_markdown(&wikitext, &page_info, &settings, &options)
            );
            ExitCode::SUCCESS
        }
        Some(("render-whitespace", _)) => {
            let Ok(wikitext) = read_input(input_path) else {
                eprintln!("failed to read input");
                return ExitCode::FAILURE;
            };
            print!("{}", render_whitespace(&wikitext));
            ExitCode::SUCCESS
        }
        Some(("parse-warnings", sub)) => {
            let Ok(wikitext) = read_input(input_path) else {
                eprintln!("failed to read input");
                return ExitCode::FAILURE;
            };
            let layout = parse_layout(
                sub.get_one::<String>("layout")
                    .map_or("wikijump", String::as_str),
            );
            let settings = WikitextSettings::from_mode(WikitextMode::Page, layout);
            let tokens = ftml::tokenize(&wikitext);
            let (_, errors) = ftml::parse(&tokens, &page_info, &settings).into();
            let warnings = collect_parse_warnings(&wikitext, &errors);
            println!(
                "{}",
                serde_json::to_string_pretty(&warnings).unwrap_or_else(|_| "[]".into())
            );
            ExitCode::SUCCESS
        }
        Some(("tokenize-unicode", _)) => {
            let Ok(wikitext) = read_input(input_path) else {
                eprintln!("failed to read input");
                return ExitCode::FAILURE;
            };
            let tokens = tokenize_with_unicode_identifiers(&wikitext);
            println!(
                "{}",
                serde_json::to_string_pretty(&tokens).unwrap_or_else(|_| "[]".into())
            );
            ExitCode::SUCCESS
        }
        Some(("reverse-render", sub)) => {
            let Ok(html) = read_input(input_path) else {
                eprintln!("failed to read input");
                return ExitCode::FAILURE;
            };
            let strict = sub.get_flag("strict");
            match reverse_render_forum_html(&html, ReverseRenderOptions { strict }) {
                Ok(wikitext) => {
                    println!("{wikitext}");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{err}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => ExitCode::FAILURE,
    }
}
