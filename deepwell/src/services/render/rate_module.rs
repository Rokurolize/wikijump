/*
 * services/render/rate_module.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU Affero
 * General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::LegacyActionDescriptor;
use super::service::{escape_list_pages_html_attr, escape_list_pages_html_text};
use crate::services::settings::PageRatingType;

#[cfg(test)]
pub(super) fn render_read_only_rate_module(
    score: ftml::data::ScoreValue,
    language: &str,
    rating_type: PageRatingType,
) -> String {
    render_read_only_rate_module_with_easter_egg(score, language, rating_type, false)
}

pub(super) fn render_read_only_rate_module_with_easter_egg(
    score: ftml::data::ScoreValue,
    language: &str,
    rating_type: PageRatingType,
    nice_score_easter_egg: bool,
) -> String {
    let score = format_score_value_with_easter_egg(score, nice_score_easter_egg);
    let labels = wikidot_rate_module_labels(language);
    let downvote = if rating_type == PageRatingType::PlusMinus {
        render_rate_control(
            "ratedown",
            LegacyActionDescriptor::rate(-1).expect("downvote is a fixed action"),
            labels.down_title,
            "–",
        )
    } else {
        String::new()
    };
    let nice_attr = if nice_score_easter_egg {
        " data-nice-easter-egg=\"1\""
    } else {
        ""
    };

    format!(
        concat!(
            "<div class=\"page-rate-widget-box\">",
            "<span class=\"rate-points\"{}>{}",
            "<span class=\"number prw54353\">{}</span>",
            "</span>",
            "{}",
            "{}",
            "{}",
            "</div>"
        ),
        nice_attr,
        labels.rating_prefix,
        score,
        render_rate_control(
            "rateup",
            LegacyActionDescriptor::rate(1).expect("upvote is a fixed action"),
            labels.up_title,
            "+",
        ),
        downvote,
        render_rate_control(
            "cancel",
            LegacyActionDescriptor::cancel_rate(),
            labels.cancel_title,
            "x",
        ),
    )
}

pub(crate) fn render_disabled_rate_module(message: &str) -> String {
    format!(
        concat!(
            "<div class=\"page-rate-widget-box page-rate-widget-disabled\">",
            "<span class=\"rate-points\">{}</span>",
            "</div>"
        ),
        escape_list_pages_html_text(message),
    )
}

pub(crate) fn replace_rate_modules_with_disabled(html: &str, disabled: &str) -> String {
    const STAR_WIDGET_OPEN: &str = r#"<div class="page-rate-widget">"#;
    const POINT_WIDGET_BOX_OPEN: &str = r#"<div class="page-rate-widget-box">"#;

    let mut output = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let point = rest.find(POINT_WIDGET_BOX_OPEN);
        let stars = rest.find(STAR_WIDGET_OPEN);
        let start = match (point, stars) {
            (Some(point), Some(stars)) => point.min(stars),
            (Some(point), None) => point,
            (None, Some(stars)) => stars,
            (None, None) => break,
        };
        let Some(end) = matching_div_end(rest, start) else {
            break;
        };
        output.push_str(&rest[..start]);
        output.push_str(disabled);
        rest = &rest[end..];
    }
    output.push_str(rest);
    output
}

fn matching_div_end(html: &str, start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut cursor = start;
    while cursor < html.len() {
        let open = html[cursor..].find("<div").map(|index| cursor + index);
        let close = html[cursor..].find("</div>").map(|index| cursor + index);
        match (open, close) {
            (Some(open), Some(close)) if open < close => {
                depth += 1;
                cursor = open + "<div".len();
            }
            (Some(open), None) => {
                depth += 1;
                cursor = open + "<div".len();
            }
            (_, Some(close)) => {
                depth = depth.checked_sub(1)?;
                cursor = close + "</div>".len();
                if depth == 0 {
                    return Some(cursor);
                }
            }
            (None, None) => return None,
        }
    }
    None
}

fn render_rate_control(
    class: &str,
    action: LegacyActionDescriptor,
    title: &str,
    label: &str,
) -> String {
    let onclick = match action {
        LegacyActionDescriptor::Rate(value @ (-1 | 1)) => {
            format!("WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, {value})")
        }
        LegacyActionDescriptor::CancelRate => {
            "WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)".to_owned()
        }
        _ => unreachable!("Rate controls use only fixed rate descriptors"),
    };
    format!(
        r#"<span class="{class} btn btn-default"><a href="javascript:;" onclick="{onclick}" title="{title}">{label}</a></span>"#,
        title = escape_list_pages_html_attr(title),
        label = escape_list_pages_html_text(label),
    )
}

pub(super) fn render_read_only_star_rate_module(
    score: ftml::data::ScoreValue,
    rating_votes: Option<i64>,
    body: &str,
) -> String {
    let rating = format_star_rate_value(score.to_f64());
    let rating_percent = format_star_rate_value(score.to_f64() * 20.0);
    let rating_votes = rating_votes.unwrap_or(0).to_string();
    let mut output = format!(
        concat!(
            r#"<div class="page-rate-widget">"#,
            r#"<div class="page-rate-widget-start" data-rating="{rating}"></div>"#,
        ),
        rating = escape_list_pages_html_attr(&rating),
    );

    let body = body.trim();
    if !body.is_empty() {
        output.push_str(r#"<div class="page-rate-widget-start-text">"#);
        push_star_rate_template_html(
            &mut output,
            body,
            &rating,
            &rating_votes,
            &rating_percent,
        );
        output.push_str("</div>");
    }

    output.push_str("</div>");
    output
}

fn format_star_rate_value(value: f64) -> String {
    let value = if value.is_finite() { value } else { 0.0 };
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

fn push_star_rate_template_html(
    output: &mut String,
    template: &str,
    rating: &str,
    rating_votes: &str,
    rating_percent: &str,
) {
    let mut cursor = 0;
    while let Some(relative_start) = template[cursor..].find("%%") {
        let start = cursor + relative_start;
        output.push_str(&escape_list_pages_html_text(&template[cursor..start]));
        let name_start = start + 2;
        let Some(relative_end) = template[name_start..].find("%%") else {
            output.push_str(&escape_list_pages_html_text(&template[start..]));
            return;
        };
        let end = name_start + relative_end;
        match &template[name_start..end] {
            "rating" => {
                output.push_str(r#"<span class="page-rate-widget-start-text-rating">"#);
                output.push_str(&escape_list_pages_html_text(rating));
                output.push_str("</span>");
            }
            "rating_votes" => {
                output.push_str(
                    r#"<span class="page-rate-widget-start-text-rating-votes">"#,
                );
                output.push_str(&escape_list_pages_html_text(rating_votes));
                output.push_str("</span>");
            }
            "rating_percent" => {
                output.push_str(
                    r#"<span class="page-rate-widget-start-text-rating-percent">"#,
                );
                output.push_str(&escape_list_pages_html_text(rating_percent));
                output.push_str("</span>");
            }
            _ => output.push_str(&escape_list_pages_html_text(&template[start..end + 2])),
        }
        cursor = end + 2;
    }
    output.push_str(&escape_list_pages_html_text(&template[cursor..]));
}

#[derive(Debug)]
struct WikidotRateModuleLabels {
    rating_prefix: &'static str,
    up_title: &'static str,
    down_title: &'static str,
    cancel_title: &'static str,
}

fn wikidot_rate_module_labels(language: &str) -> WikidotRateModuleLabels {
    if is_japanese_wikidot_locale(language) {
        WikidotRateModuleLabels {
            rating_prefix: "評価:\u{00a0}",
            up_title: "好き",
            down_title: "好きじゃない",
            cancel_title: "投票を取り消す",
        }
    } else {
        WikidotRateModuleLabels {
            rating_prefix: "rating:\u{00a0}",
            up_title: "I like it",
            down_title: "I don't like it",
            cancel_title: "Cancel my vote",
        }
    }
}

fn is_japanese_wikidot_locale(language: &str) -> bool {
    let language = language.replace('_', "-").to_ascii_lowercase();
    matches!(language.as_str(), "ja" | "jp") || language.starts_with("ja-")
}

pub fn format_score_value_with_easter_egg(
    score: ftml::data::ScoreValue,
    nice_score_easter_egg: bool,
) -> String {
    let formatted = match score {
        ftml::data::ScoreValue::Integer(value) if value > 0 => format!("+{value}"),
        ftml::data::ScoreValue::Integer(value) => value.to_string(),
        ftml::data::ScoreValue::Float(value) if value > 0.0 && value.fract() == 0.0 => {
            format!("+{value:.0}")
        }
        ftml::data::ScoreValue::Float(value) if value > 0.0 => format!("+{value}"),
        ftml::data::ScoreValue::Float(value) if value.fract() == 0.0 => {
            format!("{value:.0}")
        }
        ftml::data::ScoreValue::Float(value) => value.to_string(),
    };
    let is_nice = nice_score_easter_egg
        && match score {
            ftml::data::ScoreValue::Integer(69) => true,
            ftml::data::ScoreValue::Float(value) => value == 69.0,
            _ => false,
        };
    if is_nice {
        format!("{formatted} (nice)")
    } else {
        formatted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_rate_module_escapes_message_and_uses_widget_shell() {
        assert_eq!(
            render_disabled_rate_module("Rating <disabled> & unavailable"),
            concat!(
                r#"<div class="page-rate-widget-box page-rate-widget-disabled">"#,
                r#"<span class="rate-points">Rating &lt;disabled&gt; &amp; unavailable</span>"#,
                "</div>",
            ),
        );
    }

    #[test]
    fn disabled_replacement_covers_point_and_star_widgets_without_touching_text() {
        let point = render_read_only_rate_module(
            ftml::data::ScoreValue::Integer(3),
            "en",
            PageRatingType::PlusMinus,
        );
        let stars = render_read_only_star_rate_module(
            ftml::data::ScoreValue::Float(4.5),
            Some(8),
            "Average %%rating%% from %%rating_votes%% votes",
        );
        let html = format!("before{point}middle{stars}after");
        let disabled = render_disabled_rate_module("Rating is disabled for this page.");
        let replaced = replace_rate_modules_with_disabled(&html, &disabled);

        assert_eq!(replaced, format!("before{disabled}middle{disabled}after"),);
        assert!(!replaced.contains("rateup"));
        assert!(!replaced.contains("ratedown"));
        assert!(!replaced.contains("cancelVote"));
        assert!(!replaced.contains("page-rate-widget-start"));
    }

    #[test]
    fn disabled_replacement_leaves_unterminated_lookalike_markup_unchanged() {
        let html = r#"before<div class="page-rate-widget-box">unterminated"#;
        let replaced = replace_rate_modules_with_disabled(
            html,
            &render_disabled_rate_module("Rating is disabled for this page."),
        );
        assert_eq!(replaced, html);
    }

    #[test]
    fn nice_score_easter_egg_formats_69_only_when_enabled() {
        assert_eq!(
            format_score_value_with_easter_egg(
                ftml::data::ScoreValue::Integer(69),
                false
            ),
            "+69"
        );
        assert_eq!(
            format_score_value_with_easter_egg(ftml::data::ScoreValue::Integer(69), true),
            "+69 (nice)"
        );
        assert_eq!(
            format_score_value_with_easter_egg(ftml::data::ScoreValue::Integer(68), true),
            "+68"
        );
        assert_eq!(
            format_score_value_with_easter_egg(
                ftml::data::ScoreValue::Integer(-69),
                true
            ),
            "-69"
        );

        let rendered_off = render_read_only_rate_module_with_easter_egg(
            ftml::data::ScoreValue::Integer(69),
            "en",
            PageRatingType::PlusMinus,
            false,
        );
        assert!(rendered_off.contains("<span class=\"number prw54353\">+69</span>"));
        assert!(!rendered_off.contains("data-nice-easter-egg"));

        let rendered_on = render_read_only_rate_module_with_easter_egg(
            ftml::data::ScoreValue::Integer(69),
            "en",
            PageRatingType::PlusMinus,
            true,
        );
        assert!(
            rendered_on
                .contains("<span class=\"rate-points\" data-nice-easter-egg=\"1\">")
        );
        assert!(
            rendered_on.contains("<span class=\"number prw54353\">+69 (nice)</span>")
        );
    }
}
