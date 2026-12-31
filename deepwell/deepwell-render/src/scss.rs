use std::collections::HashMap;

const MAX_SCSS_NESTING_DEPTH: usize = 16;
const MAX_SCSS_MIXIN_DEPTH: usize = 8;
const MAX_SCSS_OUTPUT_BYTES: usize = 256 * 1024;
const MAX_SCSS_COMBINED_SELECTORS: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScssError {
    pub message: String,
}

impl std::fmt::Display for ScssError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

type MixinParams = Vec<(String, Option<String>)>;

#[derive(Clone, Debug)]
struct MixinDef {
    params: MixinParams,
    body: String,
}

#[derive(Clone, Debug, Default)]
struct ScssEnv {
    vars: HashMap<String, String>,
    mixins: HashMap<String, MixinDef>,
}

pub fn strip_scss_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_url = false;

    while i < bytes.len() {
        let ch = bytes[i];
        if !in_single && !in_double && !in_url && ch == b'/' && i + 1 < bytes.len() {
            if bytes[i + 1] == b'/' {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                continue;
            }
        }

        if ch == b'\'' && !in_double {
            in_single = !in_single;
        } else if ch == b'"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double {
            if bytes[i..].len() >= 4 && bytes[i..i + 4].eq_ignore_ascii_case(b"url(") {
                in_url = true;
            } else if in_url && ch == b')' {
                in_url = false;
            }
        }

        let chr = input[i..].chars().next().unwrap();
        out.push(chr);
        i += chr.len_utf8();
    }

    out
}

fn substitute_vars(
    input: &str,
    vars: &HashMap<String, String>,
) -> Result<String, ScssError> {
    let mut out = String::with_capacity(input.len().min(MAX_SCSS_OUTPUT_BYTES));
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'{'
            && let Some(rel_end) = input[i + 2..].find('}')
        {
            let inner = input[i + 2..i + 2 + rel_end].trim();
            let replaced = substitute_vars(inner, vars)?;
            if out.len().saturating_add(replaced.len()) > MAX_SCSS_OUTPUT_BYTES {
                return Err(ScssError {
                    message: "compiled SCSS output exceeded maximum size".to_owned(),
                });
            }
            out.push_str(&replaced);
            i = i + 2 + rel_end + 1;
            continue;
        }
        if bytes[i] == b'$' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric()
                    || bytes[end] == b'-'
                    || bytes[end] == b'_')
            {
                end += 1;
            }
            if end > start {
                let name = &input[start..end];
                if let Some(val) = vars.get(name) {
                    if out.len().saturating_add(val.len()) > MAX_SCSS_OUTPUT_BYTES {
                        return Err(ScssError {
                            message: "compiled SCSS output exceeded maximum size"
                                .to_owned(),
                        });
                    }
                    out.push_str(val);
                    i = end;
                    continue;
                }
            }
        }
        let chr = input[i..].chars().next().unwrap();
        if out.len().saturating_add(chr.len_utf8()) > MAX_SCSS_OUTPUT_BYTES {
            return Err(ScssError {
                message: "compiled SCSS output exceeded maximum size".to_owned(),
            });
        }
        out.push(chr);
        i += chr.len_utf8();
    }
    Ok(out)
}

fn split_top_level_commas(input: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    let mut quote = None;
    input.split(move |character| {
        match (quote, character) {
            (Some(open), _) => {
                if character == open {
                    quote = None;
                }
            }
            (None, '"' | '\'') => quote = Some(character),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth = depth.saturating_sub(1),
            _ => return character == ',' && depth == 0,
        }
        false
    })
}

fn combine_selectors(
    parents: &[String],
    child_raw: &str,
) -> Result<Vec<String>, ScssError> {
    let children: Vec<&str> = split_top_level_commas(child_raw)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parents.is_empty() {
        if children.len() > MAX_SCSS_COMBINED_SELECTORS {
            return Err(ScssError {
                message: "SCSS selector expansion limit exceeded".to_owned(),
            });
        }
        return Ok(children.into_iter().map(str::to_owned).collect());
    }
    let total = parents
        .len()
        .checked_mul(children.len())
        .filter(|&count| count <= MAX_SCSS_COMBINED_SELECTORS)
        .ok_or_else(|| ScssError {
            message: "SCSS selector expansion limit exceeded".to_owned(),
        })?;
    let mut combined = Vec::with_capacity(total);
    for parent in parents {
        for child in &children {
            if child.contains('&') {
                combined.push(child.replace('&', parent));
            } else {
                combined.push(format!("{parent} {child}"));
            }
        }
    }
    Ok(combined)
}

fn find_matching_brace(input: &str, open_idx: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut i = open_idx;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'\'' && !in_double {
            in_single = !in_single;
        } else if ch == b'"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double {
            if ch == b'{' {
                depth += 1;
            } else if ch == b'}' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        i += 1;
    }
    None
}

fn find_statement_end(input: &str, start: usize) -> Option<(usize, char)> {
    let bytes = input.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut paren_depth = 0usize;
    let mut i = start;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == b'\'' && !in_double {
            in_single = !in_single;
        } else if ch == b'"' && !in_single {
            in_double = !in_double;
        } else if !in_single && !in_double {
            if bytes[i..].starts_with(b"#{")
                && let Some(length) = input[i..].find('}')
            {
                i += length + 1;
                continue;
            }
            match ch {
                b'(' => paren_depth += 1,
                b')' => paren_depth = paren_depth.saturating_sub(1),
                b';' if paren_depth == 0 => return Some((i, ';')),
                b'{' if paren_depth == 0 => return Some((i, '{')),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn parse_mixin_header(header: &str) -> Option<(String, MixinParams)> {
    let rest = header.strip_prefix("@mixin")?.trim();
    if let Some(paren_idx) = rest.find('(') {
        let name = rest[..paren_idx].trim().to_owned();
        let close_idx = rest.rfind(')')?;
        if close_idx <= paren_idx {
            return None;
        }
        let args_str = rest[paren_idx + 1..close_idx].trim();
        let mut params = Vec::new();
        if !args_str.is_empty() {
            for part in split_top_level_commas(args_str) {
                let part = part.trim();
                if let Some((p_name, default_val)) = part.split_once(':') {
                    let key = p_name.trim().trim_start_matches('$').to_owned();
                    params.push((key, Some(default_val.trim().to_owned())));
                } else {
                    let key = part.trim_start_matches('$').to_owned();
                    if !key.is_empty() {
                        params.push((key, None));
                    }
                }
            }
        }
        Some((name, params))
    } else {
        let name = rest.to_owned();
        (!name.is_empty()).then_some((name, Vec::new()))
    }
}

fn parse_include_stmt(stmt: &str) -> Option<(String, Vec<String>)> {
    let rest = stmt.strip_prefix("@include")?.trim();
    if let Some(paren_idx) = rest.find('(') {
        let name = rest[..paren_idx].trim().to_owned();
        let close_idx = rest.rfind(')')?;
        if close_idx <= paren_idx {
            return None;
        }
        let args_str = rest[paren_idx + 1..close_idx].trim();
        let args = if args_str.is_empty() {
            Vec::new()
        } else {
            split_top_level_commas(args_str)
                .map(|s| s.trim().to_owned())
                .collect()
        };
        Some((name, args))
    } else {
        let name = rest.to_owned();
        (!name.is_empty()).then_some((name, Vec::new()))
    }
}

fn compile_block(
    body: &str,
    parents: &[String],
    env: &mut ScssEnv,
    depth: usize,
    mixin_depth: usize,
    output: &mut String,
) -> Result<(), ScssError> {
    if depth > MAX_SCSS_NESTING_DEPTH {
        return Err(ScssError {
            message: "SCSS nesting depth limit exceeded".to_owned(),
        });
    }
    if mixin_depth > MAX_SCSS_MIXIN_DEPTH {
        return Err(ScssError {
            message: "SCSS mixin expansion depth limit exceeded".to_owned(),
        });
    }

    let mut declarations = Vec::new();
    let mut child_blocks = Vec::new();
    let mut cursor = 0;

    while cursor < body.len() {
        while cursor < body.len() && body.as_bytes()[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= body.len() {
            break;
        }

        let (end_idx, delim) =
            find_statement_end(body, cursor).unwrap_or((body.len(), ';'));

        let head = body[cursor..end_idx].trim();
        if delim == ';' {
            cursor = end_idx + 1;
            if head.starts_with('$') {
                if let Some((var_name, raw_val)) = head.split_once(':') {
                    let name = var_name.trim().trim_start_matches('$').to_owned();
                    let raw_val = raw_val.trim();
                    let (val_str, is_default) =
                        if let Some(stripped) = raw_val.strip_suffix("!default") {
                            (stripped.trim(), true)
                        } else {
                            (raw_val, false)
                        };
                    if !is_default || !env.vars.contains_key(&name) {
                        let resolved = substitute_vars(val_str, &env.vars)?;
                        env.vars.insert(name, resolved);
                    }
                }
            } else if head.starts_with("@include") {
                if let Some((mixin_name, args)) = parse_include_stmt(head)
                    && let Some(mixin) = env.mixins.get(&mixin_name).cloned()
                {
                    let mut child_env = env.clone();
                    for (idx, (param_name, default_val)) in
                        mixin.params.iter().enumerate()
                    {
                        let val = args
                            .get(idx)
                            .cloned()
                            .or_else(|| default_val.clone())
                            .unwrap_or_default();
                        let resolved = substitute_vars(&val, &env.vars)?;
                        child_env.vars.insert(param_name.clone(), resolved);
                    }
                    let mut mixin_out = String::new();
                    compile_block(
                        &mixin.body,
                        parents,
                        &mut child_env,
                        depth,
                        mixin_depth + 1,
                        &mut mixin_out,
                    )?;
                    child_blocks.push(mixin_out);
                }
            } else if head.starts_with('@') {
                let resolved = substitute_vars(head, &env.vars)?;
                child_blocks.push(format!("{resolved};\n"));
            } else if let Some((prop, val)) = head.split_once(':') {
                declarations.push(format!(
                    "{}: {};",
                    substitute_vars(prop.trim(), &env.vars)?,
                    substitute_vars(val.trim(), &env.vars)?
                ));
            }
        } else {
            let Some(close_idx) = find_matching_brace(body, end_idx) else {
                return Err(ScssError {
                    message: "unclosed '{' in SCSS block".to_owned(),
                });
            };
            let inner = &body[end_idx + 1..close_idx];
            cursor = close_idx + 1;

            if head.starts_with("@mixin") {
                if let Some((name, params)) = parse_mixin_header(head) {
                    env.mixins.insert(
                        name,
                        MixinDef {
                            params,
                            body: inner.to_owned(),
                        },
                    );
                }
            } else if head.starts_with("@media")
                || head.starts_with("@supports")
                || head.starts_with("@container")
            {
                let resolved_head = substitute_vars(head, &env.vars)?;
                let mut nested_env = env.clone();
                let mut inner_out = String::new();
                compile_block(
                    inner,
                    parents,
                    &mut nested_env,
                    depth + 1,
                    mixin_depth,
                    &mut inner_out,
                )?;
                if !inner_out.trim().is_empty() {
                    child_blocks.push(format!("{resolved_head} {{\n{inner_out}}}\n"));
                }
            } else if head.starts_with("@keyframes")
                || head.starts_with("@-webkit-keyframes")
                || head.starts_with("@font-face")
            {
                let resolved_head = substitute_vars(head, &env.vars)?;
                let resolved_inner = substitute_vars(inner.trim(), &env.vars)?;
                child_blocks.push(format!("{resolved_head} {{\n{resolved_inner}\n}}\n"));
            } else {
                let resolved_head = substitute_vars(head, &env.vars)?;
                let next_parents = combine_selectors(parents, &resolved_head)?;
                let mut nested_env = env.clone();
                let mut inner_out = String::new();
                compile_block(
                    inner,
                    &next_parents,
                    &mut nested_env,
                    depth + 1,
                    mixin_depth,
                    &mut inner_out,
                )?;
                child_blocks.push(inner_out);
            }
        }
    }

    if !declarations.is_empty() && !parents.is_empty() {
        output.push_str(&parents.join(", "));
        output.push_str(" {\n");
        for decl in declarations {
            output.push_str("  ");
            output.push_str(&decl);
            output.push('\n');
        }
        output.push_str("}\n");
    }

    for block in child_blocks {
        output.push_str(&block);
        if output.len() > MAX_SCSS_OUTPUT_BYTES {
            return Err(ScssError {
                message: "compiled SCSS output exceeded maximum size".to_owned(),
            });
        }
    }

    Ok(())
}

pub fn compile_scss(input: &str) -> Result<String, ScssError> {
    let stripped = strip_scss_comments(input);
    let mut env = ScssEnv::default();
    let mut output = String::new();
    compile_block(&stripped, &[], &mut env, 0, 0, &mut output)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_variables_nesting_parent_selector_and_media_bubbling() {
        let scss = r#"
// Theme colors
$accent: #b01;
$accent: #000 !default;

.card {
  color: $accent;
  background: url(https://example.com/bg.png);
  &:hover {
    border-color: $accent;
  }
  .title {
    font-weight: bold;
  }
  @media (max-width: 600px) {
    padding: 4px;
  }
}
"#;
        let css = compile_scss(scss).expect("valid scss");
        assert!(css.contains(".card {\n  color: #b01;"), "{css}");
        assert!(css.contains("url(https://example.com/bg.png)"), "{css}");
        assert!(
            css.contains(".card:hover {\n  border-color: #b01;"),
            "{css}"
        );
        assert!(
            css.contains(".card .title {\n  font-weight: bold;"),
            "{css}"
        );
        assert!(
            css.contains("@media (max-width: 600px) {\n.card {\n  padding: 4px;\n}\n}"),
            "{css}"
        );
    }

    #[test]
    fn compiles_mixins_with_defaults_and_rejects_unclosed_blocks() {
        let scss = r#"
@mixin pill($bg: #eee, $fg: #222) {
  background: $bg;
  color: $fg;
}
.tag {
  @include pill(#111);
}
"#;
        let css = compile_scss(scss).expect("valid mixin scss");
        assert!(
            css.contains(".tag {\n  background: #111;\n  color: #222;\n}"),
            "{css}"
        );
        assert!(compile_scss(".broken { color: red;").is_err());
    }

    #[test]
    fn handles_utf8_boundaries_inverted_parens_and_expansion_limits_without_panicking() {
        assert_eq!(
            strip_scss_comments("a\u{00e9}\u{00e9}"),
            "a\u{00e9}\u{00e9}"
        );
        assert!(compile_scss("a\u{00e9}\u{00e9}").is_ok());
        assert!(compile_scss("@mixin a\")(\" {}").is_ok());
        assert!(compile_scss("@include a\")(\";").is_ok());

        let mut nested = String::new();
        for _ in 0..17 {
            nested.push_str("a,b,c,d,e,f,g,h { ");
        }
        nested.push_str("color: red;");
        for _ in 0..17 {
            nested.push_str(" }");
        }
        assert!(compile_scss(&nested).is_err());

        let mut doubling = String::from("$v0: xxxxxxxx;");
        for idx in 1..=20 {
            doubling.push_str(&format!("$v{idx}: $v{} $v{};", idx - 1, idx - 1));
        }
        doubling.push_str(".x { content: $v20; }");
        assert!(compile_scss(&doubling).is_err());
    }

    fn compile(input: &str) -> String {
        compile_scss(input).unwrap_or_else(|error| panic!("{input}: {error}"))
    }

    fn error(input: &str) -> String {
        compile_scss(input).unwrap_err().to_string()
    }

    #[test]
    fn comments_are_stripped_outside_strings_and_urls() {
        assert_eq!(
            strip_scss_comments(concat!(
                "a /* one\n * two */ b // tail\n",
                "'/* kept */' \"// kept\" URL(//cdn/x) / c /* open",
            )),
            "a  b \n'/* kept */' \"// kept\" URL(//cdn/x) / c ",
        );
    }

    #[test]
    fn interpolation_and_unknown_variables() {
        assert_eq!(
            compile(
                "$side: left; $n: 2; .a-#{ $side } { margin-#{$side}: #{$n}px $unknown; }"
            ),
            ".a-left {\n  margin-left: 2px $unknown;\n}\n",
        );
    }

    #[test]
    fn quoted_braces_and_separators_stay_inside_their_statement() {
        assert_eq!(
            compile(".a { content: '}{;'; &::after { content: \"};\"; } color: red }"),
            ".a {\n  content: '}{;';\n  color: red;\n}\n.a::after {\n  content: \"};\";\n}\n",
        );
    }

    #[test]
    fn last_statement_may_omit_its_semicolon() {
        assert_eq!(
            compile("@mixin m { color: red } .a { @include m }"),
            ".a {\n  color: red;\n}\n",
        );
        assert_eq!(
            compile(".a { $x: 1px; width: $x; $y: 2px }"),
            ".a {\n  width: 1px;\n}\n"
        );
        assert_eq!(compile("@import 'x'"), "@import 'x';\n");
    }

    #[test]
    fn mixins_accept_every_argument_form() {
        let mixins = concat!(
            "@mixin plain { top: 0; } ",
            "@mixin empty() { left: 0; } ",
            "@mixin color($c, $d: rgba(0, 0, 0, .5)) { color: $c; background: $d; } ",
        );
        for (include, declarations) in [
            ("plain", "  top: 0;\n"),
            ("plain()", "  top: 0;\n"),
            ("empty()", "  left: 0;\n"),
            (
                "color(red)",
                "  color: red;\n  background: rgba(0, 0, 0, .5);\n",
            ),
            (
                "color(rgb(1, 2, 3), 'a,b')",
                "  color: rgb(1, 2, 3);\n  background: 'a,b';\n",
            ),
        ] {
            assert_eq!(
                compile(&format!("{mixins}.a {{ @include {include}; }}")),
                format!(".a {{\n{declarations}}}\n"),
                "{include}",
            );
        }
        assert_eq!(
            compile(&format!("{mixins}.a {{ @include missing; @include ; }}")),
            ""
        );
    }

    #[test]
    fn at_rules_keep_their_nesting() {
        assert_eq!(
            compile(concat!(
                "$t: 10%; @import url(x.css); ",
                "@keyframes spin { from { top: 0 } to { top: $t } } ",
                "@supports (display: grid) { } ",
                "@media print { .a, .b { .c { top: 0; } } }",
            )),
            concat!(
                "@import url(x.css);\n",
                "@keyframes spin {\nfrom { top: 0 } to { top: 10% }\n}\n",
                "@media print {\n.a .c, .b .c {\n  top: 0;\n}\n}\n",
            ),
        );
    }

    #[test]
    fn selector_lists_split_only_at_top_level_commas() {
        assert_eq!(
            compile(".p, .q { &:not(.a, .b), [data-x='1,2'] { top: 0; } }"),
            concat!(
                ".p:not(.a, .b), .p [data-x='1,2'], ",
                ".q:not(.a, .b), .q [data-x='1,2'] {\n  top: 0;\n}\n",
            ),
        );
    }

    #[test]
    fn statements_without_a_property_are_dropped() {
        assert_eq!(
            compile(".a { stray; $novalue; top: 0; }"),
            ".a {\n  top: 0;\n}\n"
        );
    }

    #[test]
    fn expansion_limits_report_their_cause() {
        let nested = format!("{}top: 0;{}", "a { ".repeat(17), "}".repeat(17));
        assert_eq!(error(&nested), "SCSS nesting depth limit exceeded");
        assert_eq!(
            error("@mixin m { @include m; } .a { @include m; }"),
            "SCSS mixin expansion depth limit exceeded",
        );
        assert_eq!(
            error(&format!("{} {{ top: 0; }}", vec!["a"; 4097].join(","))),
            "SCSS selector expansion limit exceeded",
        );
        assert_eq!(
            error(&format!(
                "{0} {{ {0} {{ top: 0; }} }}",
                vec!["a"; 65].join(",")
            )),
            "SCSS selector expansion limit exceeded",
        );
        assert_eq!(error(".a { top: 0;"), "unclosed '{' in SCSS block");
    }

    #[test]
    fn output_size_is_bounded_on_every_path() {
        let message = "compiled SCSS output exceeded maximum size";
        let big = "x".repeat(200 * 1024);

        assert_eq!(error(&format!("$b: {big}; .a {{ top: $b$b; }}")), message);
        assert_eq!(
            error(&format!("$b: {big}; .a {{ top: #{{$b}}#{{$b}}; }}")),
            message
        );
        assert_eq!(
            error(&format!("$b: {big}; .a {{ top: {big}{big}; }}")),
            message
        );
        assert_eq!(
            error(&format!(".a {{ top: {big}; }} .b {{ top: {big}; }}")),
            message,
        );
    }

    #[test]
    fn unknown_variables_are_left_as_written() {
        let css = compile_scss(".a { color: $missing; width: $; }").expect("valid scss");
        assert!(css.contains("color: $missing;"), "{css}");
        assert!(css.contains("width: $;"), "{css}");
    }

    #[test]
    fn a_trailing_comma_adds_no_mixin_parameter() {
        let css =
            compile_scss("@mixin tint($c,) { color: $c; }\n.a { @include tint(red); }")
                .expect("valid scss");
        assert!(css.contains(".a {\n  color: red;"), "{css}");
    }
}
