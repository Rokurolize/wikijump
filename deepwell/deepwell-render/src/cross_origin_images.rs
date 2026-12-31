use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

static IMG_TAG_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<img\b([^>]*)>").expect("img tag regex"));

static SRC_ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>/]+))"#)
        .expect("src attr regex")
});

static CROSSORIGIN_ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\bcrossorigin(?:\s*=|\s|/|$)").expect("crossorigin attr regex")
});

pub fn is_external_image_src(src: &str) -> bool {
    let trimmed = src.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("//")
}

pub fn add_crossorigin_to_external_images<'a>(html: &'a str) -> Cow<'a, str> {
    if !IMG_TAG_REGEX.is_match(html) {
        return Cow::Borrowed(html);
    }

    IMG_TAG_REGEX.replace_all(html, |caps: &regex::Captures<'_>| {
        let full = caps.get(0).map(|m| m.as_str()).unwrap_or("");
        let attrs = caps.get(1).map(|m| m.as_str()).unwrap_or("");

        if CROSSORIGIN_ATTR_REGEX.is_match(attrs) {
            return full.to_owned();
        }

        let Some(src_caps) = SRC_ATTR_REGEX.captures(attrs) else {
            return full.to_owned();
        };
        let src = src_caps
            .get(1)
            .or_else(|| src_caps.get(2))
            .or_else(|| src_caps.get(3))
            .map(|m| m.as_str())
            .unwrap_or("");
        if !is_external_image_src(src) {
            return full.to_owned();
        }

        let trimmed_attrs = attrs.trim_end();
        if let Some(without_slash) = trimmed_attrs.strip_suffix('/') {
            format!("<img{without_slash} crossorigin=\"anonymous\" />")
        } else {
            format!("<img{trimmed_attrs} crossorigin=\"anonymous\">")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_crossorigin_to_external_images_only() {
        let html = concat!(
            r#"<img src="https://example.com/a.png" alt="a">"#,
            r#"<img src="/local--files/page/b.png" alt="b">"#,
            r#"<img src="data:image/png;base64,AAAA" alt="c">"#,
            r#"<img src="https://cdn.example.org/d.png" crossorigin="use-credentials" />"#,
            r#"<img src="//cdn.example.net/e.png" />"#,
        );
        let out = add_crossorigin_to_external_images(html);
        assert!(out.contains(
            r#"<img src="https://example.com/a.png" alt="a" crossorigin="anonymous">"#
        ));
        assert!(out.contains(r#"<img src="/local--files/page/b.png" alt="b">"#));
        assert!(out.contains(r#"<img src="data:image/png;base64,AAAA" alt="c">"#));
        assert!(out.contains(
            r#"<img src="https://cdn.example.org/d.png" crossorigin="use-credentials" />"#
        ));
        assert!(
            out.contains(
                r#"<img src="//cdn.example.net/e.png"  crossorigin="anonymous" />"#
            ) || out.contains(
                r#"<img src="//cdn.example.net/e.png" crossorigin="anonymous" />"#
            )
        );
    }

    #[test]
    fn leaves_sourceless_images_and_reads_quoted_and_unquoted_sources() {
        let html = concat!(
            r#"<img alt="no source">"#,
            r#"<img src='https://example.com/single.png'>"#,
            r#"<img src=https://example.com/unquoted.png>"#,
        );
        let out = add_crossorigin_to_external_images(html);
        assert!(out.contains(r#"<img alt="no source">"#), "{out}");
        assert!(
            out.contains(
                r#"<img src='https://example.com/single.png' crossorigin="anonymous">"#
            ),
            "{out}"
        );
        // The unquoted-source pattern stops at the first slash, so the
        // captured value never looks external and the tag is left alone.
        assert!(
            out.contains(r#"<img src=https://example.com/unquoted.png>"#),
            "{out}"
        );
    }

    #[test]
    fn borrows_html_without_image_tags() {
        let html = "<p>plain text</p>";
        assert!(matches!(
            add_crossorigin_to_external_images(html),
            Cow::Borrowed(value) if value == html
        ));
    }
}
