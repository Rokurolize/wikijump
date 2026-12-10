/*
 * services/render/embed_settings.rs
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

use regex::Regex;
use reqwest::Url;
use std::sync::LazyLock;

const EMBED_BLOCK_DISALLOWED_HTML: &str =
    r#"<div class="error-block">Sorry, no match for the embedded content.</div>"#;

static EMBED_BLOCK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)\[\[(?P<tag>embedvideo|embed)(?P<args>(?:\s[^\]]*)?)\]\](?P<body>.*?)\[\[/(?P<close>embedvideo|embed)\]\]"#,
    )
    .unwrap()
});

static EMBED_SRC_ATTR_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\bsrc\s*=\s*["'](?P<src>[^"']+)["']"#).unwrap());

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EmbedSourceRule {
    pub name: String,
    pub allowed_hosts: Vec<String>,
    #[serde(default)]
    pub required_path_prefix: Option<String>,
    #[serde(default)]
    pub enabled: bool,
}

impl EmbedSourceRule {
    pub fn matches_url(&self, url: &Url) -> bool {
        if !self.enabled || url.scheme() != "https" {
            return false;
        }
        let Some(host) = url.host_str() else {
            return false;
        };
        if !self
            .allowed_hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host))
        {
            return false;
        }
        if let Some(prefix) = self.required_path_prefix.as_deref()
            && !url.path().starts_with(prefix)
        {
            return false;
        }
        true
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct EmbedSourceSettings {
    pub sources: Vec<EmbedSourceRule>,
}

impl Default for EmbedSourceSettings {
    fn default() -> Self {
        Self {
            sources: vec![
                EmbedSourceRule {
                    name: "youtube".to_owned(),
                    allowed_hosts: vec![
                        "www.youtube.com".to_owned(),
                        "youtube.com".to_owned(),
                        "www.youtube-nocookie.com".to_owned(),
                    ],
                    required_path_prefix: Some("/embed/".to_owned()),
                    enabled: true,
                },
                EmbedSourceRule {
                    name: "vimeo".to_owned(),
                    allowed_hosts: vec!["player.vimeo.com".to_owned()],
                    required_path_prefix: Some("/video/".to_owned()),
                    enabled: true,
                },
                EmbedSourceRule {
                    name: "acast".to_owned(),
                    allowed_hosts: vec!["embed.acast.com".to_owned()],
                    required_path_prefix: Some("/".to_owned()),
                    enabled: true,
                },
            ],
        }
    }
}

impl EmbedSourceSettings {
    pub fn empty() -> Self {
        Self {
            sources: Vec::new(),
        }
    }

    pub fn with_source(mut self, rule: EmbedSourceRule) -> Self {
        if let Some(existing) = self
            .sources
            .iter_mut()
            .find(|item| item.name.eq_ignore_ascii_case(&rule.name))
        {
            *existing = rule;
        } else {
            self.sources.push(rule);
        }
        self
    }

    pub fn disable_source(mut self, name: &str) -> Self {
        for source in &mut self.sources {
            if source.name.eq_ignore_ascii_case(name) {
                source.enabled = false;
            }
        }
        self
    }

    pub fn is_provider_enabled(&self, name: &str) -> bool {
        self.sources
            .iter()
            .any(|source| source.enabled && source.name.eq_ignore_ascii_case(name))
    }

    pub fn matching_source(&self, url: &Url) -> Option<&EmbedSourceRule> {
        self.sources.iter().find(|source| source.matches_url(url))
    }

    pub fn filter_embed_blocks(&self, wikitext: &str) -> String {
        EMBED_BLOCK_REGEX
            .replace_all(wikitext, |captures: &regex::Captures<'_>| {
                let tag = &captures["tag"];
                let close = &captures["close"];
                if !tag.eq_ignore_ascii_case(close) {
                    return captures[0].to_owned();
                }

                let args = captures["args"].trim();
                if !args.is_empty() {
                    let provider = args.split_whitespace().next().unwrap_or("");
                    if !provider.is_empty() && !provider.contains('=') {
                        if self.is_provider_enabled(provider) {
                            return captures[0].to_owned();
                        }
                        return EMBED_BLOCK_DISALLOWED_HTML.to_owned();
                    }
                }

                let body = captures["body"].trim();
                if let Some(src_capture) = EMBED_SRC_ATTR_REGEX.captures(body) {
                    let raw_src = src_capture["src"].trim();
                    let normalized = if raw_src.starts_with("//") {
                        format!("https:{raw_src}")
                    } else {
                        raw_src.to_owned()
                    };
                    if let Ok(url) = Url::parse(&normalized)
                        && self.matching_source(&url).is_some()
                    {
                        return captures[0].to_owned();
                    }
                    return EMBED_BLOCK_DISALLOWED_HTML.to_owned();
                }

                captures[0].to_owned()
            })
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_embed_settings_allow_standard_providers() {
        let settings = EmbedSourceSettings::default();
        assert!(settings.is_provider_enabled("youtube"));
        assert!(settings.is_provider_enabled("vimeo"));
        assert!(settings.is_provider_enabled("acast"));
        assert!(!settings.is_provider_enabled("dailymotion"));

        let yt = Url::parse("https://www.youtube.com/embed/dQw4w9WgXcQ").unwrap();
        assert_eq!(
            settings.matching_source(&yt).map(|s| s.name.as_str()),
            Some("youtube")
        );

        let vimeo = Url::parse("https://player.vimeo.com/video/123456").unwrap();
        assert_eq!(
            settings.matching_source(&vimeo).map(|s| s.name.as_str()),
            Some("vimeo")
        );

        let blocked = Url::parse("https://evil.example/embed/video").unwrap();
        assert!(settings.matching_source(&blocked).is_none());
    }

    #[test]
    fn custom_embed_settings_disable_and_add_providers() {
        let settings = EmbedSourceSettings::default()
            .disable_source("youtube")
            .with_source(EmbedSourceRule {
                name: "soundcloud".to_owned(),
                allowed_hosts: vec!["w.soundcloud.com".to_owned()],
                required_path_prefix: Some("/player/".to_owned()),
                enabled: true,
            });

        assert!(!settings.is_provider_enabled("youtube"));
        assert!(settings.is_provider_enabled("soundcloud"));

        let yt = Url::parse("https://www.youtube.com/embed/dQw4w9WgXcQ").unwrap();
        assert!(settings.matching_source(&yt).is_none());

        let sc = Url::parse("https://w.soundcloud.com/player/?url=track").unwrap();
        assert_eq!(
            settings.matching_source(&sc).map(|s| s.name.as_str()),
            Some("soundcloud")
        );
    }

    #[test]
    fn filter_embed_blocks_enforces_configured_sources() {
        let settings = EmbedSourceSettings::default().disable_source("youtube");

        let named_input = "[[embed youtube video=\"abc\"]][[/embed]]";
        assert_eq!(
            settings.filter_embed_blocks(named_input),
            EMBED_BLOCK_DISALLOWED_HTML
        );

        let allowed_named = "[[embed vimeo video=\"123\"]][[/embed]]";
        assert_eq!(settings.filter_embed_blocks(allowed_named), allowed_named);

        let iframe_disallowed = "[[embedvideo]]<iframe src=\"https://www.youtube.com/embed/dQw4w9WgXcQ\"></iframe>[[/embedvideo]]";
        assert_eq!(
            settings.filter_embed_blocks(iframe_disallowed),
            EMBED_BLOCK_DISALLOWED_HTML
        );

        let iframe_allowed = "[[embedvideo]]<iframe src=\"https://player.vimeo.com/video/12345\"></iframe>[[/embedvideo]]";
        assert_eq!(settings.filter_embed_blocks(iframe_allowed), iframe_allowed);
    }
}
