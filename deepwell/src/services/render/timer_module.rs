use super::compat::CompatHtmlFragments;
use super::module_tokens::{literals_for_source_modules, scan_source_modules};
use crate::utils::now;
use regex::Regex;
use std::sync::LazyLock;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

static MODULE_ATTR_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)([a-z][a-z0-9_-]*)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s\]"']+))"#)
        .expect("timer attr regex")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerMode {
    Countdown,
    Countup,
}

impl TimerMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Countdown => "countdown",
            Self::Countup => "countup",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerSpec {
    pub target_unix: i64,
    pub target_iso: String,
    pub mode: TimerMode,
    pub label: Option<String>,
    pub expired_text: String,
    pub format: String,
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn parse_timer_timestamp(raw: &str) -> Option<OffsetDateTime> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(unix) = trimmed.parse::<i64>() {
        return OffsetDateTime::from_unix_timestamp(unix).ok();
    }
    if let Ok(dt) = OffsetDateTime::parse(trimmed, &Rfc3339) {
        return Some(dt);
    }
    // Support space-separated ISO date/time like "2027-01-01 00:00:00" as UTC
    let normalized = if trimmed.contains(' ') && !trimmed.contains('T') {
        format!("{}Z", trimmed.replace(' ', "T"))
    } else if trimmed.len() == 10 && trimmed.chars().nth(4) == Some('-') {
        format!("{trimmed}T00:00:00Z")
    } else {
        return None;
    };
    OffsetDateTime::parse(&normalized, &Rfc3339).ok()
}

pub fn format_timer_delta(delta_seconds: i64, format: &str) -> String {
    let total = delta_seconds.unsigned_abs();
    let days = total / 86_400;
    let hours = (total % 86_400) / 3_600;
    let minutes = (total % 3_600) / 60;
    let seconds = total % 60;

    match format {
        "compact" => {
            if days > 0 {
                format!("{days}d {hours:02}h {minutes:02}m {seconds:02}s")
            } else {
                format!("{hours:02}:{minutes:02}:{seconds:02}")
            }
        }
        "days" => {
            if days == 1 {
                "1 day".to_owned()
            } else {
                format!("{days} days")
            }
        }
        _ => {
            let mut parts = Vec::new();
            if days > 0 {
                parts.push(format!("{days} {}", if days == 1 { "day" } else { "days" }));
            }
            if hours > 0 || !parts.is_empty() {
                parts.push(format!(
                    "{hours} {}",
                    if hours == 1 { "hour" } else { "hours" }
                ));
            }
            if minutes > 0 || !parts.is_empty() {
                parts.push(format!(
                    "{minutes} {}",
                    if minutes == 1 { "minute" } else { "minutes" }
                ));
            }
            parts.push(format!(
                "{seconds} {}",
                if seconds == 1 { "second" } else { "seconds" }
            ));
            parts.join(", ")
        }
    }
}

pub fn parse_timer_spec(head: &str, body: Option<&str>) -> Option<TimerSpec> {
    let mut target_raw: Option<String> = None;
    let mut mode = TimerMode::Countdown;
    let mut label: Option<String> = None;
    let mut expired_attr: Option<String> = None;
    let mut format = "full".to_owned();

    for caps in MODULE_ATTR_REGEX.captures_iter(head) {
        let key = caps
            .get(1)
            .map(|m| m.as_str().to_ascii_lowercase())
            .unwrap_or_default();
        let val = caps
            .get(2)
            .or_else(|| caps.get(3))
            .or_else(|| caps.get(4))
            .map(|m| m.as_str().trim().to_owned())
            .unwrap_or_default();
        match key.as_str() {
            "target" | "time" | "timestamp" | "to" | "date" => target_raw = Some(val),
            "type" | "mode" => {
                if val.eq_ignore_ascii_case("countup")
                    || val.eq_ignore_ascii_case("elapsed")
                {
                    mode = TimerMode::Countup;
                } else {
                    mode = TimerMode::Countdown;
                }
            }
            "label" | "prefix" => {
                if !val.is_empty() {
                    label = Some(val);
                }
            }
            "expired" | "finished" | "done" => {
                if !val.is_empty() {
                    expired_attr = Some(val);
                }
            }
            "format" => {
                let lower = val.to_ascii_lowercase();
                if matches!(lower.as_str(), "full" | "compact" | "days") {
                    format = lower;
                }
            }
            _ => {}
        }
    }

    let target_dt = parse_timer_timestamp(target_raw.as_deref()?)?;
    let target_iso = target_dt.format(&Rfc3339).ok()?;
    let expired_text = expired_attr
        .or_else(|| {
            body.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "Time expired".to_owned());

    Some(TimerSpec {
        target_unix: target_dt.unix_timestamp(),
        target_iso,
        mode,
        label,
        expired_text,
        format,
    })
}

pub fn render_timer_html(spec: &TimerSpec, current_unix: i64) -> String {
    let delta = match spec.mode {
        TimerMode::Countdown => spec.target_unix.saturating_sub(current_unix),
        TimerMode::Countup => current_unix.saturating_sub(spec.target_unix),
    };
    let is_expired = spec.mode == TimerMode::Countdown && delta <= 0;
    let display_text = if is_expired {
        spec.expired_text.clone()
    } else if spec.mode == TimerMode::Countup && delta < 0 {
        format!("in {}", format_timer_delta(delta, &spec.format))
    } else {
        format_timer_delta(delta, &spec.format)
    };

    let label_html = spec
        .label
        .as_deref()
        .map(|l| format!(r#"<span class="wj-timer-label">{} </span>"#, escape_html(l)))
        .unwrap_or_default();
    let state_class = if is_expired {
        "wj-timer wj-timer-expired"
    } else {
        "wj-timer"
    };

    format!(
        r#"<span class="{state_class}" data-wj-timer="1" data-target-unix="{}" data-timer-mode="{}" data-timer-format="{}" data-expired-text="{}">{label_html}<time class="wj-timer-value" datetime="{}">{}</time></span>"#,
        spec.target_unix,
        spec.mode.as_str(),
        escape_html(&spec.format),
        escape_html(&spec.expired_text),
        escape_html(&spec.target_iso),
        escape_html(&display_text),
    )
}

pub(super) fn expand_timer_modules(
    wikitext: String,
    compat_html: &mut CompatHtmlFragments,
) -> String {
    const NAMES: &[&str] = &["Timer"];
    let Some(literals) = literals_for_source_modules(&wikitext, NAMES) else {
        return wikitext;
    };
    let modules = scan_source_modules(&wikitext, &literals, NAMES);
    if modules.is_empty() {
        return wikitext;
    }

    let current_unix = now().unix_timestamp();
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    for module in modules {
        let Some(spec) = parse_timer_spec(module.head, module.body) else {
            continue;
        };
        let rendered = render_timer_html(&spec, current_unix);
        output.push_str(&wikitext[cursor..module.start]);
        output.push_str(&compat_html.push_block_html(rendered));
        cursor = module.end;
    }
    if cursor == 0 {
        return wikitext;
    }
    output.push_str(&wikitext[cursor..]);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unix_and_iso_timestamps() {
        assert_eq!(
            parse_timer_timestamp("1800000000").map(|dt| dt.unix_timestamp()),
            Some(1800000000)
        );
        assert!(parse_timer_timestamp("2027-06-01T12:00:00Z").is_some());
        assert!(parse_timer_timestamp("2027-06-01 12:00:00").is_some());
        assert!(parse_timer_timestamp("2027-06-01").is_some());
        assert!(parse_timer_timestamp("not-a-date").is_none());
    }

    #[test]
    fn renders_countdown_active_and_expired_states() {
        let spec = parse_timer_spec(
            r#" target="1800003665" label="Ends in" expired="Voting closed" format="compact""#,
            None,
        )
        .expect("valid timer spec");
        let active = render_timer_html(&spec, 1800000000);
        assert!(active.contains("Ends in"));
        assert!(active.contains("01:01:05"));
        assert!(active.contains(r#"data-wj-timer="1""#));

        let expired = render_timer_html(&spec, 1800004000);
        assert!(expired.contains("wj-timer-expired"));
        assert!(expired.contains("Voting closed"));
    }

    #[test]
    fn expands_timer_module_in_wikitext() {
        let source = "Before\n[[module Timer target=\"2030-01-01T00:00:00Z\" type=\"countdown\"]]\nAfter";
        let mut compat = CompatHtmlFragments::new(source);
        let out = expand_timer_modules(source.to_owned(), &mut compat);
        assert!(!out.contains("[[module Timer"));
        assert!(out.contains("Before"));
        assert!(out.contains("After"));
    }
}
