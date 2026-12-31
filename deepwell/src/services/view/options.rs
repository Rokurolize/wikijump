/*
 * services/view/options.rs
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

use unicase::UniCase;
use wikidot_path::{ArgumentSchema, ArgumentValue, PageArguments};

pub(super) const PAGE_ARGUMENTS_SCHEMA: ArgumentSchema = ArgumentSchema {
    valid_keys: &[
        "edit",
        "tag",
        "p",
        "category",
        "title",
        "parentPage",
        "parent",
        "name",
        "tags",
        "noredirect",
        "norender",
        "debug",
        "comments",
        "discuss",
        "history",
        "offset",
        "data",
        "t",
    ],
    solo_keys: &[
        "edit",
        "noredirect",
        "norender",
        "debug",
        "rerender",
        "comments",
        "discuss",
        "history",
    ],
};

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct PageOptions {
    pub edit: bool,
    pub title: Option<String>,
    pub parent: Option<String>,
    pub tags: Option<String>,
    pub no_redirect: bool,
    pub no_render: bool,
    pub debug: bool,
    pub rerender: bool,
    pub comments: bool,
    pub history: bool,
    pub offset: Option<i32>,
    pub data: String,
    #[serde(default)]
    pub template: Option<i64>,
}

impl PageOptions {
    pub fn parse(extra: &str) -> Self {
        info!("Parsing page options: '{extra}'");

        let mut arguments = PageArguments::parse(extra, PAGE_ARGUMENTS_SCHEMA).0;
        let mut options = PageOptions::default();

        macro_rules! unicase {
            ($value:expr) => {
                &UniCase::unicode($value)
            };
        }

        macro_rules! set_bool {
            ($field:ident, $key:ident $(,)?) => {{
                if let Some((value, _)) = arguments.remove(unicase!(stringify!($key))) {
                    options.$field = to_bool(value);
                }
            }};
            ($field:ident $(,)?) => {
                set_bool!($field, $field)
            };
        }

        macro_rules! set_str {
            ($field:ident, $key:ident $(,)?) => {{
                if let Some((_, value)) = arguments.remove(unicase!(stringify!($key))) {
                    options.$field = str!(value);
                }
            }};
            ($field:ident $(,)?) => {
                set_str!($field, $field)
            };
        }

        macro_rules! set_str_opt {
            ($field:ident, $key:ident $(,)?) => {{
                if let Some((_, value)) = arguments.remove(unicase!(stringify!($key))) {
                    options.$field = Some(str!(value));
                }
            }};
            ($field:ident $(,)?) => {
                set_str_opt!($field, $field)
            };
        }

        set_bool!(edit);
        set_str_opt!(title);
        set_str_opt!(parent);
        set_str_opt!(parent, parentPage);
        set_str_opt!(tags);
        if let Some((value, raw)) = arguments.remove(unicase!("noredirect")) {
            options.no_redirect = noredirect_path_suppresses(value, raw);
        }
        set_bool!(no_render, norender);
        set_bool!(debug);
        set_bool!(rerender);
        set_bool!(comments);
        set_bool!(comments, discuss);
        set_bool!(history);

        if let Some((value, orig)) = arguments.remove(unicase!("offset")) {
            match value {
                ArgumentValue::Integer(offset) => options.offset = Some(offset),
                _ => error!("Invalid value for offset argument: {orig}"),
            }
        }

        set_str!(data);

        if let Some((value, original)) = arguments.remove(unicase!("t")) {
            match value {
                ArgumentValue::Integer(template_id) if template_id > 0 => {
                    options.template = Some(i64::from(template_id));
                }
                ArgumentValue::String(template_id) => {
                    options.template = template_id
                        .parse::<i64>()
                        .ok()
                        .filter(|template_id| *template_id > 0);
                    if options.template.is_none() {
                        error!("Invalid page template ID: {original}");
                    }
                }
                _ => error!("Invalid page template ID: {original}"),
            }
        }

        arguments.remove(unicase!("tag"));
        arguments.remove(unicase!("p"));
        arguments.remove(unicase!("category"));

        for (key, (value, raw)) in arguments {
            warn!("Unused argument in page path: {key} -> {value:?} ('{raw}')");
        }

        options
    }
}

pub(super) fn has_noredirect_argument(extra: &str) -> bool {
    let arguments = PageArguments::parse(extra, PAGE_ARGUMENTS_SCHEMA).0;
    arguments.contains_key(&UniCase::unicode("noredirect"))
}

fn noredirect_path_suppresses(value: ArgumentValue, raw: &str) -> bool {
    // Live `/about/noredirect/false` is 200. wikidot-path classifies that
    // token as Boolean(false), and shared `to_bool` maps Boolean(false) to
    // false. Integer 0 still redirects. `f` and `False` stay on `to_bool`.
    raw == "false" || to_bool(value)
}

fn to_bool(value: ArgumentValue) -> bool {
    debug!("Converting argument value to plain boolean: {value:?}");

    match value {
        ArgumentValue::Boolean(b) => b,

        ArgumentValue::Integer(i) => i != 0,

        ArgumentValue::String(_) | ArgumentValue::Null => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_options_parse_flags_strings_offsets_and_aliases() {
        let options = PageOptions::parse(
            "/edit/title/Title/parentPage/_parent/tags/a+b/noredirect/norender/false/debug/0/rerender/comments/false/discuss/history/offset/25/data/raw/t/4000000000",
        );

        assert!(options.edit);
        assert_eq!(options.title.as_deref(), Some("Title"));
        assert_eq!(options.parent.as_deref(), Some("_parent"));
        assert_eq!(options.tags.as_deref(), Some("a+b"));
        assert!(options.no_redirect);
        assert!(!options.no_render);
        assert!(!options.debug);
        assert!(options.rerender);
        assert!(options.comments);
        assert!(options.history);
        assert_eq!(options.offset, Some(25));
        assert_eq!(options.data, "raw");
        assert_eq!(options.template, Some(4_000_000_000));
    }

    #[test]
    fn page_options_ignore_invalid_offset_values() {
        let options = PageOptions::parse("/offset/not-an-integer");

        assert_eq!(options.offset, None);
    }

    #[test]
    fn noredirect_false_suppresses_while_zero_and_unprobed_spellings_do_not() {
        assert!(PageOptions::parse("/noredirect/false").no_redirect);
        assert!(PageOptions::parse("/noredirect/true").no_redirect);
        assert!(PageOptions::parse("/noredirect/TRUE").no_redirect);
        assert!(PageOptions::parse("/noredirect").no_redirect);
        assert!(!PageOptions::parse("/noredirect/0").no_redirect);
        assert!(!PageOptions::parse("").no_redirect);
        assert!(!PageOptions::parse("/noredirect/f").no_redirect);
        assert!(!PageOptions::parse("/noredirect/False").no_redirect);
        assert!(PageOptions::parse("/norender/true").no_render);
        assert!(!PageOptions::parse("/norender/true").no_redirect);
        assert!(!PageOptions::parse("/norender/false").no_render);
        assert!(!PageOptions::parse("/debug/false").debug);
    }

    #[test]
    fn noredirect_argument_detection_distinguishes_explicit_from_absent() {
        assert!(!has_noredirect_argument(""));
        assert!(!has_noredirect_argument("/norender/false"));
        assert!(has_noredirect_argument("/noredirect"));
        assert!(has_noredirect_argument("/noredirect/true"));
        assert!(has_noredirect_argument("/noredirect/false"));
        assert!(has_noredirect_argument("/norender/false/noredirect/false"));
    }

    #[test]
    fn comments_and_discuss_routes_enable_comments_option() {
        assert!(PageOptions::parse("comments").comments);
        assert!(PageOptions::parse("/comments").comments);
        assert!(PageOptions::parse("comments/show").comments);
        assert!(PageOptions::parse("/comments/show").comments);
        assert!(PageOptions::parse("discuss").comments);
        assert!(PageOptions::parse("/discuss").comments);
        assert!(!PageOptions::parse("").comments);
    }

    #[test]
    fn a_template_is_a_positive_page_id() {
        log::set_max_level(log::LevelFilter::Trace);
        for (extra, template) in [
            ("/t/5", Some(5)),
            ("/t/0", None),
            ("/t/-3", None),
            ("/t/one", None),
            ("/t/-4000000000", None),
        ] {
            assert_eq!(PageOptions::parse(extra).template, template, "{extra}");
        }
    }

    #[test]
    fn an_argument_without_a_meaning_here_changes_nothing() {
        log::set_max_level(log::LevelFilter::Trace);
        let options = PageOptions::parse("/name/scp-173/title/Title");
        assert_eq!(options.title.as_deref(), Some("Title"));
        assert_eq!(options.parent, None);
        assert!(!options.edit);
    }
}
