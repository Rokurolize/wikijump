use super::literal_regions::LiteralRegionIndex;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static USER_MODULE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[(?P<star>\*?)user\s+(?P<body>[^\]]+)\]\]").unwrap()
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUserModule {
    pub show_avatar: bool,
    pub display_name: String,
    pub user_id: Option<i64>,
}

pub fn parse_user_module_body(body: &str) -> Option<(String, Option<i64>)> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((name_part, id_part)) = trimmed.rsplit_once('|') {
        let id_str = id_part.trim();
        if let Ok(id) = id_str.parse::<i64>()
            && id > 0
        {
            return Some((name_part.trim().to_owned(), Some(id)));
        }
    }
    Some((trimmed.to_owned(), None))
}

pub fn extract_user_module_references(wikitext: &str) -> Vec<ParsedUserModule> {
    let literals = LiteralRegionIndex::new(wikitext);
    let mut refs = Vec::new();
    for caps in USER_MODULE_REGEX.captures_iter(wikitext) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literals.contains(full.start()) {
            continue;
        }
        let show_avatar = caps.name("star").is_some_and(|m| m.as_str() == "*");
        let body = caps.name("body").map_or("", |m| m.as_str());
        if let Some((display_name, user_id)) = parse_user_module_body(body) {
            refs.push(ParsedUserModule {
                show_avatar,
                display_name,
                user_id,
            });
        }
    }
    refs
}

pub fn rewrite_user_modules_with_ids(
    wikitext: &str,
    ids_by_lowercase_name: &HashMap<String, i64>,
) -> String {
    if ids_by_lowercase_name.is_empty() || !wikitext.contains("user") {
        return wikitext.to_owned();
    }
    let literals = LiteralRegionIndex::new(wikitext);
    let mut out = String::with_capacity(wikitext.len() + 32);
    let mut cursor = 0;

    for caps in USER_MODULE_REGEX.captures_iter(wikitext) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literals.contains(full.start()) {
            continue;
        }
        let show_avatar = caps.name("star").is_some_and(|m| m.as_str() == "*");
        let body = caps.name("body").map_or("", |m| m.as_str());
        let Some((display_name, existing_id)) = parse_user_module_body(body) else {
            continue;
        };
        if existing_id.is_some() {
            continue;
        }
        let key = display_name.to_ascii_lowercase();
        let Some(&resolved_id) = ids_by_lowercase_name.get(&key) else {
            continue;
        };
        if resolved_id <= 0 {
            continue;
        }
        out.push_str(&wikitext[cursor..full.start()]);
        let prefix = if show_avatar { "[[*user " } else { "[[user " };
        out.push_str(prefix);
        out.push_str(&display_name);
        out.push('|');
        out.push_str(&resolved_id.to_string());
        out.push_str("]]");
        cursor = full.end();
    }

    out.push_str(&wikitext[cursor..]);
    out
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn render_missing_user_id_html(comment_name: &str, missing_id: i64) -> String {
    let label = if comment_name.is_empty() {
        format!("User #{missing_id}")
    } else {
        comment_name.to_owned()
    };
    format!(
        r#"<span class="printuser user-not-found" style="color: red;" data-missing-user-id="{missing_id}">{}</span>"#,
        escape_html(&label)
    )
}

pub fn resolve_user_id_modules_for_render(
    wikitext: &str,
    current_names_by_id: &HashMap<i64, String>,
) -> String {
    if !wikitext.contains('|') {
        return wikitext.to_owned();
    }
    let literals = LiteralRegionIndex::new(wikitext);
    let mut out = String::with_capacity(wikitext.len());
    let mut cursor = 0;

    for caps in USER_MODULE_REGEX.captures_iter(wikitext) {
        let Some(full) = caps.get(0) else {
            continue;
        };
        if literals.contains(full.start()) {
            continue;
        }
        let show_avatar = caps.name("star").is_some_and(|m| m.as_str() == "*");
        let body = caps.name("body").map_or("", |m| m.as_str());
        let Some((comment_name, Some(user_id))) = parse_user_module_body(body) else {
            continue;
        };
        out.push_str(&wikitext[cursor..full.start()]);
        if let Some(actual_name) = current_names_by_id.get(&user_id) {
            let prefix = if show_avatar { "[[*user " } else { "[[user " };
            out.push_str(prefix);
            out.push_str(actual_name);
            out.push_str("]]");
        } else {
            out.push_str(&render_missing_user_id_html(&comment_name, user_id));
        }
        cursor = full.end();
    }

    out.push_str(&wikitext[cursor..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_and_id_backed_user_modules() {
        assert_eq!(
            parse_user_module_body("OldName|12345"),
            Some(("OldName".to_owned(), Some(12345)))
        );
        assert_eq!(
            parse_user_module_body("PlainUser"),
            Some(("PlainUser".to_owned(), None))
        );
        let refs = extract_user_module_references(
            "By [[*user Alice|42]] and [[user Bob]] and @@[[*user Ignored|99]]@@",
        );
        assert_eq!(refs.len(), 2);
        assert!(refs[0].show_avatar);
        assert_eq!(refs[0].user_id, Some(42));
        assert!(!refs[1].show_avatar);
        assert_eq!(refs[1].user_id, None);
    }

    #[test]
    fn rewrites_user_modules_with_ids_on_save_and_resolves_current_names() {
        let mut name_to_id = HashMap::new();
        name_to_id.insert("alice".to_owned(), 42);
        let saved = rewrite_user_modules_with_ids(
            "Credit: [[*user Alice]], [[user Unknown]], [[*user Existing|7]], @@[[*user Alice]]@@",
            &name_to_id,
        );
        assert_eq!(
            saved,
            "Credit: [[*user Alice|42]], [[user Unknown]], [[*user Existing|7]], @@[[*user Alice]]@@"
        );

        let mut id_to_current = HashMap::new();
        id_to_current.insert(42, "AliceRenamed".to_owned());
        let resolved = resolve_user_id_modules_for_render(&saved, &id_to_current);
        assert!(resolved.contains("[[*user AliceRenamed]]"), "{resolved}");
        assert!(
            resolved.contains(r#"<span class="printuser user-not-found" style="color: red;" data-missing-user-id="7">Existing</span>"#),
            "{resolved}"
        );
    }
}
