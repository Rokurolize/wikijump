/*
 * services/view/redirect.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::options::PageOptions;
use crate::utils::trim_default;
use ftml::data::{PageInfo, PageRef, ScoreValue};
use ftml::layout::Layout;
use ftml::parsing::Token;
use ftml::settings::{WikitextMode, WikitextSettings};
use ftml::tree::{Element, Module};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

const MAX_REDIRECT_DESTINATION_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RedirectPolicy {
    #[default]
    AllowAll,
    DisableAll,
    RestrictOffsite,
    RestrictAll,
}

impl RedirectPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AllowAll => "allow_all",
            Self::DisableAll => "disable_all",
            Self::RestrictOffsite => "restrict_offsite",
            Self::RestrictAll => "restrict_all",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "disable_all" => Self::DisableAll,
            "restrict_offsite" => Self::RestrictOffsite,
            "restrict_all" => Self::RestrictAll,
            _ => Self::AllowAll,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryRedirectPolicy {
    pub policy: RedirectPolicy,
    pub redirect_allowed_role_ids: Vec<i64>,
    pub offsite_redirect_allowed_role_ids: Vec<i64>,
    pub require_redirect_confirmation: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedirectModuleInfo {
    pub destination: String,
    pub location: String,
    pub same_page: bool,
    pub is_offsite: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedirectPolicyDecision {
    Allowed,
    ConfirmationRequired {
        destination: String,
        is_offsite: bool,
    },
    Denied {
        reason: String,
        is_offsite: bool,
    },
}

pub fn is_offsite_redirect_location(location: &str, site_domains: &[String]) -> bool {
    let lower = location.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return false;
    }
    let Some(host_lower) = reqwest::Url::parse(location)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
    else {
        return true;
    };
    !site_domains.iter().any(|domain| {
        domain
            .trim()
            .trim_start_matches("http://")
            .trim_start_matches("https://")
            .trim_end_matches('/')
            .eq_ignore_ascii_case(&host_lower)
    })
}

pub fn inspect_redirect_module(
    source: &str,
    current_slug: &str,
    site_domains: &[String],
) -> Option<RedirectModuleInfo> {
    let module = wikidot_redirect_module(source, current_slug)?;
    let is_offsite = is_offsite_redirect_location(&module.location, site_domains);
    Some(RedirectModuleInfo {
        destination: module.destination,
        location: module.location,
        same_page: module.same_page,
        is_offsite,
    })
}

pub fn evaluate_redirect_policy(
    info: Option<&RedirectModuleInfo>,
    policy: &CategoryRedirectPolicy,
    actor_role_ids: &[i64],
    actor_is_admin: bool,
    confirm_redirect: bool,
) -> RedirectPolicyDecision {
    let Some(info) = info else {
        return RedirectPolicyDecision::Allowed;
    };

    let has_any_role = |allowed: &[i64]| {
        actor_is_admin
            || actor_role_ids
                .iter()
                .any(|role_id| allowed.contains(role_id))
    };

    match policy.policy {
        RedirectPolicy::AllowAll => {}
        RedirectPolicy::DisableAll => {
            return RedirectPolicyDecision::Denied {
                reason: String::from("Redirect modules are disabled in this category."),
                is_offsite: info.is_offsite,
            };
        }
        RedirectPolicy::RestrictOffsite => {
            if info.is_offsite && !has_any_role(&policy.offsite_redirect_allowed_role_ids)
            {
                return RedirectPolicyDecision::Denied {
                    reason: String::from(
                        "Off-site redirects are restricted to permitted roles in this category.",
                    ),
                    is_offsite: true,
                };
            }
        }
        RedirectPolicy::RestrictAll => {
            if !has_any_role(&policy.redirect_allowed_role_ids) {
                return RedirectPolicyDecision::Denied {
                    reason: String::from(
                        "Redirect modules are restricted to permitted roles in this category.",
                    ),
                    is_offsite: info.is_offsite,
                };
            }
            if info.is_offsite
                && !policy.offsite_redirect_allowed_role_ids.is_empty()
                && !has_any_role(&policy.offsite_redirect_allowed_role_ids)
            {
                return RedirectPolicyDecision::Denied {
                    reason: String::from(
                        "Off-site redirects are restricted to permitted roles in this category.",
                    ),
                    is_offsite: true,
                };
            }
        }
    }

    let role_limited_syntax = matches!(policy.policy, RedirectPolicy::RestrictAll)
        || (policy.policy == RedirectPolicy::RestrictOffsite && info.is_offsite);

    if (policy.require_redirect_confirmation || role_limited_syntax) && !confirm_redirect
    {
        return RedirectPolicyDecision::ConfirmationRequired {
            destination: info.destination.clone(),
            is_offsite: info.is_offsite,
        };
    }

    RedirectPolicyDecision::Allowed
}

pub fn wikidot_redirect_restricted_body_html(
    source: &str,
    current_slug: &str,
    compiled_body_html: String,
    reason: &str,
) -> String {
    let Some(module) = wikidot_redirect_module(source, current_slug) else {
        return compiled_body_html;
    };
    let escaped_module_source = escape_wikidot_html_text(&module.module_source);
    let paragraph = format!("<p>{escaped_module_source}</p>");
    let notice = format!(
        "<div class=\"error-block\">\n\t{}\n</div>",
        escape_wikidot_html_text(reason),
    );
    if compiled_body_html.contains(&paragraph) {
        compiled_body_html.replacen(&paragraph, &notice, 1)
    } else if compiled_body_html.contains(&escaped_module_source) {
        compiled_body_html.replacen(&escaped_module_source, &notice, 1)
    } else if compiled_body_html.trim().is_empty() {
        notice
    } else {
        format!("{notice}\n{compiled_body_html}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WikidotRedirectModule {
    destination: String,
    module_source: String,
    location: String,
    same_page: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RedirectLocation {
    location: String,
    same_page: bool,
}

pub(crate) fn wikidot_redirect_location(
    source: &str,
    current_slug: &str,
    no_redirect: bool,
) -> Option<String> {
    if no_redirect {
        return None;
    }

    wikidot_redirect_module(source, current_slug)
        .filter(|module| !module.same_page)
        .map(|module| module.location)
}

pub(super) fn wikidot_redirect_location_for_options(
    source: &str,
    current_slug: &str,
    options: &PageOptions,
) -> Option<String> {
    // `/norender/true` is 200. The noredirect error-block stays on `no_redirect`.
    wikidot_redirect_location(
        source,
        current_slug,
        options.no_redirect || options.no_render,
    )
}

pub(crate) fn wikidot_redirect_module_active(source: &str, current_slug: &str) -> bool {
    wikidot_redirect_module(source, current_slug).is_some_and(|module| !module.same_page)
}

/// Same-page destinations are recognized so the preserved module can render the
/// noredirect error-block, but they never produce a navigation target.
pub(super) fn wikidot_redirect_same_page_module(
    source: &str,
    current_slug: &str,
) -> bool {
    wikidot_redirect_module(source, current_slug).is_some_and(|module| module.same_page)
}

pub(crate) fn wikidot_redirect_module_allowed(layout: Layout) -> bool {
    layout == Layout::Wikidot
}

pub(crate) fn wikidot_redirect_connection_page_ref(
    source: &str,
    current_slug: &str,
) -> Option<PageRef> {
    let module = wikidot_redirect_module(source, current_slug)?;
    if module.same_page {
        return None;
    }

    redirect_connection_page_slug(&module.location).map(PageRef::page_only)
}

fn redirect_connection_page_slug(location: &str) -> Option<String> {
    if !location.starts_with('/') || location.starts_with("//") {
        return None;
    }

    let path_end = location.find(['?', '#']).unwrap_or(location.len());
    let local_path = location[..path_end].strip_prefix('/')?;
    let page_part = local_path
        .split('/')
        .next()
        .filter(|part| !part.is_empty())?;
    let mut normalized = page_part.to_owned();
    wikidot_normalize::normalize(&mut normalized);
    let normalized = trim_default(&normalized);
    (!normalized.is_empty()).then(|| normalized.to_owned())
}

pub(super) fn wikidot_redirect_notice_body_html(
    source: &str,
    current_slug: &str,
    compiled_body_html: String,
) -> String {
    let Some(module) = wikidot_redirect_module(source, current_slug) else {
        return compiled_body_html;
    };

    replace_preserved_redirect_module_html(&compiled_body_html, &module)
}

fn wikidot_redirect_module(
    source: &str,
    current_slug: &str,
) -> Option<WikidotRedirectModule> {
    if !contains_redirect_word(source) {
        return None;
    }

    let page_info = PageInfo {
        page: Cow::Borrowed(current_slug),
        category: None,
        site: Cow::Borrowed(""),
        title: Cow::Borrowed(""),
        alt_title: None,
        score: ScoreValue::Integer(0),
        tags: Vec::new(),
        language: Cow::Borrowed("en"),
    };
    let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
    let tokenization = ftml::tokenize(source);
    let (tree, _errors) = ftml::parse(&tokenization, &page_info, &settings).into();

    let mut destinations = Vec::new();
    collect_redirect_destinations(&tree.elements, &mut destinations);
    for footnotes in &tree.footnotes {
        collect_redirect_destinations(footnotes, &mut destinations);
    }
    if destinations.len() != 1 {
        return None;
    }
    let destination = destinations.pop().flatten()?;
    let resolved = redirect_location(&destination, current_slug)?;
    Some(WikidotRedirectModule {
        module_source: redirect_module_source(source, &tokenization, &destination),
        destination,
        location: resolved.location,
        same_page: resolved.same_page,
    })
}

fn contains_redirect_word(source: &str) -> bool {
    source
        .as_bytes()
        .windows(8)
        .any(|window| window.eq_ignore_ascii_case(b"redirect"))
}

fn collect_redirect_destinations(
    elements: &[Element<'_>],
    destinations: &mut Vec<Option<String>>,
) {
    for element in elements {
        match element {
            Element::Module(module) => {
                if let Module::Redirect { destination } = module.as_ref() {
                    destinations
                        .push(destination.as_ref().map(|value| value.to_string()));
                }
            }
            Element::Container(container) => {
                collect_redirect_destinations(container.elements(), destinations);
            }
            Element::Anchor { elements, .. } => {
                collect_redirect_destinations(elements, destinations);
            }
            Element::Color(color) => {
                collect_redirect_destinations(&color.elements, destinations);
            }
            Element::Collapsible(collapsible) => {
                collect_redirect_destinations(&collapsible.elements, destinations);
                collect_redirect_destinations(
                    &collapsible.wikidot_block_open_elements,
                    destinations,
                );
            }
            Element::WikidotBlockFrame(frame) => {
                collect_redirect_destinations(&frame.children, destinations);
            }
            Element::TabView(tabs) => {
                for tab in tabs {
                    collect_redirect_destinations(tab.elements(), destinations);
                }
            }
            Element::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_redirect_destinations(&cell.elements, destinations);
                    }
                }
            }
            Element::List { items, .. } => {
                for item in items.iter() {
                    match item {
                        ftml::tree::ListItem::Elements { elements, .. } => {
                            collect_redirect_destinations(elements, destinations);
                        }
                        ftml::tree::ListItem::SubList { element } => {
                            collect_redirect_destinations(
                                std::slice::from_ref(element.as_ref()),
                                destinations,
                            );
                        }
                    }
                }
            }
            Element::DefinitionList(items) => {
                for item in items {
                    collect_redirect_destinations(&item.key_elements, destinations);
                    collect_redirect_destinations(&item.value_elements, destinations);
                }
            }
            _ => {}
        }
    }
}

// The compiled body preserves the authored module text, so the notice
// replacement needs that exact source span; FTML tokens carry it.
fn redirect_module_source(
    source: &str,
    tokenization: &ftml::Tokenization<'_>,
    destination: &str,
) -> String {
    let tokens = tokenization.tokens();
    let mut fallback = None;

    for index in 0..tokens.len() {
        let is_redirect_module = tokens[index].token == Token::LeftBlock
            && tokens.get(index + 1).is_some_and(|token| {
                token.token == Token::Identifier
                    && token.slice_in(source).eq_ignore_ascii_case("module")
            })
            && tokens
                .get(index + 2)
                .is_some_and(|token| token.token == Token::Whitespace)
            && tokens.get(index + 3).is_some_and(|token| {
                token.token == Token::Identifier
                    && token.slice_in(source).eq_ignore_ascii_case("redirect")
            });
        if !is_redirect_module {
            continue;
        }

        let Some(end) = tokens[index + 4..]
            .iter()
            .find(|token| token.token == Token::RightBlock)
        else {
            continue;
        };
        let module_source = &source[tokens[index].span_start()..end.span_end()];
        if module_source.contains(destination) {
            return module_source.to_owned();
        }
        fallback.get_or_insert_with(|| module_source.to_owned());
    }

    fallback
        .unwrap_or_else(|| format!("[[module Redirect destination=\"{destination}\"]]"))
}

fn redirect_location(destination: &str, current_slug: &str) -> Option<RedirectLocation> {
    if destination.is_empty()
        || destination.len() > MAX_REDIRECT_DESTINATION_BYTES
        || destination.trim() != destination
        || destination
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
        || destination.contains('\\')
    {
        return None;
    }

    if destination.starts_with("//") {
        return None;
    }

    if destination
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
        || destination
            .get(..8)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        let parsed = reqwest::Url::parse(destination).ok()?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return None;
        }
        return Some(RedirectLocation {
            location: destination.to_owned(),
            same_page: false,
        });
    }

    if destination.contains("://") {
        return None;
    }

    let path_end = destination.find(['?', '#']).unwrap_or(destination.len());
    let path = &destination[..path_end];
    let local_path = path.strip_prefix('/').unwrap_or(path);
    if local_path.is_empty()
        || local_path == "."
        || local_path == ".."
        || local_path.split('/').any(|segment| segment == "..")
    {
        return None;
    }

    if let Some((scheme, _)) = local_path.split_once(':')
        && matches!(
            scheme.to_ascii_lowercase().as_str(),
            "data" | "file" | "javascript" | "vbscript"
        )
    {
        return None;
    }

    let same_page = local_path.eq_ignore_ascii_case(current_slug);
    Some(RedirectLocation {
        location: if destination.starts_with('/') {
            destination.to_owned()
        } else {
            format!("/{destination}")
        },
        same_page,
    })
}

fn replace_preserved_redirect_module_html(
    compiled_body_html: &str,
    module: &WikidotRedirectModule,
) -> String {
    let escaped_module_source = escape_wikidot_html_text(&module.module_source);
    let paragraph = format!("<p>{escaped_module_source}</p>");
    let notice = wikidot_redirect_notice_html(&module.destination);

    if compiled_body_html.matches(&paragraph).count() == 1 {
        compiled_body_html.replacen(&paragraph, &notice, 1)
    } else if compiled_body_html.matches(&escaped_module_source).count() == 1 {
        compiled_body_html.replacen(&escaped_module_source, &notice, 1)
    } else if compiled_body_html.trim().is_empty() {
        notice
    } else {
        format!("{notice}\n{compiled_body_html}")
    }
}

fn wikidot_redirect_notice_html(destination: &str) -> String {
    format!(
        concat!(
            "<div class=\"error-block\">\n",
            "\tThis is the Redirect module that redirects the browser directly to the ",
            "&quot;{}&quot; page.\n",
            "</div>"
        ),
        escape_wikidot_html_text(destination),
    )
}

pub(crate) fn escape_wikidot_html_text(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());

    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::super::options::PageOptions;
    use super::{
        CategoryRedirectPolicy, RedirectPolicy, RedirectPolicyDecision,
        WikidotRedirectModule, collect_redirect_destinations, escape_wikidot_html_text,
        evaluate_redirect_policy, inspect_redirect_module, is_offsite_redirect_location,
        redirect_module_source, replace_preserved_redirect_module_html,
        wikidot_redirect_connection_page_ref, wikidot_redirect_location,
        wikidot_redirect_location_for_options, wikidot_redirect_module_active,
        wikidot_redirect_notice_body_html, wikidot_redirect_restricted_body_html,
        wikidot_redirect_same_page_module,
    };

    #[test]
    fn collect_redirect_destinations_descends_into_color() {
        use ftml::tree::{ColorElement, Element, Module};
        use std::borrow::Cow;

        let elements = vec![Element::Color(Box::new(ColorElement {
            color: Cow::Borrowed("red"),
            background: false,
            elements: vec![Element::Module(Box::new(Module::Redirect {
                destination: Some(Cow::Borrowed("/scp-173")),
            }))],
            attributes: ftml::tree::AttributeMap::new(),
        }))];
        let mut destinations = Vec::new();
        collect_redirect_destinations(&elements, &mut destinations);
        assert_eq!(destinations, [Some("/scp-173".to_owned())]);
    }

    #[test]
    fn collect_redirect_destinations_descends_into_lists_and_ignores_other_modules() {
        use ftml::tree::{AttributeMap, Element, ListItem, ListType, Module};
        use std::borrow::Cow;

        let make_list = |items| Element::List {
            ltype: ListType::Bullet,
            attributes: AttributeMap::new(),
            items: Box::new(items),
            wikidot_explicit_block: false,
            wikidot_unclosed: false,
            wikidot_marker_head_spawn: false,
        };
        let elements = vec![
            Element::Module(Box::new(Module::Backlinks { page: None })),
            make_list(vec![
                ListItem::Elements {
                    attributes: AttributeMap::new(),
                    elements: Box::new(vec![Element::Module(Box::new(
                        Module::Redirect {
                            destination: Some(Cow::Borrowed("/a")),
                        },
                    ))]),
                },
                ListItem::SubList {
                    element: Box::new(make_list(vec![ListItem::Elements {
                        attributes: AttributeMap::new(),
                        elements: Box::new(vec![Element::Module(Box::new(
                            Module::Redirect {
                                destination: Some(Cow::Borrowed("/b")),
                            },
                        ))]),
                    }])),
                },
            ]),
        ];
        let mut destinations = Vec::new();
        collect_redirect_destinations(&elements, &mut destinations);
        assert_eq!(destinations, [Some("/a".to_owned()), Some("/b".to_owned())]);
    }

    #[test]
    fn redirect_policy_enforces_disable_all_and_offsite_role_restrictions() {
        let offsite_src =
            "[[module Redirect destination=\"https://evil.example.com/phish\"]]";
        let onsite_src =
            "[[module Redirect destination=\"https://scp-wiki.wikidot.com/scp-173\"]]";
        let domains = vec!["scp-wiki.wikidot.com".to_owned()];

        let offsite_info =
            inspect_redirect_module(offsite_src, "test", &domains).unwrap();
        assert!(offsite_info.is_offsite);
        let onsite_info = inspect_redirect_module(onsite_src, "test", &domains).unwrap();
        assert!(!onsite_info.is_offsite);

        let disable_policy = CategoryRedirectPolicy {
            policy: RedirectPolicy::DisableAll,
            ..Default::default()
        };
        assert!(matches!(
            evaluate_redirect_policy(
                Some(&onsite_info),
                &disable_policy,
                &[],
                true,
                true
            ),
            RedirectPolicyDecision::Denied {
                is_offsite: false,
                ..
            }
        ));

        let offsite_policy = CategoryRedirectPolicy {
            policy: RedirectPolicy::RestrictOffsite,
            offsite_redirect_allowed_role_ids: vec![7],
            ..Default::default()
        };
        // Regular user denied for off-site, allowed for on-site
        assert!(matches!(
            evaluate_redirect_policy(
                Some(&offsite_info),
                &offsite_policy,
                &[1],
                false,
                true
            ),
            RedirectPolicyDecision::Denied {
                is_offsite: true,
                ..
            }
        ));
        assert_eq!(
            evaluate_redirect_policy(
                Some(&onsite_info),
                &offsite_policy,
                &[1],
                false,
                false
            ),
            RedirectPolicyDecision::Allowed
        );
        // Permitted role must confirm before saving
        assert!(matches!(
            evaluate_redirect_policy(
                Some(&offsite_info),
                &offsite_policy,
                &[7],
                false,
                false
            ),
            RedirectPolicyDecision::ConfirmationRequired {
                is_offsite: true,
                ..
            }
        ));
        assert_eq!(
            evaluate_redirect_policy(
                Some(&offsite_info),
                &offsite_policy,
                &[7],
                false,
                true
            ),
            RedirectPolicyDecision::Allowed
        );

        let rendered = wikidot_redirect_restricted_body_html(
            offsite_src,
            "test",
            format!("<p>{}</p>", offsite_src.replace('"', "&quot;")),
            "Off-site redirects are restricted.",
        );
        assert!(rendered.contains("error-block"));
        assert!(rendered.contains("Off-site redirects are restricted."));
        let rendered_empty = wikidot_redirect_restricted_body_html(
            offsite_src,
            "test",
            String::new(),
            "Off-site redirects are restricted.",
        );
        assert_eq!(
            rendered_empty,
            "<div class=\"error-block\">\n\tOff-site redirects are restricted.\n</div>",
        );
    }
    use serde::Deserialize;

    const ABOUT_REDIRECT_SOURCE: &str =
        "[[module Redirect destination=\"about-the-scp-foundation\"]]";

    fn about_redirect_module_location(extra: &str) -> Option<String> {
        let options = PageOptions::parse(extra);
        wikidot_redirect_location_for_options(ABOUT_REDIRECT_SOURCE, "about", &options)
    }

    #[test]
    fn redirect_path_options_match_live_about_statuses() {
        assert_eq!(
            about_redirect_module_location("").as_deref(),
            Some("/about-the-scp-foundation"),
        );
        assert_eq!(
            about_redirect_module_location("/noredirect/0").as_deref(),
            Some("/about-the-scp-foundation"),
        );
        assert_eq!(about_redirect_module_location("/noredirect/false"), None);
        assert_eq!(about_redirect_module_location("/norender/true"), None);
        assert_eq!(about_redirect_module_location("/noredirect/true"), None);
        assert_eq!(about_redirect_module_location("/noredirect/TRUE"), None);
        assert_eq!(
            about_redirect_module_location("/noredirect/f").as_deref(),
            Some("/about-the-scp-foundation"),
        );
        assert_eq!(
            about_redirect_module_location("/noredirect/False").as_deref(),
            Some("/about-the-scp-foundation"),
        );
    }

    #[test]
    fn noredirect_false_uses_the_error_block_and_norender_does_not() {
        let suppressed = PageOptions::parse("/noredirect/false");
        assert!(suppressed.no_redirect);
        assert!(!suppressed.no_render);
        let html = wikidot_redirect_notice_body_html(
            ABOUT_REDIRECT_SOURCE,
            "about",
            "<p>[[module Redirect destination=&quot;about-the-scp-foundation&quot;]]</p>"
                .to_owned(),
        );
        assert_eq!(
            html,
            concat!(
                "<div class=\"error-block\">\n",
                "\tThis is the Redirect module that redirects the browser directly to the ",
                "&quot;about-the-scp-foundation&quot; page.\n",
                "</div>",
            ),
        );

        let norender = PageOptions::parse("/norender/true");
        assert!(norender.no_render);
        assert!(!norender.no_redirect);
        assert_eq!(about_redirect_module_location("/norender/true"), None);
    }

    #[derive(Debug, Deserialize)]
    struct RedirectEvidenceCase {
        fullname: String,
        destination: String,
        location: String,
    }

    #[test]
    fn resolves_all_forty_provenance_backed_redirect_destinations() {
        let cases: Vec<RedirectEvidenceCase> = serde_json::from_str(include_str!(
            "../../../shell/tests/fixtures/wikidot_redirects.json"
        ))
        .expect("redirect fixture should parse");
        assert_eq!(cases.len(), 40);

        for case in cases {
            let source = format!(
                "ordinary content\n[[module Redirect destination=\"{}\"]]\nmore content",
                case.destination,
            );
            assert_eq!(
                wikidot_redirect_location(&source, &case.fullname, false).as_deref(),
                Some(case.location.as_str()),
                "{}",
                case.fullname,
            );
        }
    }

    #[test]
    fn preserves_destination_query_and_fragment() {
        assert_eq!(
            wikidot_redirect_location(
                "[[module Redirect destination=\"target?view=full#history\"]]",
                "source",
                false,
            )
            .as_deref(),
            Some("/target?view=full#history"),
        );
        assert_eq!(
            wikidot_redirect_location(
                "[[module Redirect destination=\"https://example.com/target?q=1#part\"]]",
                "source",
                false,
            )
            .as_deref(),
            Some("https://example.com/target?q=1#part"),
        );
    }

    #[test]
    fn invalid_or_unsupported_destinations_remain_literal() {
        for destination in [
            "",
            "//example.com/path",
            "ftp://example.com/path",
            "javascript:alert(1)",
            "data:text/html,redirect",
            "../outside",
            "target path",
            "https://user:password@example.com/path",
        ] {
            let source = format!("[[module Redirect destination=\"{destination}\"]]");
            assert_eq!(wikidot_redirect_location(&source, "source", false), None);
        }
        assert_eq!(
            wikidot_redirect_location(
                "[[module Redirect destination='http://example.test/target']]",
                "source",
                false,
            ),
            None,
        );
    }

    #[test]
    fn ordinary_and_ambiguous_pages_do_not_redirect() {
        assert_eq!(
            wikidot_redirect_location("ordinary page", "source", false),
            None,
        );
        assert_eq!(
            wikidot_redirect_location(
                "[[module Redirect destination=target]]",
                "source",
                false,
            ),
            None,
        );
        assert_eq!(
            wikidot_redirect_location(
                "[[module Redirect destination=\"one\"]]\n[[module Redirect destination=\"two\"]]",
                "source",
                false,
            ),
            None,
        );
        assert_eq!(
            wikidot_redirect_location(
                "prefix [[module Redirect destination=\"target\"]]",
                "source",
                false,
            ),
            None,
        );
    }

    #[test]
    fn ftml_recognition_ignores_unknown_arguments_and_requires_block_start() {
        assert_eq!(
            wikidot_redirect_location(
                "[[module Redirect destination=\"target\" invalid=\"argument\"]]",
                "source",
                false,
            )
            .as_deref(),
            Some("/target"),
        );
        assert_eq!(
            wikidot_redirect_location(
                "  [[module Redirect destination=\"target\"]]",
                "source",
                false,
            ),
            None,
        );
    }

    #[test]
    fn literal_regions_do_not_create_redirects() {
        for source in [
            "[!--\n[[module Redirect destination=\"target\"]]\n--]",
            "[[code]]\n[[module Redirect destination=\"target\"]]\n[[/code]]",
            "@@[[module Redirect destination=\"target\"]]@@",
            "[[html]]\n[[module Redirect destination=\"target\"]]\n[[/html]]",
        ] {
            assert_eq!(wikidot_redirect_location(source, "source", false), None);
        }
    }

    #[test]
    fn self_redirects_fail_closed() {
        for destination in ["source", "/source", "source?again=1", "/source#again"] {
            let source = format!("[[module Redirect destination=\"{destination}\"]]");
            assert_eq!(wikidot_redirect_location(&source, "source", false), None);
        }
    }

    #[test]
    fn same_page_redirect_shows_the_error_block_without_navigating() {
        for destination in [
            "source",
            "/source",
            "source?again=1",
            "/source#again",
            "SOURCE",
        ] {
            let module_source =
                format!("[[module Redirect destination=\"{destination}\"]]");
            assert_eq!(
                wikidot_redirect_location(&module_source, "source", false),
                None,
                "{destination}",
            );
            assert!(
                !wikidot_redirect_module_active(&module_source, "source"),
                "{destination}",
            );
            assert!(
                wikidot_redirect_same_page_module(&module_source, "source"),
                "{destination}",
            );
            assert_eq!(
                wikidot_redirect_connection_page_ref(&module_source, "source"),
                None,
                "{destination}",
            );

            let compiled_body_html =
                format!("<p>{}</p>", escape_wikidot_html_text(&module_source));
            assert_eq!(
                wikidot_redirect_notice_body_html(
                    &module_source,
                    "source",
                    compiled_body_html,
                ),
                format!(
                    concat!(
                        "<div class=\"error-block\">\n",
                        "\tThis is the Redirect module that redirects the browser ",
                        "directly to the &quot;{}&quot; page.\n",
                        "</div>",
                    ),
                    escape_wikidot_html_text(destination),
                ),
                "{destination}",
            );
        }

        let nested = "[[module Redirect destination=\"source/extra\"]]";
        assert!(!wikidot_redirect_same_page_module(nested, "source"));
        assert!(wikidot_redirect_module_active(nested, "source"));
    }

    #[test]
    fn active_predicate_matches_redirect_location_verdicts() {
        let cases = [
            (r#"[[module Redirect destination="target"]]"#, true),
            (
                "ordinary content\n[[module Redirect destination=\"target\"]]\nmore content",
                true,
            ),
            (
                r#"[[module Redirect destination="https://example.com/target?q=1#part"]]"#,
                true,
            ),
            (
                "[[module Redirect destination='http://example.test/target']]",
                false,
            ),
            ("[[module Redirect destination=target]]", false),
            (r#"[[module Redirect destination="source"]]"#, false),
            (r#"[[module Redirect destination=""]]"#, false),
            (r#"[[module Redirect destination="target path"]]"#, false),
            (
                "[[module Redirect destination=\"one\"]]\n[[module Redirect destination=\"two\"]]",
                false,
            ),
            (r#"prefix [[module Redirect destination="target"]]"#, false),
            (
                "[[code]]\n[[module Redirect destination=\"target\"]]\n[[/code]]",
                false,
            ),
        ];

        for (source, expected) in cases {
            assert_eq!(
                wikidot_redirect_module_active(source, "source"),
                expected,
                "{source}",
            );
            assert_eq!(
                wikidot_redirect_location(source, "source", false).is_some(),
                expected,
                "{source}",
            );
        }
    }

    #[test]
    fn connection_page_refs_use_only_valid_same_page_destinations() {
        for (destination, expected) in [
            ("target", Some("target")),
            ("/target", Some("target")),
            ("target/extra/path", Some("target")),
            ("/target?view=full#history", Some("target")),
            ("category:target", Some("category:target")),
            ("_default:target", Some("target")),
        ] {
            let source = format!("[[module Redirect destination=\"{destination}\"]]");
            let page_ref = wikidot_redirect_connection_page_ref(&source, "source")
                .expect(destination);
            assert_eq!(Some(page_ref.page()), expected, "{destination}");
            assert!(page_ref.site().is_none(), "{destination}");
        }

        for destination in [
            "https://example.com/target",
            "//example.com/target",
            "javascript:alert(1)",
            "../outside",
            "target path",
            "source",
        ] {
            let source = format!("[[module Redirect destination=\"{destination}\"]]");
            assert_eq!(
                wikidot_redirect_connection_page_ref(&source, "source"),
                None,
                "{destination}",
            );
        }
    }

    #[test]
    fn noredirect_option_preserves_the_page_instead_of_redirecting() {
        assert_eq!(
            wikidot_redirect_location(
                "[[module Redirect destination=\"target\"]]",
                "source",
                true,
            ),
            None,
        );
    }

    #[test]
    fn noredirect_view_replaces_preserved_module_with_wikidot_notice() {
        assert_eq!(
            wikidot_redirect_notice_body_html(
                "[[module Redirect destination=\"target\"]]",
                "source",
                r#"<p>[[module Redirect destination=&quot;target&quot;]]</p>"#.to_owned(),
            ),
            concat!(
                "<div class=\"error-block\">\n",
                "\tThis is the Redirect module that redirects the browser directly to the ",
                "&quot;target&quot; page.\n",
                "</div>",
            ),
        );
    }

    #[test]
    fn noredirect_notice_escapes_destination_text() {
        let module = WikidotRedirectModule {
            destination: "unsafe<&'>".to_owned(),
            module_source: "[[module Redirect destination=\"unsafe<&'>\"]]".to_owned(),
            location: "/unsafe<&'>".to_owned(),
            same_page: false,
        };

        let notice = replace_preserved_redirect_module_html(
            r#"<p>[[module Redirect destination=&quot;unsafe&lt;&amp;&#39;&gt;&quot;]]</p>"#,
            &module,
        );
        assert!(notice.contains("unsafe&lt;&amp;&#39;&gt;"));
        let bare = replace_preserved_redirect_module_html(
            r#"<div>[[module Redirect destination=&quot;unsafe&lt;&amp;&#39;&gt;&quot;]]</div>"#,
            &module,
        );
        assert!(bare.contains("<div><div class=\"error-block\">"));
        let empty = replace_preserved_redirect_module_html("", &module);
        assert!(empty.starts_with("<div class=\"error-block\">"));
        let body_only = replace_preserved_redirect_module_html("<p>body</p>", &module);
        assert!(body_only.ends_with("\n<p>body</p>"));
    }

    #[test]
    fn stored_policies_round_trip_and_unknown_ones_allow_redirects() {
        for (policy, stored) in [
            (RedirectPolicy::AllowAll, "allow_all"),
            (RedirectPolicy::DisableAll, "disable_all"),
            (RedirectPolicy::RestrictOffsite, "restrict_offsite"),
            (RedirectPolicy::RestrictAll, "restrict_all"),
        ] {
            assert_eq!(policy.as_str(), stored);
            assert_eq!(RedirectPolicy::from_db(stored), policy);
        }
        assert_eq!(RedirectPolicy::from_db("other"), RedirectPolicy::AllowAll);
    }

    #[test]
    fn an_address_without_a_readable_host_counts_as_offsite() {
        let domains = ["https://scp-wiki.example/".to_owned()];
        for (location, offsite) in [
            ("/scp-173", false),
            ("https://SCP-wiki.example/scp-173", false),
            ("https://elsewhere.example/scp-173", true),
            ("https://[broken/scp-173", true),
            ("https://", true),
        ] {
            assert_eq!(
                is_offsite_redirect_location(location, &domains),
                offsite,
                "{location}",
            );
        }
    }

    #[test]
    fn restricting_all_redirects_checks_the_general_and_the_offsite_roles() {
        const DENIED: &str =
            "Redirect modules are restricted to permitted roles in this category.";
        const DENIED_OFFSITE: &str =
            "Off-site redirects are restricted to permitted roles in this category.";
        let policy = CategoryRedirectPolicy {
            policy: RedirectPolicy::RestrictAll,
            redirect_allowed_role_ids: vec![7],
            offsite_redirect_allowed_role_ids: vec![8],
            ..Default::default()
        };
        type Case = (
            &'static str,
            &'static [i64],
            bool,
            Option<(&'static str, bool)>,
        );
        let cases: [Case; 6] = [
            ("scp-173", &[], false, Some((DENIED, false))),
            (
                "https://elsewhere.example/",
                &[8],
                false,
                Some((DENIED, true)),
            ),
            (
                "https://elsewhere.example/",
                &[7],
                false,
                Some((DENIED_OFFSITE, true)),
            ),
            ("scp-173", &[7], false, None),
            ("https://elsewhere.example/", &[7, 8], false, None),
            ("https://elsewhere.example/", &[], true, None),
        ];
        for (destination, roles, admin, denied) in cases {
            let source = format!("[[module Redirect destination=\"{destination}\"]]");
            let info = inspect_redirect_module(&source, "source", &[]);
            let expected =
                denied.map_or(RedirectPolicyDecision::Allowed, |(reason, is_offsite)| {
                    RedirectPolicyDecision::Denied {
                        reason: reason.to_owned(),
                        is_offsite,
                    }
                });
            assert_eq!(
                evaluate_redirect_policy(info.as_ref(), &policy, roles, admin, true),
                expected,
                "{destination} {roles:?}",
            );
        }
        assert_eq!(
            evaluate_redirect_policy(None, &policy, &[], false, false),
            RedirectPolicyDecision::Allowed,
        );
    }

    #[test]
    fn a_restriction_notice_replaces_only_the_module_text() {
        let source = "[[module Redirect destination=\"target\"]]";
        let notice = "<div class=\"error-block\">\n\tNo.\n</div>";
        let escaped = escape_wikidot_html_text(source);
        for (source, body, expected) in [
            (
                "plain page",
                "<p>body</p>".to_owned(),
                "<p>body</p>".to_owned(),
            ),
            (
                source,
                format!("<div>{escaped}</div>"),
                format!("<div>{notice}</div>"),
            ),
            (
                source,
                "<p>body</p>".to_owned(),
                format!("{notice}\n<p>body</p>"),
            ),
        ] {
            assert_eq!(
                wikidot_redirect_restricted_body_html(source, "source", body, "No."),
                expected,
            );
        }
        assert_eq!(
            wikidot_redirect_notice_body_html("plain", "source", "<p>a</p>".to_owned()),
            "<p>a</p>",
        );
    }

    #[test]
    fn a_footnote_beside_the_module_does_not_stop_the_redirect() {
        assert_eq!(
            wikidot_redirect_location(
                "Moved[[footnote]]in 2020[[/footnote]]\n\n[[module Redirect destination=\"target\"]]",
                "source",
                false,
            )
            .as_deref(),
            Some("/target"),
        );
    }

    #[test]
    fn redirects_are_found_inside_every_kind_of_block() {
        use ftml::tree::{
            AttributeMap, CollapsibleElement, DefinitionListItem, Element, ListItem,
            ListType, Module, TabViewItem, Table, TableCell, TableRow, TableType,
            WikidotBlockFrameElement,
        };
        use std::borrow::Cow;
        use std::num::NonZeroU32;

        let redirect = |destination: &'static str| {
            vec![Element::Module(Box::new(Module::Redirect {
                destination: Some(Cow::Borrowed(destination)),
            }))]
        };
        let list = |items| Element::List {
            ltype: ListType::Bullet,
            attributes: AttributeMap::new(),
            items,
            wikidot_explicit_block: false,
            wikidot_unclosed: false,
            wikidot_marker_head_spawn: false,
        };
        let item = |elements| ListItem::Elements {
            attributes: AttributeMap::new(),
            elements,
        };
        let elements = [
            Element::Anchor {
                target: None,
                attributes: AttributeMap::new(),
                elements: Box::new(redirect("anchor")),
            },
            Element::Collapsible(Box::new(CollapsibleElement {
                elements: redirect("collapsible"),
                unfolded_tail_start: None,
                wikidot_label_spans: Vec::new(),
                wikidot_bottom_label_spans: None,
                wikidot_block_open_elements: redirect("collapsible opening"),
                attributes: AttributeMap::new(),
                start_open: false,
                show_text: None,
                hide_text: None,
                show_top: true,
                show_bottom: false,
            })),
            Element::WikidotBlockFrame(Box::new(WikidotBlockFrameElement {
                attributes: AttributeMap::new(),
                children: redirect("frame"),
                collapsible_link: None,
                omit_close: false,
                outer_close_eof: false,
            })),
            Element::TabView(vec![TabViewItem::Content(redirect("tab"))]),
            Element::Table(Box::new(Table {
                table_type: TableType::Simple,
                attributes: AttributeMap::new(),
                rows: vec![TableRow {
                    attributes: AttributeMap::new(),
                    cells: vec![TableCell {
                        header: false,
                        column_span: NonZeroU32::MIN,
                        align: None,
                        attributes: AttributeMap::new(),
                        elements: redirect("cell"),
                    }],
                }],
            })),
            list(Box::new(vec![
                item(Box::new(redirect("item"))),
                ListItem::SubList {
                    element: Box::new(list(Box::new(vec![item(Box::new(redirect(
                        "sub-item",
                    )))]))),
                },
            ])),
            Element::DefinitionList(vec![DefinitionListItem {
                key_string: Cow::Borrowed("key"),
                key_elements: redirect("key"),
                value_elements: redirect("value"),
            }]),
        ];
        let mut destinations = Vec::new();
        collect_redirect_destinations(&elements, &mut destinations);
        assert_eq!(
            destinations.into_iter().flatten().collect::<Vec<_>>(),
            [
                "anchor",
                "collapsible",
                "collapsible opening",
                "frame",
                "tab",
                "cell",
                "item",
                "sub-item",
                "key",
                "value",
            ],
        );
    }

    #[test]
    fn the_module_text_is_found_even_when_its_destination_is_written_differently() {
        let written = "[[module Redirect destination=\"written\"]]";
        let unclosed = "[[module Redirect destination=\"target\"";
        for (source, expected) in [
            (written.to_owned(), written),
            (format!("{written}\n{unclosed}"), written),
            (
                unclosed.to_owned(),
                "[[module Redirect destination=\"target\"]]",
            ),
        ] {
            assert_eq!(
                redirect_module_source(&source, &ftml::tokenize(&source), "target"),
                expected,
            );
        }
    }
}
