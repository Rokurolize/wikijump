use super::compat::CompatHtmlFragments;
use super::list_pages::list_pages_plain_text;
use super::module_tokens::{literals_for_source_modules, scan_source_modules};

pub const WORDS_PER_MINUTE: f64 = 200.0;
pub const CJK_CHARS_PER_MINUTE: f64 = 500.0;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArticleLengthEstimate {
    pub word_count: u32,
    pub cjk_char_count: u32,
    pub estimated_reading_minutes: u32,
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
    )
}

pub fn estimate_article_length(html: &str) -> ArticleLengthEstimate {
    let plain = list_pages_plain_text(html);
    let mut cjk_chars: u32 = 0;
    let mut non_cjk_buf = String::with_capacity(plain.len());

    for ch in plain.chars() {
        if is_cjk_char(ch) {
            cjk_chars = cjk_chars.saturating_add(1);
            non_cjk_buf.push(' ');
        } else {
            non_cjk_buf.push(ch);
        }
    }

    let word_count = non_cjk_buf
        .split_whitespace()
        .filter(|token| token.chars().any(char::is_alphanumeric))
        .count() as u32;

    if word_count == 0 && cjk_chars == 0 {
        return ArticleLengthEstimate {
            word_count: 0,
            cjk_char_count: 0,
            estimated_reading_minutes: 0,
        };
    }

    let raw_minutes = (f64::from(word_count) / WORDS_PER_MINUTE)
        + (f64::from(cjk_chars) / CJK_CHARS_PER_MINUTE);
    let estimated_reading_minutes = (raw_minutes.ceil() as u32).max(1);

    ArticleLengthEstimate {
        word_count,
        cjk_char_count: cjk_chars,
        estimated_reading_minutes,
    }
}

pub(super) fn expand_reading_time_modules(
    wikitext: String,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    const NAMES: &[&str] = &["ReadingTime"];
    let Some(literals) = literals_for_source_modules(&wikitext, NAMES) else {
        return wikitext;
    };
    let modules = scan_source_modules(&wikitext, &literals, NAMES);
    if modules.is_empty() {
        return wikitext;
    }

    let estimate = estimate_article_length(&wikitext);
    let label = if estimate.estimated_reading_minutes <= 1 {
        "~1 min read".to_owned()
    } else {
        format!("~{} min read", estimate.estimated_reading_minutes)
    };
    let rendered = format!(
        r#"<span class="wj-reading-time" data-word-count="{}" data-cjk-count="{}" data-reading-minutes="{}">{}</span>"#,
        estimate.word_count,
        estimate.cjk_char_count,
        estimate.estimated_reading_minutes,
        label,
    );

    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    for module in modules {
        output.push_str(&wikitext[cursor..module.start]);
        output.push_str(&compat_html.push_block_html(rendered.clone()));
        cursor = module.end;
    }
    output.push_str(&wikitext[cursor..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_html_returns_zero_estimate() {
        assert_eq!(
            estimate_article_length("<div>   </div>"),
            ArticleLengthEstimate {
                word_count: 0,
                cjk_char_count: 0,
                estimated_reading_minutes: 0,
            }
        );
    }

    #[test]
    fn estimates_english_and_cjk_reading_time() {
        let english = format!("<p>{}</p>", "word ".repeat(400));
        let est = estimate_article_length(&english);
        assert_eq!(est.word_count, 400);
        assert_eq!(est.estimated_reading_minutes, 2);

        let japanese = format!("<p>{}</p>", "あ".repeat(1000));
        let jp_est = estimate_article_length(&japanese);
        assert_eq!(jp_est.cjk_char_count, 1000);
        assert_eq!(jp_est.estimated_reading_minutes, 2);
    }

    #[test]
    fn expands_reading_time_module() {
        let source = "[[module ReadingTime]]\nHello world from Wikijump.";
        let mut compat = CompatHtmlFragments::new(source);
        let out = expand_reading_time_modules(source.to_owned(), &mut compat);
        assert!(!out.contains("[[module ReadingTime]]"));
        assert!(out.contains("Hello world from Wikijump."));
    }
}
