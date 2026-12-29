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

impl RenderService {
    pub(in crate::services::render) fn localize_wikidot_local_file_urls(
        html: &str,
        current_site: Option<&SiteModel>,
        config: &Config,
    ) -> String {
        Self::localize_wikidot_local_file_urls_cow(html, current_site, config)
            .into_owned()
    }

    /// Borrows `html` when no URL pattern matches it.
    fn localize_wikidot_local_file_urls_cow<'a>(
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

        let html = replace_all_cow(
            &WIKIDOT_LOCAL_FILE_URL_REGEX,
            Cow::Borrowed(html),
            |captures: &regex::Captures<'_>| {
                let host = &captures["host"];
                // Wikidot serves `//local--code/...` like `/local--code/...`.
                let path = format!("/{}", captures["path"].trim_start_matches('/'));
                let Some(localized) = Self::localized_wikidot_local_file_url(
                    host,
                    &path,
                    current_site,
                    config,
                ) else {
                    return captures.get(0).map_or("", |m| m.as_str()).to_owned();
                };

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

    fn localize_wikidot_local_file_urls_in_place(
        html: &mut String,
        current_site: Option<&SiteModel>,
        config: &Config,
    ) {
        if let Cow::Owned(localized) =
            Self::localize_wikidot_local_file_urls_cow(html, current_site, config)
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
            let localized = RenderService::localize_wikidot_local_file_urls_cow(
                source,
                Some(&site),
                &config,
            );
            assert!(matches!(localized, Cow::Borrowed(text) if text == source));
        }
        let without_site = RenderService::localize_wikidot_local_file_urls_cow(
            LOCALIZED_URLS[0].0,
            None,
            &config,
        );
        assert!(
            matches!(without_site, Cow::Borrowed(text) if text == LOCALIZED_URLS[0].0)
        );
    }
}
