/*
 * services/render/site_utility_modules.rs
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

mod admin_read_models;

use std::borrow::Cow;
use std::cell::LazyCell;
use std::sync::LazyLock;

use ftml::data::PageInfo;
use ftml::settings::WikitextSettings;
use ftml::tree::{
    AnchorTarget, AttributeMap, Container, ContainerType, DefinitionListItem, Element,
    LinkLabel, LinkLocation, LinkType, ListItem, Module, SyntaxTree,
};
use regex::Regex;

use self::admin_read_models::MANAGE_SITE_ADMIN_HTML;
use super::compat::CompatHtmlFragments;
use super::literal_regions::LiteralRegionIndex;
use super::module_arguments::wikidot_module_arguments;
use super::service::{escape_list_pages_html_attr, escape_list_pages_html_text};
use crate::error::prelude::Result;
use crate::services::ServiceContext;
use crate::services::category::CategoryService;
use crate::services::page_move_history::{PageMoveHistoryEntry, PageMoveHistoryService};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::relation::{GetSiteMember, RelationService};
use crate::types::{Action, Permission, Reference, Resource};
use crate::utils::{get_category_name, trim_default};
use time::format_description::well_known::Rfc3339;
use wikidot_normalize::normalize;

const CLONE_ANONYMOUS_HTML: &str =
    r#"<div class="error-block">You should be logged in to clone a site.</div>"#;
const MANAGE_SITE_ANONYMOUS_HTML: &str = concat!(
    r#"<div class="row-fluid">"#,
    "\n\t",
    r#"<div class="span3 offset1">"#,
    "\n\t\t",
    r#"<div class="homer">"#,
    "\n\t\t",
    r#"<img src="/common--images/404_homer.png">"#,
    "\n\t\t</div>\n\t</div>\n\t",
    r#"<div class="span7">"#,
    "\n\t\t<h1>Doh!</h1>\n",
    "\t\t<h3>You're not signed in or you are not an administrator of this Wiki.</h3>\n",
    "\t\t\t\t",
    r#"<div class="form-actions">"#,
    "\n\t\t\t",
    r#"<a href="javascript:;" class="btn btn-primary btn-large" onclick="WIKIDOT.page.listeners.loginClick(event)">Sign in</a>"#,
    "\n\t\t</div>\n\t\t\t</div>\n</div>",
);
const MANAGE_SITE_NON_ADMIN_HTML: &str = concat!(
    r#"<div class="row-fluid">"#,
    "\n\t",
    r#"<div class="span3 offset1">"#,
    "\n\t\t",
    r#"<div class="homer">"#,
    "\n\t\t",
    r#"<img src="/common--images/404_homer.png">"#,
    "\n\t\t</div>\n\t</div>\n\t",
    r#"<div class="span7">"#,
    "\n\t\t<h1>Doh!</h1>\n",
    "\t\t<h3>You're not signed in or you are not an administrator of this Wiki.</h3>\n",
    "\t\t\t</div>\n</div>",
);
const SITE_GRID_EMPTY_MESSAGE: &str = "No sites provided.";
const SITE_GRID_EMPTY_HTML: &str = r#"<div class="error-block">No sites provided.</div>"#;
const MAX_SITE_UTILITY_MODULES_PER_RENDER: usize = 32;

static SITE_UTILITY_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\[\[module[ \t]+(?P<name>Clone|ManageSite|PreviousPages|SiteGrid)\b(?P<head>(?:[^\]"\r\n]+|"[^"\r\n]*")*)\]\]"#,
    )
    .expect("site utility module expression is valid")
});
static MODULE_CLOSE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[/module\]\]").expect("module closing expression is valid")
});
static MANAGE_SITE_TAKEOVER_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?im)^[\t ]*\[\[module[\t ]+ManageSite\b(?P<head>(?:[^\]"\r\n]+|"[^"\r\n]*")*)\]\][\t ]*$"#,
    )
    .expect("ManageSite takeover expression is valid")
});

pub(super) fn wikitext_requires_site_utility_runtime_render(wikitext: &str) -> bool {
    SITE_UTILITY_MODULE_REGEX
        .captures_iter(wikitext)
        .any(|captures| {
            captures.name("name").is_some_and(|name| {
                name.as_str().eq_ignore_ascii_case("Clone")
                    || name.as_str().eq_ignore_ascii_case("ManageSite")
                    || name.as_str().eq_ignore_ascii_case("PreviousPages")
            })
        })
}

/// Whether the saved page is a Wikidot `ManageSite` page.
///
/// Live Wikidot does not render a standalone `[[module ManageSite]]` inline:
/// the module replaces the whole page view with the site-manager document
/// (the anonymous and non-administrator states are the login scaffold). This
/// scan uses the same line-start, standalone, non-literal rules as the module
/// expansion so authored literals never take the page over.
pub(crate) fn wikitext_has_manage_site_page_takeover(wikitext: &str) -> bool {
    let literal_regions =
        LazyCell::new(|| LiteralRegionIndex::new_wikidot_module_recognition(wikitext));
    let last_module_close_start = MODULE_CLOSE_REGEX
        .find_iter(wikitext)
        .last()
        .map(|matched| matched.start());
    MANAGE_SITE_TAKEOVER_MODULE_REGEX
        .captures_iter(wikitext)
        .any(|captures| {
            let matched = captures
                .get(0)
                .expect("a ManageSite takeover capture always has a complete match");
            let head = captures.name("head").map_or("", |head| head.as_str());
            !literal_regions.contains(matched.start())
                && head.trim().is_empty()
                && !opens_module_body(last_module_close_start, matched.end())
        })
}

fn previous_pages_location(page_info: &PageInfo<'_>, head: &str) -> Option<String> {
    let arguments = wikidot_module_arguments(head)?;
    if let Some(value) = arguments
        .iter()
        .rev()
        .find(|argument| argument.key.eq_ignore_ascii_case("page"))
        .map(|argument| argument.value.trim())
    {
        if value.is_empty() {
            return None;
        }
        let mut slug = value.to_owned();
        normalize(&mut slug);
        let slug = trim_default(&slug).to_owned();
        return (!slug.is_empty()).then_some(slug);
    }

    let page = page_info.page.trim();
    if page.is_empty() {
        return None;
    }
    Some(match page_info.category.as_deref() {
        Some(category) => format!("{category}:{page}"),
        None => page.to_owned(),
    })
}

fn render_previous_pages_module_box(entries: &[PageMoveHistoryEntry]) -> String {
    let mut output = String::from(
        "\n        <div class=\"previous-pages-module\">\n            <h1>Pages previously at this location</h1>\n",
    );
    output.push_str(concat!(
        "    <table class=\"form grid\" style=\"margin: 1em auto;\">\n",
        "        <tr>\n",
        "            <th>\n",
        "                Page            </th>\n",
        "            <th>\n",
        "                Moved            </th>\n",
        "        </tr>\n",
    ));
    for entry in entries {
        let moved_at = entry.moved_at.format(&Rfc3339).unwrap_or_default();
        output.push_str(concat!(
            "                    <tr>\n",
            "                <td>\n",
            "                    <a href=\"/",
        ));
        output.push_str(&escape_list_pages_html_attr(&entry.current_slug));
        output.push_str("\">");
        output.push_str(&escape_list_pages_html_text(&entry.current_title));
        output.push_str(r#"</a> <span style="color: #999">("#);
        output.push_str(&escape_list_pages_html_text(&entry.current_slug));
        output.push_str(concat!(
            ")</span>\n",
            "                </td>\n",
            "                <td>\n",
            "                    <time datetime=\"",
        ));
        output.push_str(&escape_list_pages_html_attr(&moved_at));
        output.push_str("\">");
        output.push_str(&escape_list_pages_html_text(&moved_at));
        output.push_str(concat!(
            "</time>\n",
            "                </td>\n",
            "            </tr>\n",
        ));
    }
    output.push_str("            </table>\n    </div> \n");
    output
}

async fn render_previous_pages_module(
    ctx: &ServiceContext<'_>,
    current_site_id: i64,
    viewer_user_id: Option<i64>,
    page_info: &PageInfo<'_>,
    head: &str,
) -> Result<Option<String>> {
    let Some(location) = previous_pages_location(page_info, head) else {
        return Ok(None);
    };
    let category_slug = get_category_name(&location);
    let category = CategoryService::get_optional(
        ctx,
        current_site_id,
        Reference::Slug(Cow::Borrowed(category_slug)),
    )
    .await?;
    let entries = match category {
        Some(category) => {
            let history = PageMoveHistoryService::list_at_location(
                ctx,
                current_site_id,
                category.category_id,
                &location,
                viewer_user_id,
            )
            .await?;
            if history.scan_exceeded {
                return Ok(None);
            }
            history.entries
        }
        None => Vec::new(),
    };
    Ok(Some(render_previous_pages_module_box(&entries)))
}

pub(super) async fn expand_site_utility_modules(
    ctx: &ServiceContext<'_>,
    wikitext: String,
    settings: &WikitextSettings,
    current_site_id: Option<i64>,
    viewer_user_id: Option<i64>,
    page_info: &PageInfo<'_>,
    compat_html: &mut CompatHtmlFragments,
) -> Result<String> {
    if !settings.enable_page_syntax || !SITE_UTILITY_MODULE_REGEX.is_match(&wikitext) {
        return Ok(wikitext);
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(&wikitext);
    let last_module_close_start = MODULE_CLOSE_REGEX
        .find_iter(&wikitext)
        .last()
        .map(|matched| matched.start());
    let requires_admin_gate =
        SITE_UTILITY_MODULE_REGEX
            .captures_iter(&wikitext)
            .any(|captures| {
                let matched = captures
                    .get(0)
                    .expect("a site utility module capture always has a complete match");
                let name = captures
                    .name("name")
                    .expect("a site utility module capture always has a name")
                    .as_str();
                let head = captures.name("head").map_or("", |head| head.as_str());
                !literal_regions.contains(matched.start())
                    && head.trim().is_empty()
                    && !opens_module_body(last_module_close_start, matched.end())
                    && name.eq_ignore_ascii_case("ManageSite")
            });
    let viewer_can_edit_site =
        match (requires_admin_gate, current_site_id, viewer_user_id) {
            (true, Some(site_id), Some(user_id)) => Some(
                PermissionService::check_user_can(
                    ctx,
                    &CheckPermissionContext {
                        user_id: Some(user_id),
                        site_id,
                        page_reference: None,
                    },
                    Permission::new(Resource::Site, Action::Edit)
                        .expect("site edit is a valid permission"),
                )
                .await?,
            ),
            _ => None,
        };

    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0;
    let mut expanded_count = 0;
    let mut previous_pages_member_visible = None;
    for captures in SITE_UTILITY_MODULE_REGEX.captures_iter(&wikitext) {
        let matched = captures
            .get(0)
            .expect("a site utility module capture always has a complete match");
        if literal_regions.contains(matched.start()) {
            continue;
        }
        if expanded_count == MAX_SITE_UTILITY_MODULES_PER_RENDER {
            break;
        }
        let name = captures
            .name("name")
            .expect("a site utility module capture always has a name")
            .as_str();
        let head = captures.name("head").map_or("", |head| head.as_str());
        let is_standalone = head.trim().is_empty()
            && !opens_module_body(last_module_close_start, matched.end());
        let rendered: Option<String> = if name.eq_ignore_ascii_case("Clone") {
            (viewer_user_id.is_none() && head.trim().is_empty())
                .then_some(CLONE_ANONYMOUS_HTML.to_owned())
        } else if name.eq_ignore_ascii_case("ManageSite") {
            match (is_standalone, viewer_user_id, viewer_can_edit_site) {
                (true, None, _) => Some(MANAGE_SITE_ANONYMOUS_HTML.to_owned()),
                (true, Some(_), Some(false)) => {
                    Some(MANAGE_SITE_NON_ADMIN_HTML.to_owned())
                }
                (true, Some(_), Some(true)) => Some(MANAGE_SITE_ADMIN_HTML.to_owned()),
                _ => None,
            }
        } else if name.eq_ignore_ascii_case("PreviousPages") {
            let Some(site_id) = current_site_id else {
                continue;
            };
            let visible = match previous_pages_member_visible {
                Some(visible) => visible,
                None => {
                    let visible = match viewer_user_id {
                        Some(user_id) => {
                            RelationService::site_member_exists(
                                ctx,
                                GetSiteMember { site_id, user_id },
                            )
                            .await?
                        }
                        None => false,
                    };
                    previous_pages_member_visible = Some(visible);
                    visible
                }
            };
            if !visible {
                Some(String::new())
            } else {
                render_previous_pages_module(
                    ctx,
                    site_id,
                    viewer_user_id,
                    page_info,
                    head,
                )
                .await?
            }
        } else {
            debug_assert!(name.eq_ignore_ascii_case("SiteGrid"));
            (head.trim().is_empty()
                && !opens_module_body(last_module_close_start, matched.end()))
            .then_some(SITE_GRID_EMPTY_HTML.to_owned())
        };
        let Some(rendered) = rendered else {
            continue;
        };

        output.push_str(&wikitext[cursor..matched.start()]);
        output.push_str(&compat_html.push_block_html(rendered));
        cursor = matched.end();
        expanded_count += 1;
    }
    if cursor == 0 {
        return Ok(wikitext);
    }
    output.push_str(&wikitext[cursor..]);
    Ok(output)
}

pub(super) fn resolve_typed_root_site_grid_runtime_modules(tree: &mut SyntaxTree<'_>) {
    let mut i = 0;
    while i < tree.elements.len() {
        let is_empty_site_grid = matches!(
            &tree.elements[i],
            Element::Module(module)
                if matches!(
                    module.as_ref(),
                    Module::Runtime {
                        name,
                        arguments,
                        body,
                    } if name.as_ref() == "SiteGrid"
                        && arguments.is_empty()
                        && body.trim().is_empty()
                )
        );
        if !is_empty_site_grid {
            i += 1;
            continue;
        }

        let mut attributes = AttributeMap::new();
        assert!(attributes.insert("class", Cow::Borrowed("error-block")));
        tree.elements[i] = Element::Container(Box::new(Container::new(
            ContainerType::Div,
            vec![Element::Text(Cow::Borrowed(SITE_GRID_EMPTY_MESSAGE))],
            attributes,
        )));
        if tree.elements.get(i + 1).is_some_and(is_stray_module_closer) {
            tree.elements.remove(i + 1);
        }
        i += 1;
    }
}

fn is_stray_module_closer(element: &Element<'_>) -> bool {
    match element {
        Element::Text(text) => text.trim() == "[[/module]]",
        Element::Container(container)
            if container.ctype() == ContainerType::Paragraph =>
        {
            let mut combined = String::new();
            for child in container.elements() {
                match child {
                    Element::Text(text) | Element::Raw(text) => combined.push_str(text),
                    _ => return false,
                }
            }
            combined.trim() == "[[/module]]"
        }
        _ => false,
    }
}

pub(super) fn resolve_unconsumed_wikidot_runtime_modules(tree: &mut SyntaxTree<'_>) {
    resolve_unconsumed_runtime_elements(&mut tree.elements, 0);
    resolve_unconsumed_runtime_elements(&mut tree.table_of_contents, 0);
    for footnote in &mut tree.footnotes {
        resolve_unconsumed_runtime_elements(footnote, 0);
    }
}

fn wikidot_unknown_module_error<'t>(name: Cow<'t, str>) -> Element<'t> {
    let mut attributes = AttributeMap::new();
    assert!(attributes.insert("class", Cow::Borrowed("error-block")));
    let emphasized_name = Element::Container(Box::new(Container::new(
        ContainerType::Italics,
        vec![Element::Text(name)],
        AttributeMap::new(),
    )));
    let documentation_link = Element::Link {
        ltype: LinkType::Direct,
        link: Box::new(LinkLocation::Url(Cow::Borrowed(
            "https://www.wikidot.com/doc:modules",
        ))),
        label: Box::new(LinkLabel::Text(Cow::Borrowed("check available modules"))),
        target: Some(AnchorTarget::NewTab),
    };
    Element::Container(Box::new(Container::new(
        ContainerType::Div,
        vec![
            Element::Text(Cow::Borrowed("[[module ")),
            emphasized_name,
            Element::Text(Cow::Borrowed("]] No such module, please ")),
            documentation_link,
            Element::Text(Cow::Borrowed(" and fix this page.")),
        ],
        attributes,
    )))
}

fn resolve_unconsumed_runtime_elements(elements: &mut [Element<'_>], depth: usize) {
    const MAX_DEPTH: usize = 64;
    if depth > MAX_DEPTH {
        return;
    }
    let next = depth + 1;
    for element in elements {
        match element {
            Element::Module(module) => {
                if let Module::Runtime { name, .. } = module.as_mut() {
                    let module_name = std::mem::replace(name, Cow::Borrowed(""));
                    *element = wikidot_unknown_module_error(module_name);
                }
            }
            Element::Container(container) => {
                let ctype = container.ctype();
                let attributes = container.attributes().clone();
                let placeholder = Container::new(ctype, Vec::new(), attributes.clone());
                let mut children: Vec<Element<'_>> =
                    std::mem::replace(container.as_mut(), placeholder).into();
                resolve_unconsumed_runtime_elements(&mut children, next);
                *container.as_mut() = Container::new(ctype, children, attributes);
            }
            Element::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        resolve_unconsumed_runtime_elements(&mut cell.elements, next);
                    }
                }
            }
            Element::TabView(tabs) => {
                for tab in tabs {
                    resolve_unconsumed_runtime_elements(tab.elements_mut(), next);
                }
            }
            Element::Anchor { elements, .. } => {
                resolve_unconsumed_runtime_elements(elements, next);
            }
            Element::Color(color) => {
                resolve_unconsumed_runtime_elements(&mut color.elements, next);
            }
            Element::Collapsible(collapsible) => {
                resolve_unconsumed_runtime_elements(&mut collapsible.elements, next);
            }
            Element::Include(include) => {
                resolve_unconsumed_runtime_elements(&mut include.elements, next);
            }
            Element::List { items, .. } => {
                for item in items.iter_mut() {
                    match item {
                        ListItem::Elements { elements, .. } => {
                            resolve_unconsumed_runtime_elements(elements, next);
                        }
                        ListItem::SubList { element } => {
                            resolve_unconsumed_runtime_elements(
                                std::slice::from_mut(element.as_mut()),
                                next,
                            );
                        }
                    }
                }
            }
            Element::DefinitionList(items) => {
                for DefinitionListItem {
                    key_elements,
                    value_elements,
                    ..
                } in items
                {
                    resolve_unconsumed_runtime_elements(key_elements, next);
                    resolve_unconsumed_runtime_elements(value_elements, next);
                }
            }
            _ => {}
        }
    }
}

/// Renders the whole-page `ManageSite` document body for a saved page view.
///
/// Live Wikidot replaces the page with the site-manager scaffold; the body is
/// the module output for the current actor (anonymous and non-administrator
/// states render the login/denial scaffold).
pub(crate) async fn render_manage_site_page_html(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    viewer_user_id: Option<i64>,
) -> Result<String> {
    let Some(user_id) = viewer_user_id else {
        return Ok(MANAGE_SITE_ANONYMOUS_HTML.to_owned());
    };
    let viewer_can_edit_site = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: Some(user_id),
            site_id,
            page_reference: None,
        },
        Permission::new(Resource::Site, Action::Edit)
            .expect("site edit is a valid permission"),
    )
    .await?;
    Ok(if viewer_can_edit_site {
        MANAGE_SITE_ADMIN_HTML.to_owned()
    } else {
        MANAGE_SITE_NON_ADMIN_HTML.to_owned()
    })
}

fn opens_module_body(last_close_start: Option<usize>, opening_end: usize) -> bool {
    last_close_start.is_some_and(|close_start| close_start >= opening_end)
}

#[cfg(test)]
mod tests {
    use super::{
        opens_module_body, previous_pages_location, render_previous_pages_module_box,
        wikitext_has_manage_site_page_takeover,
    };
    use crate::services::page_move_history::PageMoveHistoryEntry;
    use ftml::data::PageInfo;
    use std::borrow::Cow;
    use time::OffsetDateTime;

    #[test]
    fn module_body_detection_uses_the_last_close_boundary() {
        assert!(opens_module_body(Some(20), 10));
        assert!(!opens_module_body(Some(10), 20));
        assert!(!opens_module_body(None, 10));
    }

    #[test]
    fn manage_site_takeover_requires_an_executable_standalone_invocation() {
        for source in [
            "[[module ManageSite]]",
            "other page text\n[[module ManageSite]]\ntrailing text",
            "  [[module ManageSite]]  ",
            "[[MODULE managesite]]",
        ] {
            assert!(wikitext_has_manage_site_page_takeover(source), "{source}",);
        }
        for source in [
            "[[module ManageSite foo]]",
            "[[module ManageSite src=\"x\"]]",
            "inline [[module ManageSite]] call",
            "@@[[module ManageSite]]@@",
            "[[code]]\n[[module ManageSite]]\n[[/code]]",
            "[[!-- [[module ManageSite]] --]",
            "[[module ManageSite]]\nbody\n[[/module]]",
        ] {
            assert!(!wikitext_has_manage_site_page_takeover(source), "{source}",);
        }
    }

    #[test]
    fn previous_pages_module_resolves_location_and_renders_moved_entries() {
        let page_info = PageInfo {
            page: Cow::Borrowed("old-tale"),
            category: None,
            site: Cow::Borrowed("scp-wiki"),
            title: Cow::Borrowed("Missing"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        assert_eq!(
            previous_pages_location(&page_info, "").as_deref(),
            Some("old-tale")
        );
        assert_eq!(
            previous_pages_location(&page_info, r#" page="tale:renamed-story""#)
                .as_deref(),
            Some("tale:renamed-story")
        );
        assert_eq!(previous_pages_location(&page_info, r#" page="""#), None);

        let empty_html = render_previous_pages_module_box(&[]);
        assert!(empty_html.contains("previous-pages-module"));

        let entries = vec![PageMoveHistoryEntry {
            page_id: 77,
            moved_at: OffsetDateTime::UNIX_EPOCH,
            current_category_id: 1,
            destination_slug: String::from("new-tale"),
            moved_by_user_id: 5,
            current_slug: String::from("new-tale"),
            current_title: String::from("Renamed Tale"),
            deleted: false,
        }];
        let rendered = render_previous_pages_module_box(&entries);
        assert!(rendered.contains(r#"href="/new-tale""#));
        assert!(rendered.contains("Renamed Tale"));
    }

    #[test]
    fn site_grid_and_unconsumed_runtime_modules_resolve_expected_blocks() {
        use super::{
            SITE_GRID_EMPTY_MESSAGE, resolve_typed_root_site_grid_runtime_modules,
            resolve_unconsumed_wikidot_runtime_modules,
        };
        use ftml::tree::{
            AttributeMap, Container, ContainerType, Element, ListItem, ListType, Module,
        };

        let page_info = PageInfo::dummy();
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let (tree, _) =
            ftml::parse_owned(ftml::tokenize(""), &page_info, &settings).into();
        let mut tree = tree;
        tree.elements = vec![
            Element::Module(Box::new(Module::Runtime {
                name: Cow::Borrowed("SiteGrid"),
                arguments: Vec::new(),
                body: Cow::Borrowed("   "),
            })),
            Element::Module(Box::new(Module::Runtime {
                name: Cow::Borrowed("SiteGrid"),
                arguments: Vec::new(),
                body: Cow::Borrowed("site"),
            })),
            Element::Module(Box::new(Module::Runtime {
                name: Cow::Borrowed("Other"),
                arguments: Vec::new(),
                body: Cow::Borrowed(""),
            })),
            Element::Module(Box::new(Module::Backlinks { page: None })),
        ];

        resolve_typed_root_site_grid_runtime_modules(&mut tree);
        let Element::Container(empty_grid) = &tree.elements[0] else {
            panic!("expected error container, got {:?}", tree.elements[0]);
        };
        assert_eq!(empty_grid.ctype(), ContainerType::Div);
        assert_eq!(
            empty_grid.elements(),
            &[Element::Text(Cow::Borrowed(SITE_GRID_EMPTY_MESSAGE))]
        );
        assert!(matches!(tree.elements[1], Element::Module(_)));
        assert!(matches!(tree.elements[2], Element::Module(_)));
        assert!(matches!(tree.elements[3], Element::Module(_)));

        tree.elements = vec![
            Element::Module(Box::new(Module::Runtime {
                name: Cow::Borrowed("UnknownMod"),
                arguments: Vec::new(),
                body: Cow::Borrowed(""),
            })),
            Element::Container(Box::new(Container::new(
                ContainerType::Paragraph,
                vec![Element::Module(Box::new(Module::Runtime {
                    name: Cow::Borrowed("NestedMod"),
                    arguments: Vec::new(),
                    body: Cow::Borrowed(""),
                }))],
                AttributeMap::new(),
            ))),
            Element::List {
                ltype: ListType::Bullet,
                attributes: AttributeMap::new(),
                items: Box::new(vec![ListItem::Elements {
                    attributes: AttributeMap::new(),
                    elements: Box::new(vec![Element::Module(Box::new(
                        Module::Runtime {
                            name: Cow::Borrowed("ListMod"),
                            arguments: Vec::new(),
                            body: Cow::Borrowed(""),
                        },
                    ))]),
                }]),
                wikidot_explicit_block: false,
                wikidot_unclosed: false,
                wikidot_marker_head_spawn: false,
            },
            Element::Module(Box::new(Module::Backlinks { page: None })),
        ];

        resolve_unconsumed_wikidot_runtime_modules(&mut tree);
        let assert_unknown_module = |element: &Element<'_>, expected: &str| {
            let Element::Container(div) = element else {
                panic!("expected error container, got {element:?}");
            };
            assert_eq!(div.ctype(), ContainerType::Div);
            assert_eq!(
                div.attributes().get().get("class").map(Cow::as_ref),
                Some("error-block")
            );
            let rendered = format!("{div:?}");
            assert!(rendered.contains("[[module "), "{rendered}");
            assert!(rendered.contains(expected), "{rendered}");
            assert!(
                rendered.contains("https://www.wikidot.com/doc:modules"),
                "{rendered}"
            );
        };
        assert_unknown_module(&tree.elements[0], "UnknownMod");
        let Element::Container(paragraph) = &tree.elements[1] else {
            panic!("expected paragraph");
        };
        assert_unknown_module(&paragraph.elements()[0], "NestedMod");
        let Element::List { items, .. } = &tree.elements[2] else {
            panic!("expected list");
        };
        let ListItem::Elements { elements, .. } = &items[0] else {
            panic!("expected list elements");
        };
        assert_unknown_module(&elements[0], "ListMod");
        assert!(matches!(
            &tree.elements[3],
            Element::Module(module)
                if matches!(module.as_ref(), Module::Backlinks { page: None })
        ));
    }
}
