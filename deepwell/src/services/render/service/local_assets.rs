/*
 * services/render/service/local_assets.rs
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

use super::super::compat::wikidot_compat_restore::find_matching_div_end;
use super::{
    Config, Cow, CrossSiteImportedFiles, DomainService, FileService, LazyLock, Regex,
    RenderService, Result, ServiceContext, SiteModel, WIKIDOT_LOCAL_FILE_CSS_URL_REGEX,
    WIKIDOT_LOCAL_FILE_URL_REGEX, WIKIDOT_RELATIVE_IMAGE_SRC_REGEX,
    WIKIDOT_RELATIVE_RESIZED_IMAGE_LINK_REGEX, WIKIDOT_STYLE_ATTR_ENTITY_URL_REGEX,
    WIKIDOT_STYLE_ATTR_URL_REGEX, collect_cross_site_wdfiles_attachment_keys,
    cross_site_local_file_is_held, direct_wdfiles_local_file_url, is_wikidot_www_host,
    local_code_urls, local_file_host_site_slug, preferred_domain_host,
    preferred_domain_wikidot_slug,
};

static LOCALIZABLE_URL_PATH_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i-u)local--|/code/").unwrap());
static WIKIDOT_BARE_LOCAL_FILE_URL_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--(?:files|code_?|resized-images)/[^"'<>\s]+)$"#,
    )
    .unwrap()
});

/// Byte ranges of displayed literal text in rendered HTML: FTML's Wikidot
/// layout wraps `[[code]]` in `<div class="code">`, its Wikijump layout in
/// `<wj-code>`, and `@@` raw text in
/// `<span style="white-space: pre-wrap;">`. File URLs inside them are
/// visible source text, not links, and live Wikidot leaves them exactly as
/// written (B17), so localization must not rewrite them.
fn displayed_code_ranges(html: &str) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut cursor = 0usize;
    while let Some(relative) = html[cursor..].find('<') {
        let start = cursor + relative;
        let rest = &html[start..];
        if rest.starts_with("<wj-code")
            && matches!(
                rest.as_bytes().get(8),
                Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
            )
        {
            let end = rest
                .find("</wj-code>")
                .map_or(html.len(), |offset| start + offset + "</wj-code>".len());
            ranges.push(start..end);
            cursor = end;
            continue;
        }
        if let Some(span_end) = pre_wrap_span_end(rest) {
            let end = start + span_end;
            ranges.push(start..end);
            cursor = end;
            continue;
        }
        if rest.starts_with("<div")
            && matches!(
                rest.as_bytes().get(4),
                Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
            )
            && let Some(tag_end) = rest.find('>')
            && div_tag_has_code_class(&rest[..=tag_end])
        {
            let end = find_matching_div_end(html, start).unwrap_or(html.len());
            ranges.push(start..end);
            cursor = end;
            continue;
        }
        cursor = start + 1;
    }
    ranges
}

/// End offset (relative to the span's opening tag) of an FTML raw-text
/// span, whose content is a single literal text node, or `None` when
/// `rest` does not start with one.
fn pre_wrap_span_end(rest: &str) -> Option<usize> {
    for opening in [
        "<span style=\"white-space: pre-wrap;\">",
        "<span style=\"white-space:pre-wrap;\">",
    ] {
        if let Some(content) = rest.strip_prefix(opening) {
            return content
                .find("</span>")
                .map(|offset| opening.len() + offset + "</span>".len());
        }
    }
    None
}

fn div_tag_has_code_class(tag: &str) -> bool {
    let bytes = tag.as_bytes();
    let mut search_from = 0usize;
    while let Some(relative) = tag[search_from..].find("class") {
        let at = search_from + relative;
        if at > 0 && bytes[at - 1].is_ascii_whitespace() {
            let after = &tag[at + "class".len()..];
            let Some(after) = after.trim_start().strip_prefix('=') else {
                return false;
            };
            let after = after.trim_start();
            let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'')
            else {
                return false;
            };
            let Some(value_end) = after[1..].find(quote) else {
                return false;
            };
            return after[1..1 + value_end]
                .split_ascii_whitespace()
                .any(|class| class == "code");
        }
        search_from = at + "class".len();
    }
    false
}

/// `Regex::replace_all` that keeps `text` as it is when nothing matches.
pub(super) fn replace_all_cow<'a>(
    regex: &Regex,
    text: Cow<'a, str>,
    replacement: impl FnMut(&regex::Captures<'_>) -> String,
) -> Cow<'a, str> {
    match regex.replace_all(&text, replacement) {
        Cow::Borrowed(_) => text,
        Cow::Owned(replaced) => Cow::Owned(replaced),
    }
}

/// Restores the authored leading-slash count of a localized file URL
/// path. Live Wikidot serves an authored `//local--files/...` URL
/// exactly as written, so localization, which only changes the host,
/// must not collapse the path to a single slash.
fn restore_authored_leading_slashes(localized: String, authored_path: &str) -> String {
    let authored = authored_path.len() - authored_path.trim_start_matches('/').len();
    if authored <= 1 {
        return localized;
    }
    let Some(at) = localized.find("/local--") else {
        return localized;
    };
    let mut restored = String::with_capacity(localized.len() + authored - 1);
    restored.push_str(&localized[..at]);
    restored.extend(std::iter::repeat_n('/', authored - 1));
    restored.push_str(&localized[at..]);
    restored
}

/// Whether a `WIKIDOT_LOCAL_FILE_URL_REGEX` match sits in a position
/// whose URL Deepwell localizes. The pattern also matches file URLs
/// that are only the value of another URL's query parameter (a theme
/// link's `theme_url=`, an image proxy's `fname=`) or an image's
/// `alt` text; live Wikidot leaves those authored values exactly as
/// written. The one nested position that is localized is a
/// styleFrame URL's own query, whose theme parameter is consumed by
/// the frame itself.
fn local_file_url_match_is_localizable(
    html: &str,
    captures: &regex::Captures<'_>,
) -> bool {
    let whole = captures.get(0).expect("whole match exists");
    let before = &html[..whole.start()];
    match &captures["quote"] {
        "=" | "&" | "?" => {
            // The match is a query value. It belongs to an enclosing
            // attribute value only when a quote opened that value
            // earlier in the same tag; with no such quote it is a
            // parameter in wikitext or prose, which keeps localizing.
            let Some(quote_at) = before.rfind(['"', '\'']) else {
                return true;
            };
            let value_prefix = &before[quote_at + 1..];
            if value_prefix.contains('<') || value_prefix.contains('>') {
                return true;
            }
            value_prefix.contains("/styleFrame.html")
        }
        _ => {
            // A quote-delimited value: an `alt` attribute is display
            // text, not a link, so a file URL used as alt text stays
            // as authored.
            let Some(before) = before.trim_end().strip_suffix('=') else {
                return true;
            };
            let name = before
                .trim_end()
                .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                .next()
                .unwrap_or("");
            !name.eq_ignore_ascii_case("alt")
        }
    }
}

impl RenderService {
    /// Borrows `html` when no URL pattern matches it.
    ///
    /// Displayed code blocks are excluded: live Wikidot shows `[[code]]`
    /// contents exactly as written, file URLs included, so rewriting them
    /// would change the visible source (B17). The hosted code store keeps
    /// using `restore_wikidot_code_block_compatibility` on the bare code
    /// text, which contains no rendered code markup and is unaffected.
    pub(in crate::services::render) fn localize_wikidot_local_file_urls<'a>(
        html: &'a str,
        current_site: Option<&SiteModel>,
        config: &Config,
    ) -> Cow<'a, str> {
        let Some(current_site) = current_site else {
            return Cow::Borrowed(html);
        };
        if !LOCALIZABLE_URL_PATH_REGEX.is_match(html) {
            return Cow::Borrowed(html);
        }

        let code_ranges = displayed_code_ranges(html);
        if code_ranges.is_empty() {
            return Self::localize_wikidot_local_file_urls_outside_code(
                html,
                current_site,
                config,
            );
        }

        let mut segments: Vec<Cow<'a, str>> = Vec::new();
        let mut cursor = 0usize;
        for range in &code_ranges {
            segments.push(Self::localize_wikidot_local_file_urls_outside_code(
                &html[cursor..range.start],
                current_site,
                config,
            ));
            segments.push(Cow::Borrowed(&html[range.clone()]));
            cursor = range.end;
        }
        segments.push(Self::localize_wikidot_local_file_urls_outside_code(
            &html[cursor..],
            current_site,
            config,
        ));
        if segments
            .iter()
            .all(|segment| matches!(segment, Cow::Borrowed(_)))
        {
            return Cow::Borrowed(html);
        }
        let mut localized = String::with_capacity(html.len());
        for segment in &segments {
            localized.push_str(segment);
        }
        Cow::Owned(localized)
    }

    fn localize_wikidot_local_file_urls_outside_code<'a>(
        html: &'a str,
        current_site: &SiteModel,
        config: &Config,
    ) -> Cow<'a, str> {
        let html = replace_all_cow(
            &WIKIDOT_LOCAL_FILE_URL_REGEX,
            Cow::Borrowed(html),
            |captures: &regex::Captures<'_>| {
                if !local_file_url_match_is_localizable(html, captures) {
                    return captures.get(0).map_or("", |m| m.as_str()).to_owned();
                }

                let host = &captures["host"];
                // Wikidot serves `//local--code/...` like `/local--code/...`,
                // so the decision uses the single-slash path while the
                // emitted URL keeps the authored slash count.
                let path = format!("/{}", captures["path"].trim_start_matches('/'));
                let Some(localized) = Self::localized_wikidot_local_file_url(
                    host,
                    &path,
                    current_site,
                    config,
                ) else {
                    return captures.get(0).map_or("", |m| m.as_str()).to_owned();
                };
                let localized =
                    restore_authored_leading_slashes(localized, &captures["path"]);

                format!("{}{}", &captures["quote"], localized)
            },
        );

        let html = replace_all_cow(
            &WIKIDOT_LOCAL_FILE_CSS_URL_REGEX,
            html,
            |captures: &regex::Captures<'_>| {
                let host = &captures["host"];
                let path = format!("/{}", captures["path"].trim_start_matches('/'));
                let Some(localized) = Self::localized_wikidot_local_file_url(
                    host,
                    &path,
                    current_site,
                    config,
                ) else {
                    return captures.get(0).map_or("", |m| m.as_str()).to_owned();
                };

                let localized =
                    restore_authored_leading_slashes(localized, &captures["path"]);

                format!("{}{}", &captures["prefix"], localized)
            },
        );

        let html = replace_all_cow(
            &WIKIDOT_STYLE_ATTR_URL_REGEX,
            html,
            |captures: &regex::Captures<'_>| {
                let content = WIKIDOT_STYLE_ATTR_ENTITY_URL_REGEX
                    .replace_all(&captures["content"], |inner: &regex::Captures<'_>| {
                        let host = &inner["host"];
                        let path = format!("/{}", inner["path"].trim_start_matches('/'));
                        let Some(localized) = Self::localized_wikidot_local_file_url(
                            host,
                            &path,
                            current_site,
                            config,
                        ) else {
                            return inner.get(0).map_or("", |m| m.as_str()).to_owned();
                        };

                        let localized =
                            restore_authored_leading_slashes(localized, &inner["path"]);

                        format!("url({}{}{})", &inner["open"], localized, &inner["close"])
                    })
                    .into_owned();

                format!("style=\"{content}\"")
            },
        );

        let html = replace_all_cow(
            &WIKIDOT_RELATIVE_RESIZED_IMAGE_LINK_REGEX,
            html,
            |captures: &regex::Captures<'_>| {
                let href = localized_files_url(
                    config,
                    current_site.slug.as_str(),
                    &captures["href"],
                );
                let src = localized_files_url(
                    config,
                    current_site.slug.as_str(),
                    &captures["src"],
                );
                format!(r#"<a href="{href}"><img{}src="{src}""#, &captures["before"])
            },
        );

        let html = replace_all_cow(
            &WIKIDOT_RELATIVE_IMAGE_SRC_REGEX,
            html,
            |captures: &regex::Captures<'_>| {
                let src = localized_files_url(
                    config,
                    current_site.slug.as_str(),
                    &captures["src"],
                );
                format!(r#"<img{}src="{src}""#, &captures["before"])
            },
        );

        local_code_urls::localize_wikidot_page_code_css_urls(html, current_site, config)
    }

    pub(in crate::services::render) fn localize_wikidot_local_file_urls_in_place(
        html: &mut String,
        current_site: Option<&SiteModel>,
        config: &Config,
    ) {
        if let Cow::Owned(localized) =
            Self::localize_wikidot_local_file_urls(html, current_site, config)
        {
            *html = localized;
        }
    }

    pub(in crate::services::render) fn localize_wikidot_generated_styles(
        styles: &mut [String],
        current_site: Option<&SiteModel>,
        config: &Config,
    ) {
        for style in styles {
            Self::localize_wikidot_local_file_urls_in_place(style, current_site, config);
        }
    }

    pub(in crate::services::render) fn localize_wikidot_render_output_file_urls(
        body: &mut String,
        styles: &mut [String],
        current_site: Option<&SiteModel>,
        config: &Config,
    ) {
        Self::localize_wikidot_local_file_urls_in_place(body, current_site, config);
        Self::localize_wikidot_generated_styles(styles, current_site, config);
    }

    pub(in crate::services::render) fn localize_single_wikidot_local_file_url(
        url: &str,
        current_site: &SiteModel,
        config: &Config,
    ) -> Option<String> {
        let captures = WIKIDOT_BARE_LOCAL_FILE_URL_REGEX.captures(url)?;
        let host = &captures["host"];
        let path = format!("/{}", captures["path"].trim_start_matches('/'));
        let localized =
            Self::localized_wikidot_local_file_url(host, &path, current_site, config)?;
        Some(restore_authored_leading_slashes(
            localized,
            &captures["path"],
        ))
    }

    pub(in crate::services::render) fn localized_wikidot_local_file_url(
        host: &str,
        path: &str,
        current_site: &SiteModel,
        config: &Config,
    ) -> Option<String> {
        let site_slug = local_file_host_site_slug(host, config)?;
        if site_accepts_wikidot_local_asset_slug(current_site, &site_slug) {
            return Some(localized_files_url(
                config,
                current_site.slug.as_str(),
                path,
            ));
        }
        if site_accepts_cross_site_wdfiles_local_file(current_site, host, path) {
            if cross_site_local_file_is_held(path) {
                return Some(localized_files_url(
                    config,
                    current_site.slug.as_str(),
                    path,
                ));
            }
            return None;
        }
        if local_lab_has_reserved_scp_asset_mirror(config, &site_slug) {
            return Some(localized_files_url(config, site_slug.as_str(), path));
        }
        direct_wdfiles_local_file_url(host, path)
    }

    pub(in crate::services::render) async fn load_cross_site_imported_files(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        wikitext: &str,
    ) -> Result<CrossSiteImportedFiles> {
        let keys =
            collect_cross_site_wdfiles_attachment_keys(wikitext, site.slug.as_str());
        let present =
            FileService::active_attachment_keys(ctx, site.site_id, &keys).await?;
        let mut files = CrossSiteImportedFiles::default();
        for (page, name) in present {
            files.insert(&page, &name);
        }
        Ok(files)
    }
}

pub(in crate::services::render) fn site_matches_wikidot_slug(
    site: &SiteModel,
    site_slug: &str,
) -> bool {
    if site.slug.eq_ignore_ascii_case(site_slug) {
        return true;
    }

    let Some(preferred_domain) = site.preferred_domain.as_deref() else {
        return false;
    };

    preferred_domain_matches_wikidot_slug(preferred_domain, site_slug)
}

pub(in crate::services::render) fn site_accepts_wikidot_local_asset_slug(
    site: &SiteModel,
    site_slug: &str,
) -> bool {
    site_matches_wikidot_slug(site, site_slug)
        || corpus_site_slug_matches_wikidot_slug(site, site_slug)
        || translated_scp_site_uses_scp_wiki_source_assets(site, site_slug)
}

pub(in crate::services::render) fn localized_files_url(
    config: &Config,
    site_slug: &str,
    path: &str,
) -> String {
    format!(
        "https://{}{}",
        DomainService::get_files_authority(config, site_slug),
        path,
    )
}

pub(in crate::services::render) fn site_accepts_cross_site_wdfiles_local_file(
    site: &SiteModel,
    host: &str,
    path: &str,
) -> bool {
    if !path.starts_with("/local--files/") {
        return false;
    }

    if is_wikidot_www_host(host) {
        return false;
    }

    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    host.ends_with(".wdfiles.com") && site_is_wikidot_local_asset_mirror(site)
}

pub(in crate::services::render) fn local_lab_has_reserved_scp_asset_mirror(
    config: &Config,
    site_slug: &str,
) -> bool {
    config
        .files_domain_no_dot
        .to_ascii_lowercase()
        .ends_with(".localhost")
        && matches!(
            site_slug.to_ascii_lowercase().as_str(),
            "scp-wiki"
                | "scp-jp"
                | "scpko"
                | "scp-wiki-cn"
                | "etinjat"
                | "evernight-aquarium"
                | "scp-int"
        )
}

pub(in crate::services::render) fn site_is_wikidot_local_asset_mirror(
    site: &SiteModel,
) -> bool {
    site.from_wikidot
        || site.slug.eq_ignore_ascii_case("scp-wiki")
        || site
            .preferred_domain
            .as_deref()
            .and_then(preferred_domain_wikidot_slug)
            .is_some()
}

pub(in crate::services::render) fn corpus_site_slug_matches_wikidot_slug(
    site: &SiteModel,
    site_slug: &str,
) -> bool {
    if !site.from_wikidot {
        return false;
    }

    let site_slug = site_slug.to_ascii_lowercase();
    let slug = site.slug.to_ascii_lowercase();
    let Some(remainder) = slug.strip_prefix(&format!("{site_slug}-")) else {
        return false;
    };

    remainder == "corpus"
        || remainder.starts_with("corpus-")
        || remainder.contains("-corpus-")
}

pub(in crate::services::render) fn translated_scp_site_uses_scp_wiki_source_assets(
    site: &SiteModel,
    site_slug: &str,
) -> bool {
    if !site_slug.eq_ignore_ascii_case("scp-wiki")
        || site.locale.eq_ignore_ascii_case("en")
    {
        return false;
    }

    let Some(preferred_domain) = site.preferred_domain.as_deref() else {
        return false;
    };
    let Some(preferred_slug) = preferred_domain_wikidot_slug(preferred_domain) else {
        return false;
    };

    !preferred_slug.eq_ignore_ascii_case("scp-wiki") && preferred_slug.starts_with("scp")
}

pub(in crate::services::render) fn preferred_domain_matches_wikidot_slug(
    preferred_domain: &str,
    site_slug: &str,
) -> bool {
    let Some(host) = preferred_domain_host(preferred_domain) else {
        return false;
    };

    if host.eq_ignore_ascii_case(site_slug) {
        return true;
    }

    let Some(wikidot_slug) = host.strip_suffix(".wikidot.com") else {
        return false;
    };

    wikidot_slug.eq_ignore_ascii_case(site_slug)
}

#[cfg(test)]
mod tests {
    use super::super::tests::wikidot_site;
    use super::*;

    const LOCALIZED_URLS: &[(&str, &str)] = &[
        (
            r#"<img src="https://scp-wiki.wdfiles.com/local--files/a/b.png">"#,
            r#"<img src="https://scp-wiki.wjfiles.com/local--files/a/b.png">"#,
        ),
        (
            "x{y:URL(https://scp-wiki.wdfiles.com/LOCAL--FILES/a/b.png)}",
            "x{y:URL(https://scp-wiki.wjfiles.com/LOCAL--FILES/a/b.png)}",
        ),
        (
            r#"<p style="x:url(&#39;https://scp-wiki.wdfiles.com/local--files/a/b.png&#39;)">"#,
            r#"<p style="x:url(&#39;https://scp-wiki.wjfiles.com/local--files/a/b.png&#39;)">"#,
        ),
        (
            r#"<a href="/local--files/a/b.png"><img src="/local--resized-images/a/b.png/small.jpg">"#,
            r#"<a href="https://scp-wiki.wjfiles.com/local--files/a/b.png"><img src="https://scp-wiki.wjfiles.com/local--resized-images/a/b.png/small.jpg">"#,
        ),
        (
            r#"<img alt="" src="/local--files/a/b.png">"#,
            r#"<img alt="" src="https://scp-wiki.wjfiles.com/local--files/a/b.png">"#,
        ),
        (
            "@import url(https://scp-wiki.wikidot.com/theme:x/CODE/1);",
            "@import url(https://scp-wiki.wjfiles.com/local--code/theme%3Ax/1);",
        ),
    ];

    #[test]
    fn slash_restoration_leaves_urls_without_a_local_path_unchanged() {
        // Every production caller localizes a `/local--...` path, so
        // this only pins the defensive contract: a localized URL with
        // no local path segment is returned exactly as given, even
        // when the authored path carried a double slash.
        assert_eq!(
            restore_authored_leading_slashes(
                "https://scp-wiki.wjfiles.com/files/a.png".to_owned(),
                "//local--files/a.png",
            ),
            "https://scp-wiki.wjfiles.com/files/a.png",
        );
    }

    #[test]
    fn every_url_pattern_still_localizes() {
        let site = wikidot_site("scp-wiki", None);
        let config = Config::integration_testing();
        for (source, expected) in LOCALIZED_URLS {
            assert_eq!(
                RenderService::localize_wikidot_local_file_urls(
                    source,
                    Some(&site),
                    &config,
                ),
                *expected,
            );
        }
        let (body, expected): (String, String) = LOCALIZED_URLS.iter().copied().unzip();
        let mut body = body;
        let mut styles = [LOCALIZED_URLS[1].0.to_owned()];
        RenderService::localize_wikidot_render_output_file_urls(
            &mut body,
            &mut styles,
            Some(&site),
            &config,
        );
        assert_eq!(body, expected);
        assert_eq!(styles, [LOCALIZED_URLS[1].1]);
    }

    #[test]
    fn text_without_a_matching_url_is_not_copied() {
        let site = wikidot_site("scp-wiki", None);
        let config = Config::integration_testing();
        for source in [
            "",
            r#"<p style="color:red"><a href="https://scp-wiki.wikidot.com/code">x</a></p>"#,
            "the /local--files/ and /code/ paths as prose",
        ] {
            let localized = RenderService::localize_wikidot_local_file_urls(
                source,
                Some(&site),
                &config,
            );
            assert!(matches!(localized, Cow::Borrowed(text) if text == source));
        }
        let without_site = RenderService::localize_wikidot_local_file_urls(
            LOCALIZED_URLS[0].0,
            None,
            &config,
        );
        assert!(
            matches!(without_site, Cow::Borrowed(text) if text == LOCALIZED_URLS[0].0)
        );
    }
}
