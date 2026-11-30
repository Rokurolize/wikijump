/*
 * services/render/runtime_modules/ban_search.rs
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

use super::{CompatHtmlFragments, LiteralRegionIndex};
use crate::services::ServiceContext;
use crate::services::render::service::{
    escape_list_pages_html_attr, escape_list_pages_html_text,
    localized_runtime_module_label,
};
use ftml::settings::WikitextSettings;
use regex::Regex;
use std::sync::LazyLock;

const MAX_BAN_SEARCH_MODULES_PER_RENDER: usize = 64;

static BAN_SEARCH_MODULE_LINE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im)^\[\[module[ \t]+bansearch(?:[ \t]+user="([^"\r\n]{1,128})")?[ \t]*\]\][ \t]*(?:\r?$)"#,
    )
    .expect("BanSearch module line expression is valid")
});

static ANY_MODULE_OPEN_LINE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?im)^\[\[module[ \t]+[^\]\r\n]*\]\][ \t]*(?:\r?$)"#)
        .expect("module open line expression is valid")
});

static MODULE_CLOSE_LINE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?im)^\[\[/module\]\][ \t]*(?:\r?$)"#)
        .expect("module close line expression is valid")
});

fn has_direct_module_body(wikitext: &str, start: usize) -> bool {
    let mut depth = 0usize;
    for line in wikitext[start..].split_inclusive('\n') {
        if MODULE_CLOSE_LINE_REGEX.is_match(line) {
            if depth == 0 {
                return true;
            }
            depth -= 1;
        } else if ANY_MODULE_OPEN_LINE_REGEX.is_match(line) {
            depth += 1;
        }
    }
    false
}

pub(in crate::services::render) fn expand_ban_search_modules(
    ctx: &ServiceContext<'_>,
    wikitext: String,
    settings: &WikitextSettings,
    language: &str,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    if !settings.enable_page_syntax {
        return wikitext;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(&wikitext);
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    let mut modules = 0usize;

    for captures in BAN_SEARCH_MODULE_LINE_REGEX.captures_iter(&wikitext) {
        let matched = captures
            .get(0)
            .expect("a BanSearch module capture always has a complete match");
        if literal_regions.contains(matched.start()) {
            continue;
        }
        modules += 1;
        if modules > MAX_BAN_SEARCH_MODULES_PER_RENDER {
            break;
        }
        if has_direct_module_body(&wikitext, matched.end()) {
            continue;
        }
        let prefill = captures.get(1).map(|value| value.as_str()).unwrap_or("");
        output.push_str(&wikitext[cursor..matched.start()]);
        output.push_str(
            &compat_html.push_block_html(render_ban_search_form(ctx, language, prefill)),
        );
        cursor = matched.end();
    }

    if cursor == 0 {
        return wikitext;
    }
    output.push_str(&wikitext[cursor..]);
    output
}

fn render_ban_search_form(
    ctx: &ServiceContext<'_>,
    language: &str,
    prefill: &str,
) -> String {
    let user_label = localized_runtime_module_label(
        ctx,
        language,
        "wiki-page-module-ban-search-user-label",
        "User",
    );
    let submit_label = localized_runtime_module_label(
        ctx,
        language,
        "wiki-page-module-ban-search-submit",
        "Check user",
    );
    let description = localized_runtime_module_label(
        ctx,
        language,
        "wiki-page-module-ban-search-description",
        "Check whether one user is a member, guest, or banned on this site.",
    );
    format!(
        concat!(
            r#"<div class="ban-search-module"><form class="ban-search-form" action="/ajax-module-connector.php" method="post">"#,
            r#"<input type="hidden" name="moduleName" value="moderation/BanSearchModule"/>"#,
            r#"<p class="ban-search-description">{description}</p>"#,
            r#"<label><span>{user_label}</span> <input type="text" name="user" value="{prefill}" maxlength="128" autocomplete="off" required/></label> "#,
            r#"<button type="submit">{submit_label}</button>"#,
            r#"<div class="ban-search-result" aria-live="polite" hidden></div>"#,
            "</form></div>",
        ),
        description = escape_list_pages_html_text(&description),
        user_label = escape_list_pages_html_text(&user_label),
        submit_label = escape_list_pages_html_text(&submit_label),
        prefill = escape_list_pages_html_attr(prefill),
    )
}
