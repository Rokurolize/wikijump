/*
 * services/render/unified_conditionals.rs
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

use super::iflocked::iflocked_conditions_match;
use super::iftags::{wikidot_category_conditions_match, wikidot_tag_conditions_match};
use super::literal_regions::LiteralRegionIndex;
use super::url_arguments::UrlArguments;
use super::url_data::{extract_url_data, parse_url_data_param};
use crate::services::render::ascii_search::match_starts_ignore_ascii_case;
use crate::types::PageLockType;
use ftml::data::{PageInfo, ScoreValue};
use regex::Regex;
use std::sync::LazyLock;

const MAX_UNIFIED_IF_DEPTH: usize = 16;
const MAX_UNIFIED_IF_EXPR_DEPTH: usize = 64;

static INLINE_IF_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\[\[if[ \t]+(?P<cond>[^\]|\r\n]+)\|(?P<branches>[^\r\n\]]+)\]\]")
        .expect("inline unified if regex is valid")
});

static BLOCK_IF_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?P<open>\[\[if_?[ \t]+(?P<cond>[^\]|\r\n]+)\]\])|(?P<elif>\[\[elif[ \t]+(?P<elif_cond>[^\]\r\n]+)\]\])|(?P<else>\[\[else\]\])|(?P<close>\[\[/if_?\]\])",
    )
    .expect("block unified if token regex is valid")
});

/// Context available when evaluating unified `[[if ...]]` conditionals.
#[derive(Clone, Debug)]
pub(crate) struct UnifiedConditionalContext<'a> {
    pub page_info: &'a PageInfo<'a>,
    pub active_lock: Option<PageLockType>,
    pub viewer_user_id: Option<i64>,
    pub viewer_identity_is_actual: bool,
    pub url: UrlArguments<'a>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct UnifiedIfDependencies {
    pub has_any: bool,
    pub page_metadata: bool,
    pub viewer: bool,
    pub url_data: bool,
    pub lock_state: bool,
}

pub(crate) fn wikitext_has_executable_unified_if(wikitext: &str) -> bool {
    inspect_unified_if_dependencies(wikitext).has_any
}

pub(crate) fn inspect_unified_if_dependencies(wikitext: &str) -> UnifiedIfDependencies {
    if !contains_if_opener(wikitext, &[" ", "\t", "_ "]) {
        return UnifiedIfDependencies::default();
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(wikitext);
    let mut deps = UnifiedIfDependencies::default();

    for captures in INLINE_IF_REGEX.captures_iter(wikitext) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if !is_conditional_token(wikitext, &literal_regions, full.start()) {
            continue;
        }
        deps.has_any = true;
        if let Some(cond) = captures.name("cond") {
            record_condition_dependencies(cond.as_str(), &mut deps);
        }
    }

    for captures in BLOCK_IF_TOKEN_REGEX.captures_iter(wikitext) {
        if let Some(open) = captures.name("open") {
            if !is_conditional_token(wikitext, &literal_regions, open.start()) {
                continue;
            }
            deps.has_any = true;
            if let Some(cond) = captures.name("cond") {
                record_condition_dependencies(cond.as_str(), &mut deps);
            }
        } else if let Some(elif) = captures.name("elif") {
            if !is_conditional_token(wikitext, &literal_regions, elif.start()) {
                continue;
            }
            if let Some(cond) = captures.name("elif_cond") {
                record_condition_dependencies(cond.as_str(), &mut deps);
            }
        }
    }

    deps
}

fn contains_if_opener(source: &str, continuations: &[&str]) -> bool {
    const OPENER: &str = "[[if";
    match_starts_ignore_ascii_case(source, OPENER).any(|start| {
        let rest = &source[start + OPENER.len()..];
        continuations
            .iter()
            .any(|continuation| rest.starts_with(continuation))
    })
}

fn is_conditional_token(
    source: &str,
    literal_regions: &LiteralRegionIndex,
    start: usize,
) -> bool {
    !source[..start].ends_with('[') && !literal_regions.contains(start)
}

fn record_condition_dependencies(cond: &str, deps: &mut UnifiedIfDependencies) {
    let lower = cond.to_ascii_lowercase();
    if lower.contains("tag:")
        || lower.contains("tags:")
        || lower.contains("category:")
        || lower.contains("categories:")
        || lower.contains("rating")
        || lower.contains("page")
        || lower.contains("title")
    {
        deps.page_metadata = true;
    }
    if lower.contains("logged-in")
        || lower.contains("logged_in")
        || lower.contains("logged-out")
        || lower.contains("logged_out")
        || lower.contains("authenticated")
        || lower.contains("anonymous")
        || lower.contains("user:")
    {
        deps.viewer = true;
    }
    if lower.contains("data:") || lower.contains("has-data") || lower.contains("has_data")
    {
        deps.url_data = true;
    }
    if lower.contains("locked") || lower.contains("unlocked") || lower.contains("lock:") {
        deps.lock_state = true;
        deps.page_metadata = true;
    }
}

/// Evaluates unified block (`[[if ...]]...[[elif ...]]...[[else]]...[[/if]]`)
/// and inline (`[[if ... | then | else]]`) conditionals outside literal regions.
pub(crate) fn resolve_unified_conditionals(
    wikitext: &mut String,
    ctx: &UnifiedConditionalContext<'_>,
) {
    if !wikitext_has_executable_unified_if(wikitext) {
        return;
    }
    let resolved = resolve_scope(wikitext, ctx, 0);
    *wikitext = resolved;
}

fn resolve_scope(
    source: &str,
    ctx: &UnifiedConditionalContext<'_>,
    depth: usize,
) -> String {
    if depth >= MAX_UNIFIED_IF_DEPTH {
        return source.to_owned();
    }

    let after_blocks = resolve_block_ifs(source, ctx, depth);
    resolve_inline_ifs(&after_blocks, ctx)
}

fn resolve_block_ifs(
    source: &str,
    ctx: &UnifiedConditionalContext<'_>,
    depth: usize,
) -> String {
    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut nesting = 0usize;

    // Each top-level block collects branches: (Option<condition_expr>, body_start, body_end)
    struct ActiveBlock {
        start: usize,
        branches: Vec<(Option<String>, usize, usize)>,
        current_cond: Option<String>,
        current_body_start: usize,
    }

    let mut active: Option<ActiveBlock> = None;

    for captures in BLOCK_IF_TOKEN_REGEX.captures_iter(source) {
        if let Some(open) = captures.name("open") {
            if !is_conditional_token(source, &literal_regions, open.start()) {
                continue;
            }
            if nesting == 0 {
                let cond = captures
                    .name("cond")
                    .map_or("", |m| m.as_str())
                    .trim()
                    .to_owned();
                active = Some(ActiveBlock {
                    start: open.start(),
                    branches: Vec::new(),
                    current_cond: Some(cond),
                    current_body_start: open.end(),
                });
            }
            nesting += 1;
        } else if let Some(elif) = captures.name("elif") {
            if !is_conditional_token(source, &literal_regions, elif.start())
                || nesting != 1
            {
                continue;
            }
            if let Some(block) = active.as_mut() {
                block.branches.push((
                    block.current_cond.take(),
                    block.current_body_start,
                    elif.start(),
                ));
                block.current_cond = Some(
                    captures
                        .name("elif_cond")
                        .map_or("", |m| m.as_str())
                        .trim()
                        .to_owned(),
                );
                block.current_body_start = elif.end();
            }
        } else if let Some(else_tok) = captures.name("else") {
            if !is_conditional_token(source, &literal_regions, else_tok.start())
                || nesting != 1
            {
                continue;
            }
            if let Some(block) = active.as_mut() {
                block.branches.push((
                    block.current_cond.take(),
                    block.current_body_start,
                    else_tok.start(),
                ));
                block.current_cond = None;
                block.current_body_start = else_tok.end();
            }
        } else if let Some(close) = captures.name("close") {
            if !is_conditional_token(source, &literal_regions, close.start())
                || nesting == 0
            {
                continue;
            }
            nesting -= 1;
            if nesting == 0
                && let Some(mut block) = active.take()
            {
                block.branches.push((
                    block.current_cond.take(),
                    block.current_body_start,
                    close.start(),
                ));
                output.push_str(&source[cursor..block.start]);
                for (cond_opt, body_start, body_end) in block.branches {
                    let matched = match cond_opt {
                        Some(expr) => evaluate_condition_expr(&expr, ctx),
                        None => true,
                    };
                    if matched {
                        let chosen = &source[body_start..body_end];
                        output.push_str(&resolve_scope(chosen, ctx, depth + 1));
                        break;
                    }
                }
                cursor = close.end();
            }
        }
    }

    output.push_str(&source[cursor..]);
    output
}

fn resolve_inline_ifs(source: &str, ctx: &UnifiedConditionalContext<'_>) -> String {
    if !contains_if_opener(source, &[" ", "\t"]) {
        return source.to_owned();
    }
    let literal_regions = LiteralRegionIndex::new_wikidot_conditional_syntax(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;

    for captures in INLINE_IF_REGEX.captures_iter(source) {
        let Some(full) = captures.get(0) else {
            continue;
        };
        if !is_conditional_token(source, &literal_regions, full.start()) {
            continue;
        }
        let cond = captures.name("cond").map_or("", |m| m.as_str()).trim();
        let branches = captures.name("branches").map_or("", |m| m.as_str());
        let (then_branch, else_branch) = match branches.split_once('|') {
            Some((t, e)) => (t.trim(), e.trim()),
            None => (branches.trim(), ""),
        };
        output.push_str(&source[cursor..full.start()]);
        if evaluate_condition_expr(cond, ctx) {
            output.push_str(then_branch);
        } else {
            output.push_str(else_branch);
        }
        cursor = full.end();
    }

    output.push_str(&source[cursor..]);
    output
}

/// Evaluates a unified boolean condition expression supporting:
/// - Boolean operators: `or` / `||`, `and` / `&&`, `not` / `!`, `(...)`
/// - Tag predicates: `tag:<spec>`, `tags:<spec>` (quoted or single-token)
/// - Category predicates: `category:<spec>`, `categories:<spec>`
/// - Login predicates: `logged-in`, `authenticated`, `logged-out`, `anonymous`, `user:<id>`
/// - Lock predicates: `locked`, `unlocked`, `lock:<spec>`
/// - URL data predicates: `has-data`, `data:<value>`, `data:<key>=<value>`
/// - Comparisons: `rating >= 10`, `category == "scp"`, `page != "start"`, etc.
pub(crate) fn evaluate_condition_expr(
    expr: &str,
    ctx: &UnifiedConditionalContext<'_>,
) -> bool {
    let tokens = tokenize_expr(expr);
    if tokens.is_empty() {
        return false;
    }
    let mut parser = ExprParser {
        tokens: &tokens,
        pos: 0,
        depth: 0,
        ctx,
    };
    parser.parse_or()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    LParen,
    RParen,
    And,
    Or,
    Not,
    Cmp(CmpOp),
    Quoted(String),
    Word(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Contains,
}

fn tokenize_expr(input: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'(' {
            tokens.push(Token::LParen);
            i += 1;
            continue;
        }
        if bytes[i] == b')' {
            tokens.push(Token::RParen);
            i += 1;
            continue;
        }
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            tokens.push(Token::Quoted(input[start..i].to_owned()));
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        if input[i..].starts_with("&&") {
            tokens.push(Token::And);
            i += 2;
            continue;
        }
        if input[i..].starts_with("||") {
            tokens.push(Token::Or);
            i += 2;
            continue;
        }
        if input[i..].starts_with("==") {
            tokens.push(Token::Cmp(CmpOp::Eq));
            i += 2;
            continue;
        }
        if input[i..].starts_with("!=") {
            tokens.push(Token::Cmp(CmpOp::Ne));
            i += 2;
            continue;
        }
        if input[i..].starts_with("<=") {
            tokens.push(Token::Cmp(CmpOp::Le));
            i += 2;
            continue;
        }
        if input[i..].starts_with(">=") {
            tokens.push(Token::Cmp(CmpOp::Ge));
            i += 2;
            continue;
        }
        if bytes[i] == b'<' {
            tokens.push(Token::Cmp(CmpOp::Lt));
            i += 1;
            continue;
        }
        if bytes[i] == b'>' {
            tokens.push(Token::Cmp(CmpOp::Gt));
            i += 1;
            continue;
        }
        if bytes[i] == b'!' {
            tokens.push(Token::Not);
            i += 1;
            continue;
        }

        // Read a word; allow `prefix:"quoted value"` as a single predicate token.
        let start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && !matches!(bytes[i], b'(' | b')' | b'<' | b'>')
        {
            if (bytes[i] == b'"' || bytes[i] == b'\'')
                && i > start
                && bytes[i - 1] == b':'
            {
                let quote = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                if i < bytes.len() {
                    i += 1;
                }
                break;
            }
            if input[i..].starts_with("==")
                || input[i..].starts_with("!=")
                || input[i..].starts_with("&&")
                || input[i..].starts_with("||")
            {
                break;
            }
            i += 1;
        }
        let word = &input[start..i];
        match word.to_ascii_lowercase().as_str() {
            "and" => tokens.push(Token::And),
            "or" => tokens.push(Token::Or),
            "not" => tokens.push(Token::Not),
            "contains" => tokens.push(Token::Cmp(CmpOp::Contains)),
            _ => tokens.push(Token::Word(word.to_owned())),
        }
    }
    tokens
}

struct ExprParser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    ctx: &'a UnifiedConditionalContext<'a>,
}

impl<'a> ExprParser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<&'a Token> {
        let tok = self.tokens.get(self.pos);
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn parse_or(&mut self) -> bool {
        let mut left = self.parse_and();
        while matches!(self.peek(), Some(Token::Or)) {
            self.next();
            let right = self.parse_and();
            left = left || right;
        }
        left
    }

    fn parse_and(&mut self) -> bool {
        let mut left = self.parse_not();
        while matches!(self.peek(), Some(Token::And)) {
            self.next();
            let right = self.parse_not();
            left = left && right;
        }
        left
    }

    fn parse_not(&mut self) -> bool {
        if matches!(self.peek(), Some(Token::Not)) {
            if self.depth >= MAX_UNIFIED_IF_EXPR_DEPTH {
                return false;
            }
            self.next();
            self.depth += 1;
            let value = !self.parse_not();
            self.depth -= 1;
            return value;
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> bool {
        match self.peek() {
            Some(Token::LParen) => {
                if self.depth >= MAX_UNIFIED_IF_EXPR_DEPTH {
                    return false;
                }
                self.next();
                self.depth += 1;
                let val = self.parse_or();
                self.depth -= 1;
                if matches!(self.peek(), Some(Token::RParen)) {
                    self.next();
                }
                val
            }
            Some(Token::Word(_) | Token::Quoted(_)) => {
                let lhs = self.next().cloned().expect("peeked token exists");
                if let Some(&Token::Cmp(op)) = self.peek() {
                    self.next();
                    let rhs = self.next().cloned();
                    return self.eval_comparison(&lhs, op, rhs.as_ref());
                }
                match lhs {
                    Token::Word(w) => self.eval_atom(&w),
                    Token::Quoted(s) => !s.is_empty(),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn resolve_operand(&self, token: &Token) -> String {
        match token {
            Token::Quoted(s) => s.clone(),
            Token::Word(w) => match w.to_ascii_lowercase().as_str() {
                "rating" | "score" => match self.ctx.page_info.score {
                    ScoreValue::Integer(n) => n.to_string(),
                    ScoreValue::Float(f) => f.to_string(),
                },
                "category" => self
                    .ctx
                    .page_info
                    .category
                    .as_deref()
                    .unwrap_or("_default")
                    .to_owned(),
                "page" | "fullname" => self.ctx.page_info.page.as_ref().to_owned(),
                "title" => self.ctx.page_info.title.as_ref().to_owned(),
                "site" => self.ctx.page_info.site.as_ref().to_owned(),
                "tags" => self
                    .ctx
                    .page_info
                    .tags
                    .iter()
                    .map(AsRef::as_ref)
                    .collect::<Vec<_>>()
                    .join(" "),
                "data" | "url_data" => extract_url_data(self.ctx.url)
                    .map(|v| v.into_owned())
                    .unwrap_or_default(),
                _ => {
                    if let Some(key) = w.strip_prefix("data:") {
                        extract_url_data(self.ctx.url)
                            .and_then(|p| parse_url_data_param(p.as_ref(), key))
                            .unwrap_or_default()
                    } else {
                        w.clone()
                    }
                }
            },
            _ => String::new(),
        }
    }

    fn eval_comparison(&self, lhs: &Token, op: CmpOp, rhs: Option<&Token>) -> bool {
        let Some(rhs) = rhs else {
            return false;
        };
        let lval = self.resolve_operand(lhs);
        let rval = self.resolve_operand(rhs);
        if op == CmpOp::Contains {
            return lval
                .to_ascii_lowercase()
                .contains(&rval.to_ascii_lowercase());
        }
        if let (Ok(ln), Ok(rn)) = (lval.parse::<f64>(), rval.parse::<f64>()) {
            return match op {
                CmpOp::Eq => (ln - rn).abs() < f64::EPSILON,
                CmpOp::Ne => (ln - rn).abs() >= f64::EPSILON,
                CmpOp::Lt => ln < rn,
                CmpOp::Le => ln <= rn,
                CmpOp::Gt => ln > rn,
                CmpOp::Ge => ln >= rn,
                CmpOp::Contains => false,
            };
        }
        match op {
            CmpOp::Eq => lval.eq_ignore_ascii_case(&rval),
            CmpOp::Ne => !lval.eq_ignore_ascii_case(&rval),
            CmpOp::Lt => lval < rval,
            CmpOp::Le => lval <= rval,
            CmpOp::Gt => lval > rval,
            CmpOp::Ge => lval >= rval,
            CmpOp::Contains => false,
        }
    }

    fn eval_atom(&self, word: &str) -> bool {
        let lower = word.to_ascii_lowercase();
        match lower.as_str() {
            "true" | "yes" | "1" => return true,
            "false" | "no" | "0" => return false,
            "logged-in" | "logged_in" | "authenticated" => {
                return self.ctx.viewer_identity_is_actual
                    && self.ctx.viewer_user_id.is_some();
            }
            "logged-out" | "logged_out" | "anonymous" => {
                return self.ctx.viewer_identity_is_actual
                    && self.ctx.viewer_user_id.is_none();
            }
            "locked" => return self.ctx.active_lock.is_some(),
            "unlocked" => return self.ctx.active_lock.is_none(),
            "has-data" | "has_data" => return extract_url_data(self.ctx.url).is_some(),
            _ => {}
        }

        if let Some((prefix, raw_spec)) = word.split_once(':') {
            let spec = unquote(raw_spec);
            match prefix.to_ascii_lowercase().as_str() {
                "tag" | "tags" => {
                    return wikidot_tag_conditions_match(spec, &self.ctx.page_info.tags);
                }
                "category" | "categories" => {
                    let category =
                        self.ctx.page_info.category.as_deref().unwrap_or("_default");
                    return wikidot_category_conditions_match(spec, category);
                }
                "lock" => {
                    return iflocked_conditions_match(spec, self.ctx.active_lock);
                }
                "user" => {
                    if !self.ctx.viewer_identity_is_actual {
                        return false;
                    }
                    return self
                        .ctx
                        .viewer_user_id
                        .is_some_and(|uid| uid.to_string() == spec);
                }
                "data" => {
                    let Some(payload) = extract_url_data(self.ctx.url) else {
                        return false;
                    };
                    if let Some((k, expected)) = spec.split_once('=') {
                        return parse_url_data_param(payload.as_ref(), k.trim())
                            .is_some_and(|actual| {
                                actual.eq_ignore_ascii_case(expected.trim())
                            });
                    }
                    return payload.eq_ignore_ascii_case(spec)
                        || parse_url_data_param(payload.as_ref(), spec).is_some();
                }
                _ => {}
            }
        }
        false
    }
}

fn unquote(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    fn test_page_info<'a>(
        category: Option<&'a str>,
        tags: &'a [&'a str],
        score: i64,
    ) -> PageInfo<'a> {
        PageInfo {
            page: Cow::Borrowed("scp-173"),
            category: category.map(Cow::Borrowed),
            site: Cow::Borrowed("scp-wiki"),
            title: Cow::Borrowed("The Sculpture"),
            alt_title: None,
            score: ScoreValue::Integer(score),
            tags: tags.iter().map(|t| Cow::Borrowed(*t)).collect(),
            language: Cow::Borrowed("en"),
        }
    }

    #[test]
    fn evaluates_combined_block_conditionals_with_elif_and_else() {
        let info = test_page_info(Some("scp"), &["safe", "euclid"], 42);
        let ctx = UnifiedConditionalContext {
            page_info: &info,
            active_lock: Some(PageLockType::Wikidot),
            viewer_user_id: None,
            viewer_identity_is_actual: true,
            url: UrlArguments {
                data: Some("route=secret&step=3"),
                ..UrlArguments::default()
            },
        };

        let mut text = concat!(
            "[[if tag:safe and category:scp and logged-out and rating >= 40]]",
            "MATCHED_COMBINED",
            "[[elif tag:keter]]",
            "KETER",
            "[[else]]",
            "FALLBACK",
            "[[/if]]\n",
            "[[if data:route=secret and lock:wikidot]]SECRET_LOCKED[[/if]]\n",
            "[[if not logged-in or rating < 0]]ANON_OR_NEG[[/if]]",
        )
        .to_owned();

        let deps = inspect_unified_if_dependencies(&text);
        assert!(deps.has_any);
        assert!(deps.page_metadata);
        assert!(deps.viewer);
        assert!(deps.url_data);
        assert!(deps.lock_state);

        resolve_unified_conditionals(&mut text, &ctx);
        assert_eq!(text, "MATCHED_COMBINED\nSECRET_LOCKED\nANON_OR_NEG");
    }

    #[test]
    fn evaluates_inline_and_nested_unified_conditionals() {
        let info = test_page_info(Some("tale"), &["canon"], 5);
        let ctx = UnifiedConditionalContext {
            page_info: &info,
            active_lock: None,
            viewer_user_id: Some(7),
            viewer_identity_is_actual: true,
            url: UrlArguments::default(),
        };

        let mut text = concat!(
            "Status: [[if logged-in | Welcome | Please sign in]]\n",
            "Tier: [[if rating >= 10 | Popular | [[if category:tale | Tale | Other]]]]\n",
            "[[if category:tale]]Outer [[if unlocked]]InnerUnlocked[[/if]][[/if]]",
        )
        .to_owned();

        resolve_unified_conditionals(&mut text, &ctx);
        assert!(text.contains("Status: Welcome"));
        assert!(text.contains("Outer InnerUnlocked"));
    }

    #[test]
    fn respects_literal_regions() {
        let info = test_page_info(None, &["alpha"], 1);
        let ctx = UnifiedConditionalContext {
            page_info: &info,
            active_lock: None,
            viewer_user_id: None,
            viewer_identity_is_actual: true,
            url: UrlArguments::default(),
        };
        let original = "[[code]][[if tag:alpha]]keep[[/if]][[/code]]";
        let mut text = original.to_owned();
        assert!(!wikitext_has_executable_unified_if(&text));
        resolve_unified_conditionals(&mut text, &ctx);
        assert_eq!(text, original);
    }

    #[test]
    fn triple_bracket_links_are_not_conditionals() {
        let info = test_page_info(None, &["alpha"], 1);
        let ctx = UnifiedConditionalContext {
            page_info: &info,
            active_lock: None,
            viewer_user_id: None,
            viewer_identity_is_actual: true,
            url: UrlArguments::default(),
        };
        for link in [
            "[[[If You Are Reading This...|x]]]",
            "[[[if logged-in|x]]]",
            "[[[if_ x]]] y [[[/if]]]",
            "[[[if_ logged-in]]] y [[[elif user:1]]] z [[[else]]] w [[[/if]]]",
        ] {
            assert_eq!(
                inspect_unified_if_dependencies(link),
                UnifiedIfDependencies::default(),
            );
            let mut text = format!("{link} [[if tag:alpha | yes | no]]");
            resolve_unified_conditionals(&mut text, &ctx);
            assert_eq!(text, format!("{link} yes"));

            let mut text = format!("[[if tag:alpha]]{link}[[else]]no[[/if]]");
            resolve_unified_conditionals(&mut text, &ctx);
            assert_eq!(text, link);
        }
    }

    #[test]
    fn deeply_nested_expressions_fail_closed_without_stack_overflow() {
        let info = test_page_info(None, &[], 0);
        let ctx = UnifiedConditionalContext {
            page_info: &info,
            active_lock: None,
            viewer_user_id: None,
            viewer_identity_is_actual: true,
            url: UrlArguments::default(),
        };
        let not_expr = format!("{}true", "!".repeat(2000));
        let _ = evaluate_condition_expr(&not_expr, &ctx);
        let paren_expr = format!("{}true{}", "(".repeat(2000), ")".repeat(2000));
        assert!(!evaluate_condition_expr(&paren_expr, &ctx));
    }
}
