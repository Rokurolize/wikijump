/*
 * services/render/interwiki.rs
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

use std::sync::LazyLock;

use ftml::settings::WikitextSettings;
use regex::Regex;
use wikidot_normalize::normalize;

use super::compat::CompatHtmlFragments;
use super::literal_regions::LiteralRegionIndex;
use super::module_arguments::{module_arguments_are_complete, wikidot_module_arguments};
use super::service::{
    RenderService, escape_list_pages_html_attr, escape_list_pages_html_text,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::relation::{PageTranslationEntry, PageTranslationGroup};
use crate::services::{PageService, RelationService, ServiceContext};
use crate::types::Reference;

pub(super) static INTERWIKI_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^(?P<module>\[\[module[\t ]+Interwiki(?P<head>(?:[\t ]+[^\]\r\n]*)?)\]\])[\t ]*\r?$",
    )
    .expect("Interwiki module expression is valid")
});

#[derive(Debug, PartialEq, Eq)]
pub struct InterwikiArguments<'a> {
    pub heading: Option<&'a str>,
    pub lang: Option<&'a str>,
    pub pagename: Option<&'a str>,
    pub show_original: bool,
}

fn interwiki_argument<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    wikidot_module_arguments(head)?
        .into_iter()
        .rev()
        .find(|argument| argument.key.eq_ignore_ascii_case(name))
        .map(|argument| argument.value)
}

pub fn parse_interwiki_arguments(head: &str) -> Option<InterwikiArguments<'_>> {
    if !module_arguments_are_complete(head) {
        return None;
    }

    let show_original = match interwiki_argument(head, "show_original")
        .or_else(|| interwiki_argument(head, "showOriginal"))
    {
        Some(raw) if raw.eq_ignore_ascii_case("false") || raw == "0" => false,
        Some(raw) if raw.eq_ignore_ascii_case("true") || raw == "1" => true,
        Some(_) => return None,
        None => true,
    };

    Some(InterwikiArguments {
        heading: interwiki_argument(head, "heading"),
        lang: interwiki_argument(head, "lang"),
        pagename: interwiki_argument(head, "pagename"),
        show_original,
    })
}

pub fn default_interwiki_heading(lang: Option<&str>) -> &'static str {
    match lang.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("ja" | "ja-jp" | "jp") => "他言語版",
        Some("zh" | "zh-cn" | "cn") => "其他语言",
        Some("zh-tw" | "zh-tr" | "zh-hant") => "其他語言",
        Some("fr" | "fr-fr") => "Dans d’autres langues",
        Some("de" | "de-de") => "In anderen Sprachen",
        Some("ko" | "ko-kr") => "다른 언어",
        Some("ru" | "ru-ru") => "На других языках",
        Some("es" | "es-es") => "En otros idiomas",
        Some("it" | "it-it") => "In altre lingue",
        Some("pl" | "pl-pl") => "W innych językach",
        Some("pt" | "pt-br" | "ptbr") => "Em outros idiomas",
        Some("cs" | "cs-cz") => "V jiných jazycích",
        Some("th" | "th-th") => "ภาษาอื่น",
        Some("uk" | "uk-ua" | "ua") => "Іншими мовами",
        Some("vi" | "vi-vn" | "vn") => "Ngôn ngữ",
        Some("int") => "Languages",
        _ => "In other languages",
    }
}

pub fn interwiki_language_label(entry: &PageTranslationEntry) -> String {
    match entry.language.as_str() {
        "en" | "en-us" | "en-gb" => String::from("English"),
        "ja" | "ja-jp" | "jp" => String::from("日本語"),
        "zh" | "zh-cn" | "cn" => String::from("中文"),
        "zh-tw" | "zh-tr" | "zh-hant" => String::from("繁體中文"),
        "fr" | "fr-fr" => String::from("Français"),
        "de" | "de-de" => String::from("Deutsch"),
        "ko" | "ko-kr" => String::from("한국어"),
        "ru" | "ru-ru" => String::from("Русский"),
        "es" | "es-es" => String::from("Español"),
        "it" | "it-it" => String::from("Italiano"),
        "pl" | "pl-pl" => String::from("Polski"),
        "pt" | "pt-br" | "ptbr" => String::from("Português"),
        "cs" | "cs-cz" => String::from("Český"),
        "th" | "th-th" => String::from("ภาษาไทย"),
        "uk" | "uk-ua" | "ua" => String::from("Українська"),
        "vi" | "vi-vn" | "vn" => String::from("Tiếng Việt"),
        "int" => String::from("International"),
        _ if !entry.site_name.trim().is_empty() => entry.site_name.clone(),
        _ => entry.language.clone(),
    }
}

pub fn render_native_interwiki_html(
    group: &PageTranslationGroup,
    heading: Option<&str>,
    lang: Option<&str>,
    show_original: bool,
) -> String {
    let peers = group.peer_entries();
    if peers.is_empty() {
        return String::from(
            "<div class=\"interwiki-module side-block\" data-native-interwiki=\"true\" data-link-count=\"0\" style=\"display: none\"></div>",
        );
    }

    let resolved_heading = heading
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| default_interwiki_heading(lang));

    let mut html = format!(
        "<div class=\"interwiki-module side-block\" data-native-interwiki=\"true\" data-link-count=\"{}\"><div class=\"heading\"><p>{}</p></div>",
        peers.len(),
        escape_list_pages_html_text(resolved_heading),
    );

    for entry in peers {
        let label = interwiki_language_label(entry);
        let is_original = show_original && entry.is_original;
        let item_class = if is_original {
            "menu-item original"
        } else {
            "menu-item"
        };
        let original_attr = if is_original { "true" } else { "false" };
        html.push_str(&format!(
            "<div class=\"{item_class}\" data-site-slug=\"{}\" data-language=\"{}\" data-original=\"{original_attr}\"><a href=\"{}\" hreflang=\"{}\">{}</a></div>",
            escape_list_pages_html_attr(&entry.site_slug),
            escape_list_pages_html_attr(&entry.language),
            escape_list_pages_html_attr(&entry.url),
            escape_list_pages_html_attr(&entry.language),
            escape_list_pages_html_text(&label),
        ));
    }

    html.push_str("</div>");
    html
}

fn remove_interwiki_module_invocations(wikitext: String) -> String {
    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(&wikitext);
    let mut out = String::with_capacity(wikitext.len());
    let mut last = 0;
    for captures in INTERWIKI_MODULE_REGEX.captures_iter(&wikitext) {
        let full = captures.get(0).expect("full match exists");
        if literal_regions.contains(full.start()) {
            continue;
        }
        out.push_str(&wikitext[last..full.start()]);
        last = full.end();
    }
    out.push_str(&wikitext[last..]);
    out
}

impl RenderService {
    pub(super) async fn expand_interwiki_modules(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        settings: &WikitextSettings,
        current_site_id: Option<i64>,
        current_page_id: Option<i64>,
        page_preview: bool,
        compat_html: &mut CompatHtmlFragments,
    ) -> Result<String> {
        if !settings.enable_page_syntax || !INTERWIKI_MODULE_REGEX.is_match(&wikitext) {
            return Ok(wikitext);
        }
        if page_preview {
            return Ok(remove_interwiki_module_invocations(wikitext));
        }
        let Some(site_id) = current_site_id else {
            return Ok(wikitext);
        };

        let literal_regions =
            LiteralRegionIndex::new_wikidot_module_recognition(&wikitext);
        let mut out = String::with_capacity(wikitext.len());
        let mut last = 0;
        let mut changed = false;

        for captures in INTERWIKI_MODULE_REGEX.captures_iter(&wikitext) {
            let full = captures.get(0).expect("full match exists");
            if literal_regions.contains(full.start()) {
                continue;
            }
            let head = captures.name("head").map_or("", |m| m.as_str());
            let Some(arguments) = parse_interwiki_arguments(head) else {
                continue;
            };

            let target_page_id = if let Some(raw_slug) = arguments.pagename {
                let mut normalized = raw_slug.trim().to_owned();
                normalize(&mut normalized);
                if normalized.is_empty() {
                    current_page_id
                } else {
                    PageService::get_optional(
                        ctx,
                        site_id,
                        Reference::from(normalized.as_str()),
                    )
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to resolve Interwiki module pagename",
                            ErrorType::Render,
                        )
                    })?
                    .map(|page| page.page_id)
                }
            } else {
                current_page_id
            };

            let group = match target_page_id {
                Some(page_id) => {
                    RelationService::get_page_translations_by_id(ctx, page_id)
                        .await
                        .or_raise(|| {
                            Error::new(
                                "failed to load cross-wiki page translations for Interwiki module",
                                ErrorType::Render,
                            )
                        })?
                }
                None => PageTranslationGroup::empty(0),
            };

            let html = render_native_interwiki_html(
                &group,
                arguments.heading,
                arguments.lang,
                arguments.show_original,
            );
            let token = compat_html.push_block_html(html);
            out.push_str(&wikitext[last..full.start()]);
            out.push_str(&token);
            last = full.end();
            changed = true;
        }

        if !changed {
            return Ok(wikitext);
        }
        out.push_str(&wikitext[last..]);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        INTERWIKI_MODULE_REGEX, InterwikiArguments, default_interwiki_heading,
        parse_interwiki_arguments, render_native_interwiki_html,
    };
    use crate::services::relation::{
        PageTranslationEntry, PageTranslationGroup, build_cross_wiki_page_url,
    };

    fn entry(
        page_id: i64,
        site_slug: &str,
        language: &str,
        page_slug: &str,
        is_original: bool,
    ) -> PageTranslationEntry {
        PageTranslationEntry {
            page_id,
            site_id: page_id,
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
    fn parses_interwiki_module_regex_and_arguments() {
        assert!(INTERWIKI_MODULE_REGEX.is_match("[[module Interwiki]]"));
        assert!(INTERWIKI_MODULE_REGEX.is_match(
            "[[module Interwiki lang=\"ja\" heading=\"翻訳\" show_original=\"false\"]]"
        ));
        assert!(!INTERWIKI_MODULE_REGEX.is_match("inline [[module Interwiki]]"));

        assert_eq!(
            parse_interwiki_arguments(
                " lang=\"ja\" heading=\"翻訳\" pagename=\"scp-173\" show_original=\"false\""
            ),
            Some(InterwikiArguments {
                heading: Some("翻訳"),
                lang: Some("ja"),
                pagename: Some("scp-173"),
                show_original: false,
            })
        );
        assert_eq!(
            parse_interwiki_arguments(""),
            Some(InterwikiArguments {
                heading: None,
                lang: None,
                pagename: None,
                show_original: true,
            })
        );
        assert_eq!(parse_interwiki_arguments(" show_original=\"maybe\""), None);
    }

    #[test]
    fn renders_native_interwiki_links_and_empty_state() {
        let empty_html = render_native_interwiki_html(
            &PageTranslationGroup::empty(1),
            None,
            None,
            true,
        );
        assert!(empty_html.contains("data-link-count=\"0\""));
        assert!(empty_html.contains("display: none"));

        let group = PageTranslationGroup {
            queried_page_id: 2,
            original: Some(entry(1, "scp-wiki", "en", "scp-173", true)),
            translations: vec![
                entry(2, "scp-jp", "ja", "scp-173", false),
                entry(3, "scp-fr", "fr", "scp-173", false),
            ],
        };
        let html = render_native_interwiki_html(&group, None, Some("ja"), true);
        assert!(html.contains(default_interwiki_heading(Some("ja"))));
        assert!(html.contains("data-link-count=\"2\""));
        assert!(html.contains("class=\"menu-item original\""));
        assert!(html.contains(">English</a>"));
        assert!(html.contains(">Français</a>"));
        assert!(!html.contains("scp-jp.wikijump.com"));
    }
}
