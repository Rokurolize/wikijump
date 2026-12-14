use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserVoteComparison {
    Eq(i32),
    Ne(i32),
    Gt(i32),
    Ge(i32),
    Lt(i32),
    Le(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListPagesUserVoteFilter {
    Any,
    None,
    Positive,
    Negative,
    Compare(UserVoteComparison),
}

pub fn parse_list_pages_user_vote_filter(raw: &str) -> Option<ListPagesUserVoteFilter> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "any" | "voted" | "true" => return Some(ListPagesUserVoteFilter::Any),
        "none" | "unvoted" | "false" | "0" => return Some(ListPagesUserVoteFilter::None),
        "up" | "positive" | "+" => return Some(ListPagesUserVoteFilter::Positive),
        "down" | "negative" | "-" => return Some(ListPagesUserVoteFilter::Negative),
        _ => {}
    }

    if let Some(rest) = trimmed.strip_prefix(">=") {
        return rest
            .trim()
            .parse::<i32>()
            .ok()
            .map(|n| ListPagesUserVoteFilter::Compare(UserVoteComparison::Ge(n)));
    }
    if let Some(rest) = trimmed.strip_prefix("<=") {
        return rest
            .trim()
            .parse::<i32>()
            .ok()
            .map(|n| ListPagesUserVoteFilter::Compare(UserVoteComparison::Le(n)));
    }
    if let Some(rest) = trimmed
        .strip_prefix("<>")
        .or_else(|| trimmed.strip_prefix("!="))
    {
        return rest
            .trim()
            .parse::<i32>()
            .ok()
            .map(|n| ListPagesUserVoteFilter::Compare(UserVoteComparison::Ne(n)));
    }
    if let Some(rest) = trimmed.strip_prefix('>') {
        return rest
            .trim()
            .parse::<i32>()
            .ok()
            .map(|n| ListPagesUserVoteFilter::Compare(UserVoteComparison::Gt(n)));
    }
    if let Some(rest) = trimmed.strip_prefix('<') {
        return rest
            .trim()
            .parse::<i32>()
            .ok()
            .map(|n| ListPagesUserVoteFilter::Compare(UserVoteComparison::Lt(n)));
    }
    let normalized = trimmed.strip_prefix('=').unwrap_or(trimmed).trim();
    normalized
        .parse::<i32>()
        .ok()
        .map(|n| ListPagesUserVoteFilter::Compare(UserVoteComparison::Eq(n)))
}

impl ListPagesUserVoteFilter {
    pub fn matches(self, user_vote: Option<i32>) -> bool {
        match self {
            Self::Any => user_vote.is_some(),
            Self::None => user_vote.is_none(),
            Self::Positive => user_vote.is_some_and(|v| v > 0),
            Self::Negative => user_vote.is_some_and(|v| v < 0),
            Self::Compare(cmp) => match user_vote {
                Some(v) => match cmp {
                    UserVoteComparison::Eq(target) => v == target,
                    UserVoteComparison::Ne(target) => v != target,
                    UserVoteComparison::Gt(target) => v > target,
                    UserVoteComparison::Ge(target) => v >= target,
                    UserVoteComparison::Lt(target) => v < target,
                    UserVoteComparison::Le(target) => v <= target,
                },
                None => matches!(cmp, UserVoteComparison::Eq(0)),
            },
        }
    }
}

pub fn format_list_pages_user_vote_placeholder(user_vote: Option<i32>) -> String {
    match user_vote {
        Some(v) if v > 0 => format!("+{v}"),
        Some(v) => v.to_string(),
        None => "0".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_evaluates_user_vote_predicates() {
        let up = parse_list_pages_user_vote_filter("1").unwrap();
        assert!(up.matches(Some(1)));
        assert!(!up.matches(Some(-1)));
        assert!(!up.matches(None));

        let down = parse_list_pages_user_vote_filter("-1").unwrap();
        assert!(down.matches(Some(-1)));
        assert!(!down.matches(Some(1)));

        let none = parse_list_pages_user_vote_filter("none").unwrap();
        assert!(none.matches(None));
        assert!(!none.matches(Some(1)));

        let any = parse_list_pages_user_vote_filter("any").unwrap();
        assert!(any.matches(Some(-1)));
        assert!(!any.matches(None));

        let stars = parse_list_pages_user_vote_filter(">=4").unwrap();
        assert!(stars.matches(Some(5)));
        assert!(stars.matches(Some(4)));
        assert!(!stars.matches(Some(3)));
        assert!(!stars.matches(None));

        let pos = parse_list_pages_user_vote_filter("positive").unwrap();
        assert!(pos.matches(Some(1)));
        assert!(!pos.matches(Some(-1)));
    }

    #[test]
    fn formats_user_vote_placeholder() {
        assert_eq!(format_list_pages_user_vote_placeholder(Some(1)), "+1");
        assert_eq!(format_list_pages_user_vote_placeholder(Some(-1)), "-1");
        assert_eq!(format_list_pages_user_vote_placeholder(None), "0");
    }
}
