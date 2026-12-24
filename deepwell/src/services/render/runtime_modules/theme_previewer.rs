use super::{
    LiteralRegionIndex, STATIC_ACCOUNT_MODULE_REGEX, WikidotModuleArgumentValueKind,
    wikidot_module_arguments,
};
use crate::services::render::url_arguments::UrlArgumentPair;
use crate::services::settings::ThemeSetting;
use std::fmt::Write;
use std::sync::LazyLock;

pub(in crate::services::render) fn is_theme_previewer_no_ui_head(head: &str) -> bool {
    let Some(arguments) = wikidot_module_arguments(head) else {
        return false;
    };
    arguments.len() == 1
        && arguments[0].key == "noUi"
        && arguments[0].op == "="
        && arguments[0].value_kind == WikidotModuleArgumentValueKind::DoubleQuoted
        && arguments[0].value == "true"
}

pub(crate) fn has_theme_previewer_no_ui(wikitext: &str) -> bool {
    if !STATIC_ACCOUNT_MODULE_REGEX.is_match(wikitext) {
        return false;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(wikitext);
    STATIC_ACCOUNT_MODULE_REGEX
        .captures_iter(wikitext)
        .any(|captures| {
            let matched = captures
                .get(0)
                .expect("a static account module capture always has a complete match");
            if literal_regions.contains(matched.start()) {
                return false;
            }
            if !captures
                .name("name")
                .is_some_and(|name| name.as_str().eq_ignore_ascii_case("ThemePreviewer"))
            {
                return false;
            }
            let Some(head) = captures.name("head").map(|head| head.as_str()) else {
                return false;
            };
            is_theme_previewer_no_ui_head(head)
        })
}

/// The observable effect of an executing `[[module ThemePreviewer]]`
/// whose head carries `noUi="true"` together with a `theme_url`.
///
/// Live Wikidot renders no body output and no UI for this shape; instead
/// the module's theme_url replaces the page's theme stylesheet import
/// (verified on sigma10-jp-test: the blank form emits `@import url( );`
/// in the theme slot, and the CN theme samples emit
/// `@import url(<theme_url>)` there). A whitespace-only theme_url
/// blanks the theme import entirely.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::services::render) enum ThemePreviewerDirective {
    Blank,
    Url(String),
}

pub(in crate::services::render) fn theme_previewer_directive(
    wikitext: &str,
) -> Option<ThemePreviewerDirective> {
    if !STATIC_ACCOUNT_MODULE_REGEX.is_match(wikitext) {
        return None;
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_module_recognition(wikitext);
    STATIC_ACCOUNT_MODULE_REGEX
        .captures_iter(wikitext)
        .filter_map(|captures| {
            let matched = captures.get(0).expect("module capture has complete match");
            if literal_regions.contains(matched.start()) {
                return None;
            }
            if !captures
                .name("name")
                .is_some_and(|name| name.as_str().eq_ignore_ascii_case("ThemePreviewer"))
            {
                return None;
            }
            captures
                .name("head")
                .and_then(|head| theme_previewer_directive_head(head.as_str()))
        })
        .next()
}

pub(in crate::services::render) fn theme_previewer_directive_head(
    head: &str,
) -> Option<ThemePreviewerDirective> {
    let arguments = wikidot_module_arguments(head)?;
    if arguments.len() != 2 {
        return None;
    }
    let no_ui = arguments.iter().any(|argument| {
        argument.key == "noUi"
            && argument.op == "="
            && argument.value_kind == WikidotModuleArgumentValueKind::DoubleQuoted
            && argument.value == "true"
    });
    let theme_url = arguments.iter().find_map(|argument| {
        (argument.key == "theme_url"
            && argument.op == "="
            && argument.value_kind == WikidotModuleArgumentValueKind::DoubleQuoted)
            .then_some(argument.value)
    });
    if !no_ui {
        return None;
    }
    let theme_url = theme_url?;
    if theme_url.trim().is_empty() {
        Some(ThemePreviewerDirective::Blank)
    } else {
        Some(ThemePreviewerDirective::Url(theme_url.to_owned()))
    }
}

pub(in crate::services::render) fn has_theme_previewer_blank(wikitext: &str) -> bool {
    matches!(
        theme_previewer_directive(wikitext),
        Some(ThemePreviewerDirective::Blank)
    )
}

pub(in crate::services::render) fn theme_previewer_url(wikitext: &str) -> Option<String> {
    match theme_previewer_directive(wikitext) {
        Some(ThemePreviewerDirective::Url(url)) => Some(url),
        _ => None,
    }
}

const BUILT_IN_THEMES: &[(i64, &str)] = &[
    (6651, "Basic"),
    (6258, "Bloo"),
    (6650, "Bloo - no side bar"),
    (25, "Cappuccino"),
    (26, "Cappuccino - side bar on right"),
    (2, "Clean"),
    (3, "Clean - no side bar"),
    (56, "Co"),
    (121, "Co - no side bar"),
    (5, "Flannel"),
    (9, "Flannel Nature"),
    (10, "Flannel Nature - no side bar"),
    (6, "Flannel - no side bar"),
    (7, "Flannel Ocean"),
    (8, "Flannel Ocean - no side bar"),
    (57, "Flower Blossom"),
    (75, "Flower Blossom - no side bar"),
    (54, "Gila"),
    (55, "Gila - no side bar"),
    (58, "Localize"),
    (59, "Localize - no side bar"),
    (2439, "Shiny"),
    (2440, "Shiny - no side bar"),
    (2437, "Webbish"),
    (2438, "Webbish - no side bar"),
    (122, "Webbish (older)"),
    (123, "Webbish (older) - no side bar"),
];

static THEME_SELECTOR: LazyLock<String> = LazyLock::new(|| theme_selector(None));

pub(super) static THEME_SELECTOR_SLOT: LazyLock<String> = LazyLock::new(|| {
    format!(
        r#"<div data-wj-theme-previewer="{}"></div>"#,
        uuid::Uuid::new_v4().as_simple()
    )
});

pub(in crate::services::render) fn resolve_theme_previewers(
    body: &mut String,
    page_preview: bool,
    nested: bool,
) {
    if !nested && body.contains(THEME_SELECTOR_SLOT.as_str()) {
        let replacement = if page_preview {
            super::THEME_PREVIEWER_PREVIEW_ERROR_HTML
        } else {
            THEME_SELECTOR.as_str()
        };
        *body = body.replace(THEME_SELECTOR_SLOT.as_str(), replacement);
    }
}

fn theme_selector(selected: Option<i64>) -> String {
    let mut html = String::from(
        r#"<div style="text-align: center">
	<form action="javascript:;">
		<select class="select"
			onchange="window.location.href=window.location.href.replace(/\?.*$/, '').replace(/\/*(theme_id\/[0-9]*\/*)?$/, '/theme_id/'+this.value).replace(/\/theme_id\/$/, '');">"#,
    );
    html.push_str("\n            ");
    for &(id, label) in BUILT_IN_THEMES {
        let attribute = if selected == Some(id) {
            r#"selected="selected""#
        } else {
            ""
        };
        html.push_str("\t\t\t\t\t\t\t");
        writeln!(html, r#"<option {attribute} value="{id}">{label}</option>"#).unwrap();
    }
    html.push_str("\t\t\t\t\t</select>\n\t</form>\n</div>");
    html
}

pub(crate) fn apply_theme_previewer(
    html: &mut String,
    theme: &mut ThemeSetting,
    arguments: &[UrlArgumentPair],
) {
    if !html.contains(THEME_SELECTOR.as_str()) {
        return;
    }
    let requested = arguments
        .iter()
        .rfind(|arg| arg.name == "theme_id")
        .and_then(|arg| arg.value.as_deref());
    let replacement = match requested {
        Some(raw) => {
            if let Ok(id) = raw.parse::<i64>()
                && BUILT_IN_THEMES.iter().any(|&(known, _)| id == known)
            {
                *theme = ThemeSetting::BuiltIn { id };
                theme_selector(Some(id))
            } else {
                r#"<div class="error-block">Could not select that theme</div>"#.to_owned()
            }
        }
        None => match theme {
            ThemeSetting::BuiltIn { id } => theme_selector(Some(*id)),
            _ => return,
        },
    };
    *html = html.replace(THEME_SELECTOR.as_str(), &replacement);
}

#[cfg(test)]
mod selector_tests {
    use super::super::{CompatHtmlFragments, RenderService};
    use super::*;
    use crate::services::render::{CorpusRenderScope, CorpusRenderTrace};

    #[test]
    fn nested_theme_previewer_waits_for_the_outer_page() {
        let slot = RenderService::render_static_account_module("ThemePreviewer", false);
        let mut fragments = CompatHtmlFragments::new("");
        let backlinks = fragments
            .push_block_html(r#"<div class="backlinks-module-box"></div>"#.to_owned());
        let mut nested =
            format!("{slot}<p>THEME_END<br />BACKLINKS_START{backlinks}</p>");
        RenderService::finish_body(&mut nested, false, true, None);
        assert!(!nested.contains("<select"));
        let restored = fragments.restore(&nested);
        assert!(restored.contains("backlinks-module-box"));
        for preview in [false, true] {
            let mut body = restored.clone();
            let trace = CorpusRenderTrace::new();
            RenderService::finish_body(
                &mut body,
                preview,
                false,
                Some((&trace, CorpusRenderScope::Body)),
            );
            assert_eq!(
                trace.snapshot().dimensions["output_bytes"],
                body.len() as u64
            );
            assert_eq!(body.contains("Preview mode error"), preview);
            assert_eq!(body.contains("<select"), !preview);
            assert!(!body.contains(slot));
            assert!(body.contains("backlinks-module-box"));
        }
    }

    #[test]
    fn saved_selector_uses_the_requested_theme_only_on_its_own_page() {
        for (value, name) in [("6651", "Basic"), ("25", "Cappuccino")] {
            let args = [UrlArgumentPair {
                name: "theme_id".into(),
                value: Some(value.into()),
            }];
            let mut theme = ThemeSetting::default();
            let mut unrelated = String::from("ordinary page");
            apply_theme_previewer(&mut unrelated, &mut theme, &args);
            assert_eq!(theme, ThemeSetting::default());
            let mut body = THEME_SELECTOR.clone();
            apply_theme_previewer(&mut body, &mut theme, &args);
            assert!(body.contains(&format!(
                r#"<option selected="selected" value="{value}">{name}</option>"#
            )));
            assert_eq!(
                theme,
                ThemeSetting::BuiltIn {
                    id: value.parse().unwrap()
                }
            );
        }
        let mut theme = ThemeSetting::BuiltIn { id: 25 };
        let mut body = THEME_SELECTOR.clone();
        apply_theme_previewer(&mut body, &mut theme, &[]);
        assert!(
            body.contains(
                r#"<option selected="selected" value="25">Cappuccino</option>"#
            )
        );
        let mut body = THEME_SELECTOR.clone();
        apply_theme_previewer(
            &mut body,
            &mut theme,
            &[UrlArgumentPair {
                name: "theme_id".into(),
                value: Some("999999999".into()),
            }],
        );
        assert_eq!(
            body,
            r#"<div class="error-block">Could not select that theme</div>"#
        );
        assert_eq!(theme, ThemeSetting::BuiltIn { id: 25 });
    }
}
