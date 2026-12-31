use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

static JS_ANCHOR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)<a\b([^>]*?)\bhref\s*=\s*(?:"javascript:;"|'javascript:;')([^>]*)>(.*?)</a>"#,
    )
    .expect("javascript anchor regex")
});

pub fn replace_javascript_anchors_with_buttons<'a>(html: &'a str) -> Cow<'a, str> {
    if !JS_ANCHOR_REGEX.is_match(html) {
        return Cow::Borrowed(html);
    }

    JS_ANCHOR_REGEX.replace_all(html, |caps: &regex::Captures<'_>| {
        let before = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
        let after = caps.get(2).map(|m| m.as_str()).unwrap_or("").trim();
        let inner = caps.get(3).map(|m| m.as_str()).unwrap_or("");

        let mut attrs = Vec::new();
        attrs.push(r#"type="button""#.to_owned());
        if !before.is_empty() {
            attrs.push(before.to_owned());
        }
        if !after.is_empty() {
            attrs.push(after.to_owned());
        }
        format!("<button {}>{inner}</button>", attrs.join(" "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_javascript_anchors_with_semantic_buttons() {
        let html = concat!(
            r#"<a class="collapsible-block-link" href="javascript:;">Show</a>"#,
            r#"<a href="/real-page">Real link</a>"#,
            r#"<a href="javascript:;" id="toc-action">Fold</a>"#,
        );
        let out = replace_javascript_anchors_with_buttons(html);
        assert!(out.contains(
            r#"<button type="button" class="collapsible-block-link">Show</button>"#
        ));
        assert!(out.contains(r#"<a href="/real-page">Real link</a>"#));
        assert!(out.contains(r#"<button type="button" id="toc-action">Fold</button>"#));
        assert!(!out.contains("javascript:;"));
    }

    #[test]
    fn borrows_html_without_javascript_anchors() {
        let html = r#"<a href="/real-page">Real link</a>"#;
        assert!(matches!(
            replace_javascript_anchors_with_buttons(html),
            Cow::Borrowed(value) if value == html
        ));
    }
}
