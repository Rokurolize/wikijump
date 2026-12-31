/*
 * services/render/uwuify.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const FACES: &[&str] = &["(・`ω´・)", ";;w;;", "owo", "UwU", ">w<", "^w^"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UwuifyConfig {
    pub enabled: bool,
    pub faces: bool,
    pub stutters: bool,
}

impl Default for UwuifyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            faces: true,
            stutters: false,
        }
    }
}

impl UwuifyConfig {
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }
}

fn is_url_token(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
}

fn uwuify_word(word: &str, config: &UwuifyConfig, index: usize) -> String {
    if word.is_empty() || is_url_token(word) {
        return word.to_owned();
    }

    let mut out = String::with_capacity(word.len() + 8);
    let chars: Vec<char> = word.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if (c == 'n' || c == 'N')
            && i + 1 < chars.len()
            && matches!(
                chars[i + 1],
                'a' | 'e' | 'i' | 'o' | 'u' | 'A' | 'E' | 'I' | 'O' | 'U'
            )
        {
            out.push(c);
            out.push(if c.is_uppercase() { 'Y' } else { 'y' });
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if i + 2 < chars.len()
            && (c == 'o' || c == 'O')
            && (chars[i + 1] == 'v' || chars[i + 1] == 'V')
            && (chars[i + 2] == 'e' || chars[i + 2] == 'E')
        {
            out.push(if c.is_uppercase() { 'U' } else { 'u' });
            out.push(if chars[i + 1].is_uppercase() {
                'V'
            } else {
                'v'
            });
            i += 3;
            continue;
        }
        match c {
            'r' | 'l' => out.push('w'),
            'R' | 'L' => out.push('W'),
            other => out.push(other),
        }
        i += 1;
    }

    if config.stutters
        && let Some(first) = out.chars().next()
        && first.is_ascii_alphabetic()
        && index.is_multiple_of(5)
    {
        out = format!("{first}-{out}");
    }

    if config.faces && (word.ends_with('!') || word.ends_with('?')) {
        let face = FACES[index % FACES.len()];
        out.push(' ');
        out.push_str(face);
    }

    out
}

pub fn uwuify_text(input: &str, config: &UwuifyConfig) -> String {
    if !config.enabled || input.is_empty() {
        return input.to_owned();
    }

    let mut out = String::with_capacity(input.len() + 16);
    let mut token = String::new();
    let mut word_index = 0usize;

    for ch in input.chars() {
        if ch.is_whitespace() {
            if !token.is_empty() {
                out.push_str(&uwuify_word(&token, config, word_index));
                token.clear();
                word_index += 1;
            }
            out.push(ch);
        } else {
            token.push(ch);
        }
    }
    if !token.is_empty() {
        out.push_str(&uwuify_word(&token, config, word_index));
    }
    out
}

fn extract_tag_name(tag: &str) -> (bool, String) {
    let trimmed = tag.trim_start_matches('<').trim_end_matches('>').trim();
    let is_closing = trimmed.starts_with('/');
    let after_slash = trimmed.trim_start_matches('/');
    let name: String = after_slash
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase();
    (is_closing, name)
}

fn is_protected_tag(name: &str) -> bool {
    matches!(name, "code" | "pre" | "script" | "style" | "textarea")
}

/// Transforms visible HTML text nodes while leaving tags, entities, and raw
/// code/script/style blocks untouched.
pub fn uwuify_html(html: &str, config: &UwuifyConfig) -> String {
    if !config.enabled || html.is_empty() {
        return html.to_owned();
    }

    let mut out = String::with_capacity(html.len() + 32);
    let mut text_buf = String::new();
    let mut chars = html.chars().peekable();
    let mut protected_depth: usize = 0;

    while let Some(ch) = chars.next() {
        if ch == '<' {
            if !text_buf.is_empty() {
                if protected_depth == 0 {
                    out.push_str(&uwuify_text(&text_buf, config));
                } else {
                    out.push_str(&text_buf);
                }
                text_buf.clear();
            }
            let mut tag = String::from('<');
            for next in chars.by_ref() {
                tag.push(next);
                if next == '>' {
                    break;
                }
            }
            let (is_closing, name) = extract_tag_name(&tag);
            if is_protected_tag(&name) {
                if is_closing {
                    protected_depth = protected_depth.saturating_sub(1);
                } else if !tag.ends_with("/>") {
                    protected_depth += 1;
                }
            }
            out.push_str(&tag);
        } else if ch == '&' && protected_depth == 0 {
            if !text_buf.is_empty() {
                out.push_str(&uwuify_text(&text_buf, config));
                text_buf.clear();
            }
            let mut entity = String::from('&');
            for next in chars.by_ref() {
                entity.push(next);
                if next == ';' || next.is_whitespace() || entity.len() > 12 {
                    break;
                }
            }
            out.push_str(&entity);
        } else {
            text_buf.push(ch);
        }
    }

    if !text_buf.is_empty() {
        if protected_depth == 0 {
            out.push_str(&uwuify_text(&text_buf, config));
        } else {
            out.push_str(&text_buf);
        }
    }
    out
}

#[derive(Debug)]
pub struct UwuifyRenderCacheController {
    enabled: AtomicBool,
    epoch: AtomicU64,
    entries: std::sync::RwLock<HashMap<String, String>>,
}

impl Default for UwuifyRenderCacheController {
    fn default() -> Self {
        Self::new(false)
    }
}

impl UwuifyRenderCacheController {
    pub fn new(initial_enabled: bool) -> Self {
        Self {
            enabled: AtomicBool::new(initial_enabled),
            epoch: AtomicU64::new(1),
            entries: std::sync::RwLock::new(HashMap::new()),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    /// Toggles the uwuify setting and invalidates all cached renders immediately.
    pub fn set_enabled(&self, enabled: bool) -> u64 {
        let prev = self.enabled.swap(enabled, Ordering::AcqRel);
        if prev != enabled {
            let next_epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
            if let Ok(mut guard) = self.entries.write() {
                guard.clear();
            }
            next_epoch
        } else {
            self.epoch()
        }
    }

    pub fn cache_key(&self, page_key: &str) -> String {
        let flag = if self.is_enabled() { "uwu" } else { "std" };
        format!("{page_key}:{flag}:e{}", self.epoch())
    }

    pub fn get_or_render(&self, page_key: &str, raw_html: &str) -> String {
        let key = self.cache_key(page_key);
        if let Ok(guard) = self.entries.read()
            && let Some(cached) = guard.get(&key)
        {
            return cached.clone();
        }
        let rendered = if self.is_enabled() {
            uwuify_html(raw_html, &UwuifyConfig::enabled())
        } else {
            raw_html.to_owned()
        };
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(key, rendered.clone());
        }
        rendered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uwuify_disabled_returns_input_verbatim() {
        let cfg = UwuifyConfig::default();
        assert_eq!(uwuify_text("Hello world!", &cfg), "Hello world!");
    }

    #[test]
    fn uwuify_transforms_text_and_preserves_urls() {
        let cfg = UwuifyConfig::enabled();
        let out = uwuify_text("Love rendering https://example.com/reel now!", &cfg);
        assert!(out.contains("Wuv"));
        assert!(out.contains("wendewing"));
        assert!(out.contains("https://example.com/reel"));
        assert!(out.contains("nyow!"));
    }

    #[test]
    fn uwuify_html_preserves_tags_entities_and_code_blocks() {
        let cfg = UwuifyConfig {
            enabled: true,
            faces: false,
            stutters: false,
        };
        let input =
            r#"<p class="lead">Hello &amp; love <code>let literal = "real";</code></p>"#;
        let out = uwuify_html(input, &cfg);
        assert!(out.starts_with(r#"<p class="lead">"#));
        assert!(out.contains("Hewwo &amp; wuv"));
        assert!(out.contains(r#"<code>let literal = "real";</code>"#));
    }

    #[test]
    fn toggle_invalidates_render_cache_immediately() {
        let cache = UwuifyRenderCacheController::new(false);
        let html = "<p>Regular rendering</p>";
        let first = cache.get_or_render("scp-173", html);
        assert_eq!(first, html);

        let epoch_after_enable = cache.set_enabled(true);
        assert_eq!(epoch_after_enable, 2);
        let second = cache.get_or_render("scp-173", html);
        assert_eq!(second, "<p>Weguwaw wendewing</p>");

        let epoch_after_disable = cache.set_enabled(false);
        assert_eq!(epoch_after_disable, 3);
        let third = cache.get_or_render("scp-173", html);
        assert_eq!(third, html);
    }

    #[test]
    fn letter_rules_preserve_case() {
        let config = UwuifyConfig {
            faces: false,
            ..UwuifyConfig::enabled()
        };
        for (text, expected) in [
            ("Never LOVE NOvel", "NYevew WUV NYOvew"),
            ("Real little", "Weaw wittwe"),
            ("ov n", "ov n"),
            ("mailto:roller HTTP://real", "mailto:roller HTTP://real"),
            ("", ""),
        ] {
            assert_eq!(uwuify_text(text, &config), expected, "{text}");
        }
    }

    #[test]
    fn stutters_repeat_the_first_letter_of_every_fifth_word() {
        let config = UwuifyConfig {
            faces: false,
            stutters: true,
            ..UwuifyConfig::enabled()
        };
        assert_eq!(
            uwuify_text("one two three four five six", &config),
            "o-onye two thwee fouw five s-six",
        );
        assert_eq!(uwuify_text("1st", &config), "1st");
    }

    #[test]
    fn html_text_is_transformed_outside_protected_elements() {
        let config = UwuifyConfig {
            faces: false,
            ..UwuifyConfig::enabled()
        };
        for (html, expected) in [
            ("real", "weaw"),
            ("<p title=real>real</p>", "<p title=real>weaw</p>"),
            (
                "<code>real &amp; real</code> real",
                "<code>real &amp; real</code> weaw",
            ),
            ("<code>real", "<code>real"),
            ("<pre/>real", "<pre/>weaw"),
            ("&larr;&lrm;real", "&larr;&lrm;weaw"),
            ("r&r r", "w&r w"),
        ] {
            assert_eq!(uwuify_html(html, &config), expected, "{html}");
        }
        assert_eq!(uwuify_html("real", &UwuifyConfig::default()), "real");
        assert_eq!(uwuify_html("", &config), "");
    }

    #[test]
    fn cached_renders_are_reused_until_the_setting_changes() {
        let cache = UwuifyRenderCacheController::default();
        assert!(!cache.is_enabled());
        assert_eq!(cache.get_or_render("page", "real"), "real");
        assert_eq!(cache.get_or_render("page", "changed"), "real");

        let epoch = cache.epoch();
        assert_eq!(cache.set_enabled(false), epoch);
        assert_eq!(cache.set_enabled(true), epoch + 1);
        assert_eq!(cache.get_or_render("page", "real"), "weaw");
    }

    #[test]
    fn poisoned_cache_still_renders() {
        let cache = UwuifyRenderCacheController::new(true);
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _guard = cache.entries.write().unwrap();
                    panic!("poison the cache");
                })
                .join()
                .unwrap_err();
        });

        assert_eq!(cache.get_or_render("page", "real"), "weaw");
        assert_eq!(cache.get_or_render("page", "roll"), "woww");
        assert_eq!(cache.set_enabled(false), 2);
        assert_eq!(cache.get_or_render("page", "real"), "real");
    }
}
