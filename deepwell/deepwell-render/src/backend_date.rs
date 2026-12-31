use time::{OffsetDateTime, UtcOffset, Weekday};

const SHORT_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const LONG_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const SHORT_WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const LONG_WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendDateRender {
    pub formatted: String,
    pub relative_tooltip: Option<String>,
    pub unix_timestamp: i64,
    pub offset_seconds: i32,
}

pub fn format_relative_time(timestamp: OffsetDateTime, now: OffsetDateTime) -> String {
    let diff_secs = now.unix_timestamp() - timestamp.unix_timestamp();
    let future = diff_secs < 0;
    let abs_secs = diff_secs.unsigned_abs();

    let (count, unit) = if abs_secs < 60 {
        (abs_secs, if abs_secs == 1 { "second" } else { "seconds" })
    } else if abs_secs < 3600 {
        let mins = abs_secs / 60;
        (mins, if mins == 1 { "minute" } else { "minutes" })
    } else if abs_secs < 86_400 {
        let hours = abs_secs / 3600;
        (hours, if hours == 1 { "hour" } else { "hours" })
    } else if abs_secs < 86_400 * 30 {
        let days = abs_secs / 86_400;
        (days, if days == 1 { "day" } else { "days" })
    } else if abs_secs < 86_400 * 365 {
        let months = abs_secs / (86_400 * 30);
        (months, if months == 1 { "month" } else { "months" })
    } else {
        let years = abs_secs / (86_400 * 365);
        (years, if years == 1 { "year" } else { "years" })
    };

    if future {
        format!("in {count} {unit}")
    } else {
        format!("{count} {unit} ago")
    }
}

fn weekday_sunday_zero(weekday: Weekday) -> usize {
    match weekday {
        Weekday::Sunday => 0,
        Weekday::Monday => 1,
        Weekday::Tuesday => 2,
        Weekday::Wednesday => 3,
        Weekday::Thursday => 4,
        Weekday::Friday => 5,
        Weekday::Saturday => 6,
    }
}

pub fn format_strftime(
    timestamp: OffsetDateTime,
    format: &str,
    now: OffsetDateTime,
) -> String {
    let mut out = String::with_capacity(format.len() + 16);
    let mut chars = format.chars().peekable();
    let month_idx = (timestamp.month() as usize).saturating_sub(1);
    let wday = weekday_sunday_zero(timestamp.weekday());
    let hour24 = timestamp.hour();
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };

    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        let Some(spec) = chars.next() else {
            out.push('%');
            break;
        };
        match spec {
            '%' => out.push('%'),
            'Y' => out.push_str(&format!("{:04}", timestamp.year())),
            'y' => out.push_str(&format!("{:02}", timestamp.year().rem_euclid(100))),
            'm' => out.push_str(&format!("{:02}", timestamp.month() as u8)),
            'b' | 'h' => out.push_str(SHORT_MONTHS[month_idx]),
            'B' => out.push_str(LONG_MONTHS[month_idx]),
            'd' => out.push_str(&format!("{:02}", timestamp.day())),
            'e' => out.push_str(&format!("{:2}", timestamp.day())),
            'H' => out.push_str(&format!("{:02}", hour24)),
            'k' => out.push_str(&format!("{:2}", hour24)),
            'I' => out.push_str(&format!("{:02}", hour12)),
            'l' => out.push_str(&format!("{:2}", hour12)),
            'M' => out.push_str(&format!("{:02}", timestamp.minute())),
            'S' => out.push_str(&format!("{:02}", timestamp.second())),
            'p' => out.push_str(if hour24 < 12 { "AM" } else { "PM" }),
            'P' => out.push_str(if hour24 < 12 { "am" } else { "pm" }),
            'a' => out.push_str(SHORT_WEEKDAYS[wday]),
            'A' => out.push_str(LONG_WEEKDAYS[wday]),
            'w' => out.push_str(&wday.to_string()),
            'u' => out.push_str(&timestamp.weekday().number_from_monday().to_string()),
            'j' => out.push_str(&format!("{:03}", timestamp.ordinal())),
            's' => out.push_str(&timestamp.unix_timestamp().to_string()),
            'z' => {
                let offset = timestamp.offset();
                let sign = if offset.is_negative() { '-' } else { '+' };
                let (h, m, _) = offset.as_hms();
                out.push_str(&format!(
                    "{sign}{:02}{:02}",
                    h.unsigned_abs(),
                    m.unsigned_abs()
                ));
            }
            'Z' => {
                let offset = timestamp.offset();
                if offset == UtcOffset::UTC {
                    out.push_str("UTC");
                } else {
                    let sign = if offset.is_negative() { '-' } else { '+' };
                    let (h, m, _) = offset.as_hms();
                    out.push_str(&format!(
                        "UTC{sign}{:02}:{:02}",
                        h.unsigned_abs(),
                        m.unsigned_abs()
                    ));
                }
            }
            'F' => out.push_str(&format!(
                "{:04}-{:02}-{:02}",
                timestamp.year(),
                timestamp.month() as u8,
                timestamp.day()
            )),
            'T' => out.push_str(&format!(
                "{:02}:{:02}:{:02}",
                hour24,
                timestamp.minute(),
                timestamp.second()
            )),
            'R' => out.push_str(&format!("{:02}:{:02}", hour24, timestamp.minute())),
            'r' => out.push_str(&format!(
                "{:02}:{:02}:{:02} {}",
                hour12,
                timestamp.minute(),
                timestamp.second(),
                if hour24 < 12 { "AM" } else { "PM" }
            )),
            'D' => out.push_str(&format!(
                "{:02}/{:02}/{:02}",
                timestamp.month() as u8,
                timestamp.day(),
                timestamp.year().rem_euclid(100)
            )),
            'O' => {
                let rel = format_relative_time(timestamp, now);
                out.push_str(rel.strip_suffix(" ago").unwrap_or(&rel));
            }
            'n' => out.push('\n'),
            't' => out.push('\t'),
            other => {
                out.push('%');
                out.push(other);
            }
        }
    }

    out
}

pub fn render_backend_date(
    timestamp: OffsetDateTime,
    raw_format: Option<&str>,
    offset: UtcOffset,
    now: OffsetDateTime,
) -> BackendDateRender {
    const DEFAULT_FORMAT: &str = "%e %b %Y, %H:%M|agohover";
    let localized = timestamp.to_offset(offset);
    let spec = raw_format.unwrap_or(DEFAULT_FORMAT).trim();
    let mut parts = spec.split('|');
    let fmt = parts.next().unwrap_or(DEFAULT_FORMAT);
    let mut agohover = false;
    for modifier in parts {
        if modifier.trim().eq_ignore_ascii_case("agohover") {
            agohover = true;
        }
    }

    let formatted = format_strftime(localized, fmt, now);
    let relative_tooltip = agohover.then(|| format_relative_time(localized, now));

    BackendDateRender {
        formatted,
        relative_tooltip,
        unix_timestamp: timestamp.unix_timestamp(),
        offset_seconds: offset.whole_seconds(),
    }
}

fn escape_html_text(input: &str) -> String {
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

pub fn render_backend_date_html(
    timestamp: OffsetDateTime,
    raw_format: Option<&str>,
    offset: UtcOffset,
    now: OffsetDateTime,
) -> String {
    let rendered = render_backend_date(timestamp, raw_format, offset, now);
    let localized = timestamp.to_offset(offset);
    let iso = format_strftime(localized, "%Y-%m-%dT%H:%M:%S%z", now);
    let text = escape_html_text(&rendered.formatted);
    match rendered.relative_tooltip {
        Some(tooltip) => format!(
            r#"<time class="wj-date" datetime="{iso}" data-unix="{}" title="{}">{text}</time>"#,
            rendered.unix_timestamp,
            escape_html_text(&tooltip),
        ),
        None => format!(
            r#"<time class="wj-date" datetime="{iso}" data-unix="{}">{text}</time>"#,
            rendered.unix_timestamp,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn formats_php_strftime_specifiers_with_timezone_offset() {
        let ts = datetime!(2026-06-21 15:04:05 UTC);
        let jst = UtcOffset::from_hms(9, 0, 0).unwrap();
        let now = datetime!(2026-06-24 15:04:05 UTC);

        let rendered = render_backend_date(
            ts,
            Some("%Y-%m-%d %H:%M:%S %Z (%a, %B %e)|agohover"),
            jst,
            now,
        );
        assert_eq!(
            rendered.formatted,
            "2026-06-22 00:04:05 UTC+09:00 (Mon, June 22)"
        );
        assert_eq!(rendered.relative_tooltip.as_deref(), Some("3 days ago"));
    }

    #[test]
    fn formats_relative_o_specifier_and_html_time_tag() {
        let ts = datetime!(2026-06-21 12:00:00 UTC);
        let now = datetime!(2026-06-21 14:30:00 UTC);

        let rel = format_strftime(ts, "%O ago", now);
        assert_eq!(rel, "2 hours ago");

        let html = render_backend_date_html(
            ts,
            Some("%d %b %Y, %H:%M|agohover"),
            UtcOffset::UTC,
            now,
        );
        assert!(html.contains(r#"<time class="wj-date""#), "{html}");
        assert!(html.contains(r#"title="2 hours ago""#), "{html}");
        assert!(html.contains(">21 Jun 2026, 12:00</time>"), "{html}");
    }

    #[test]
    fn relative_time_switches_units_at_each_boundary() {
        let now = datetime!(2026-06-21 12:00:00 UTC);
        for (seconds, expected) in [
            (0, "0 seconds ago"),
            (1, "1 second ago"),
            (59, "59 seconds ago"),
            (60, "1 minute ago"),
            (3_599, "59 minutes ago"),
            (3_600, "1 hour ago"),
            (86_399, "23 hours ago"),
            (86_400, "1 day ago"),
            (86_400 * 30 - 1, "29 days ago"),
            (86_400 * 30, "1 month ago"),
            (86_400 * 60, "2 months ago"),
            (86_400 * 365, "1 year ago"),
            (86_400 * 730, "2 years ago"),
            (-1, "in 1 second"),
            (-7_200, "in 2 hours"),
        ] {
            assert_eq!(
                format_relative_time(now - time::Duration::seconds(seconds), now),
                expected,
            );
        }
    }

    #[test]
    fn every_specifier_formats_a_morning_timestamp() {
        let timestamp = datetime!(2026-02-03 04:05:06 -03:30);
        let now = datetime!(2026-02-03 09:35:06 UTC);

        for (specifier, expected) in [
            ("%%", "%"),
            ("%Y", "2026"),
            ("%y", "26"),
            ("%m", "02"),
            ("%b", "Feb"),
            ("%h", "Feb"),
            ("%B", "February"),
            ("%d", "03"),
            ("%e", " 3"),
            ("%H", "04"),
            ("%k", " 4"),
            ("%I", "04"),
            ("%l", " 4"),
            ("%M", "05"),
            ("%S", "06"),
            ("%p", "AM"),
            ("%P", "am"),
            ("%a", "Tue"),
            ("%A", "Tuesday"),
            ("%w", "2"),
            ("%u", "2"),
            ("%j", "034"),
            ("%s", "1770104106"),
            ("%z", "-0330"),
            ("%Z", "UTC-03:30"),
            ("%F", "2026-02-03"),
            ("%T", "04:05:06"),
            ("%R", "04:05"),
            ("%r", "04:05:06 AM"),
            ("%D", "02/03/26"),
            ("%O", "2 hours"),
            ("a%nb%tc", "a\nb\tc"),
            ("%Q", "%Q"),
            ("100%", "100%"),
        ] {
            assert_eq!(
                format_strftime(timestamp, specifier, now),
                expected,
                "{specifier}"
            );
        }
    }

    #[test]
    fn twelve_hour_clock_uses_twelve_at_midnight_and_noon() {
        let now = datetime!(2026-06-21 12:00:00 UTC);
        assert_eq!(
            format_strftime(datetime!(2026-06-21 00:15:00 UTC), "%I:%M %p %P", now),
            "12:15 AM am",
        );
        assert_eq!(
            format_strftime(datetime!(2026-06-21 12:15:00 UTC), "%r %p %P", now),
            "12:15:00 PM PM pm",
        );
        assert_eq!(
            format_strftime(datetime!(2026-06-21 15:00:00 UTC), "%z %Z", now),
            "+0000 UTC",
        );
    }

    #[test]
    fn weekday_names_cover_the_whole_week() {
        let sunday = datetime!(2026-06-21 00:00:00 UTC);
        let formatted = (0..7)
            .map(|day| {
                format_strftime(sunday + time::Duration::days(day), "%a%w%u", sunday)
            })
            .collect::<Vec<_>>();

        assert_eq!(
            formatted,
            [
                "Sun07", "Mon11", "Tue22", "Wed33", "Thu44", "Fri55", "Sat66"
            ],
        );
    }

    #[test]
    fn default_format_adds_a_relative_tooltip() {
        let timestamp = datetime!(2026-06-01 08:09:00 UTC);
        let now = datetime!(2026-06-01 08:10:00 UTC);

        assert_eq!(
            render_backend_date(timestamp, None, UtcOffset::UTC, now),
            BackendDateRender {
                formatted: " 1 Jun 2026, 08:09".to_owned(),
                relative_tooltip: Some("1 minute ago".to_owned()),
                unix_timestamp: timestamp.unix_timestamp(),
                offset_seconds: 0,
            },
        );
    }

    #[test]
    fn html_output_escapes_the_authored_format() {
        let timestamp = datetime!(2026-06-01 08:09:00 UTC);

        assert_eq!(
            render_backend_date_html(
                timestamp,
                Some(r#"<b>&"%Y"|unknown"#),
                UtcOffset::UTC,
                timestamp,
            ),
            format!(
                r#"<time class="wj-date" datetime="2026-06-01T08:09:00+0000" data-unix="{}">&lt;b&gt;&amp;&quot;2026&quot;</time>"#,
                timestamp.unix_timestamp(),
            ),
        );
    }
}
