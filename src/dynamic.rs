use crate::advice::{advice_for, DynamicPatternFamily};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

const MAX_EXPRESSION_BYTES: usize = 4_096;
const MAX_ALTERNATIVES: usize = 64;
const MAX_PARSE_DEPTH: usize = 8;

static ANGULAR_DOUBLE_BINDING: OnceLock<Regex> = OnceLock::new();
static ANGULAR_SINGLE_BINDING: OnceLock<Regex> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LangMode {
    Default,
    Php,
    Dart,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AnchoredPattern {
    pub prefix: String,
    pub suffix: String,
}

#[derive(Debug, Clone)]
pub struct EvaluatedReference {
    pub offset: usize,
    pub matched_text: String,
    pub exact_paths: Vec<String>,
    pub patterns: Vec<AnchoredPattern>,
    pub advice_code: &'static str,
}

#[derive(Debug, Default)]
pub struct EvaluationOutput {
    pub references: Vec<EvaluatedReference>,
    /// Spans where generic interpolation scanning must be skipped: fully
    /// expanded static expressions and Dart raw strings (`r'...'`).
    pub skip_interpolation_spans: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Alternative {
    prefix: String,
    suffix: String,
    exact: bool,
}

#[derive(Debug, Clone)]
enum Token {
    Atom(Vec<Alternative>),
    Unknown,
    Concat,
    Question,
    Colon,
    LeftParen,
    RightParen,
}

pub fn evaluate_candidates(content: &str, extension: &str) -> EvaluationOutput {
    let mode = match extension {
        "php" | "phtml" => LangMode::Php,
        "dart" => LangMode::Dart,
        _ => LangMode::Default,
    };
    let mut skip_interpolation_spans = Vec::new();
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    if mode == LangMode::Dart {
        let (dart_spans, raw_spans) = dart_string_spans(content);
        spans.extend(dart_spans);
        skip_interpolation_spans.extend(raw_spans);
    } else {
        spans.extend(angular_binding_spans(content));
    }
    spans.extend(line_expression_spans(content, mode));
    spans.sort_by_key(|(offset, end, _)| (*offset, *end));
    spans.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1 && a.2 == b.2);

    let mut references = Vec::new();
    for (offset, end_offset, expression) in spans {
        if expression.len() > MAX_EXPRESSION_BYTES {
            continue;
        }
        let (alternatives, consumed_all, expanded_interpolation) =
            evaluate_expression_full(&expression, mode, 0);
        let mut exact_paths = Vec::new();
        let mut patterns = Vec::new();
        let mut all_exact = !alternatives.is_empty();
        for alternative in alternatives {
            if alternative.exact {
                let path = normalize_path(&alternative.prefix);
                if looks_like_asset_path(&path) {
                    exact_paths.push(path);
                } else {
                    all_exact = false;
                }
            } else {
                all_exact = false;
                let prefix = normalize_fragment(&alternative.prefix);
                let suffix = normalize_fragment(&alternative.suffix);
                if prefix.contains('/') {
                    if is_pure_relative_traversal(&prefix)
                        && suffix.is_empty()
                        && is_navigation_context(content, offset)
                    {
                        continue;
                    }
                    patterns.push(AnchoredPattern { prefix, suffix });
                }
            }
        }
        // Only suppress generic interpolation regex when this span actually
        // expanded an interpolation and every resulting path is fully concrete.
        if expanded_interpolation
            && consumed_all
            && all_exact
            && !exact_paths.is_empty()
            && patterns.is_empty()
            && exact_paths
                .iter()
                .all(|path| !contains_unresolved_interpolation(path))
        {
            skip_interpolation_spans.push((offset, end_offset));
        }
        exact_paths.extend(literal_subsequence_candidates(&expression));
        exact_paths.sort();
        exact_paths.dedup();
        patterns.sort_by(|a, b| (&a.prefix, &a.suffix).cmp(&(&b.prefix, &b.suffix)));
        patterns.dedup();
        if exact_paths.is_empty() && patterns.is_empty() {
            continue;
        }
        let family = if expression.contains('?') {
            DynamicPatternFamily::TernarySuffix
        } else if expression.contains("${") || (mode == LangMode::Dart && expression.contains('$'))
        {
            DynamicPatternFamily::TemplateInterpolation
        } else if expression.contains("[src]") || expression.contains("[ngSrc]") {
            DynamicPatternFamily::FrameworkBinding
        } else {
            DynamicPatternFamily::Concatenation
        };
        references.push(EvaluatedReference {
            offset,
            matched_text: expression.chars().take(240).collect(),
            exact_paths,
            patterns,
            advice_code: advice_for(family).code,
        });
    }

    EvaluationOutput {
        references,
        skip_interpolation_spans,
    }
}

pub fn is_pure_relative_traversal(prefix: &str) -> bool {
    if !prefix.contains('/') {
        return false;
    }
    let mut saw_dot = false;
    for segment in prefix.split('/') {
        if segment.is_empty() {
            continue;
        }
        if matches!(segment, "." | "..") {
            saw_dot = true;
        } else {
            return false;
        }
    }
    saw_dot
}

pub fn is_navigation_context(content: &str, offset: usize) -> bool {
    let prefix = &content[..offset.min(content.len())];
    let window_start = floor_char_boundary(prefix, prefix.len().saturating_sub(256));
    let window = &prefix[window_start..];
    let bytes = window.as_bytes();
    let mut i = bytes.len();

    while i > 0 && bytes[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i > 0 && matches!(bytes[i - 1], b'`' | b'\'' | b'"') {
        i -= 1;
    }

    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut brace_depth = 0usize;
    let mut saw_comma_at_level = false;

    while i > 0 {
        i -= 1;
        match bytes[i] {
            b';' | b'<' | b'>' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                return false;
            }
            b',' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                saw_comma_at_level = true;
            }
            b')' => paren_depth += 1,
            b']' => bracket_depth += 1,
            b'}' => brace_depth += 1,
            b'(' => {
                if paren_depth > 0 {
                    paren_depth -= 1;
                } else if saw_comma_at_level {
                    return false;
                } else {
                    return is_navigation_callee(&window[..i]);
                }
            }
            b'[' => {
                if bracket_depth > 0 {
                    bracket_depth -= 1;
                } else {
                    saw_comma_at_level = false;
                }
            }
            b'{' => {
                if brace_depth > 0 {
                    brace_depth -= 1;
                } else {
                    saw_comma_at_level = false;
                }
            }
            b'=' if paren_depth == 0 && bracket_depth == 0 && brace_depth == 0 => {
                if bytes.get(i + 1) == Some(&b'>') || bytes.get(i + 1) == Some(&b'=') {
                    continue;
                }
                if i > 0 && matches!(bytes[i - 1], b'=' | b'!' | b'<' | b'>') {
                    i -= 1;
                    continue;
                }
                return is_router_link_attr(&window[..i]);
            }
            _ => {}
        }
    }
    false
}

fn is_navigation_callee(before_paren: &str) -> bool {
    let trimmed = before_paren.trim_end();
    let start = trimmed
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.' | '?')))
        .map_or(0, |index| index + 1);
    let callee = trimmed[start..].replace("?.", ".");
    let is_simple_match = |name: &str| {
        callee
            .strip_suffix(name)
            .is_some_and(|head| head.is_empty() || head.ends_with('.'))
    };
    if is_simple_match("navigate") || is_simple_match("navigateByUrl") {
        return true;
    }
    for method in ["router.push", "router.replace"] {
        if let Some(head) = callee.strip_suffix(method) {
            if head.is_empty() || head.ends_with('.') || head.ends_with('$') {
                return true;
            }
        }
    }
    false
}

fn is_router_link_attr(before_eq: &str) -> bool {
    let trimmed = before_eq.trim_end();
    let without_close = trimmed.strip_suffix(']').unwrap_or(trimmed).trim_end();
    let start = without_close
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))
        .map_or(0, |index| index + 1);
    let attr = &without_close[start..];
    attr == "routerLink" || attr.ends_with(".routerLink")
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn angular_binding_spans(content: &str) -> Vec<(usize, usize, String)> {
    let double = ANGULAR_DOUBLE_BINDING.get_or_init(|| {
        Regex::new(r#"(?is)\[\s*(?:src|ngSrc|attr\s*\.\s*src)\s*\]\s*=\s*"([^"]+)""#)
            .expect("valid Angular double-quoted binding regex")
    });
    let single = ANGULAR_SINGLE_BINDING.get_or_init(|| {
        Regex::new(r#"(?is)\[\s*(?:src|ngSrc|attr\s*\.\s*src)\s*\]\s*=\s*'([^']+)'"#)
            .expect("valid Angular single-quoted binding regex")
    });
    double
        .captures_iter(content)
        .chain(single.captures_iter(content))
        .filter_map(|capture| {
            capture
                .get(1)
                .map(|value| (value.start(), value.end(), value.as_str().to_owned()))
        })
        .collect()
}

type ExpressionSpan = (usize, usize, String);
type ByteSpan = (usize, usize);

fn dart_string_spans(content: &str) -> (Vec<ExpressionSpan>, Vec<ByteSpan>) {
    let bytes = content.as_bytes();
    let mut interpolated = Vec::new();
    let mut raw_spans = Vec::new();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let byte = bytes[cursor];
        if byte == b'/' && bytes.get(cursor + 1) == Some(&b'/') {
            cursor += 2;
            while cursor < bytes.len() && bytes[cursor] != b'\n' {
                cursor += 1;
            }
            continue;
        }
        if byte == b'/' && bytes.get(cursor + 1) == Some(&b'*') {
            cursor += 2;
            while cursor + 1 < bytes.len() && !(bytes[cursor] == b'*' && bytes[cursor + 1] == b'/')
            {
                cursor += 1;
            }
            cursor = (cursor + 2).min(bytes.len());
            continue;
        }
        if matches!(byte, b'\'' | b'"') {
            let is_raw = is_dart_raw_prefix(bytes, cursor);
            let triple = is_triple_quote(bytes, cursor, byte);
            if is_raw {
                let raw_start = cursor - 1;
                let end = scan_dart_raw_end(bytes, cursor, byte, triple);
                if bytes[cursor..end].contains(&b'$') {
                    raw_spans.push((raw_start, end));
                }
                cursor = end;
                continue;
            }
            let start = cursor;
            let (end, has_interp) = scan_dart_string_end(content, cursor, byte, triple);
            if has_interp && end - start <= MAX_EXPRESSION_BYTES {
                interpolated.push((start, end, content[start..end].to_owned()));
            }
            cursor = end;
            continue;
        }
        cursor += 1;
    }

    (interpolated, raw_spans)
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_dart_raw_prefix(bytes: &[u8], quote_pos: usize) -> bool {
    quote_pos > 0
        && bytes[quote_pos - 1] == b'r'
        && (quote_pos == 1 || !is_ident_byte(bytes[quote_pos - 2]))
}

fn is_triple_quote(bytes: &[u8], pos: usize, quote: u8) -> bool {
    bytes.get(pos + 1) == Some(&quote) && bytes.get(pos + 2) == Some(&quote)
}

fn scan_dart_raw_end(bytes: &[u8], start: usize, quote: u8, triple: bool) -> usize {
    let mut cursor = start + if triple { 3 } else { 1 };
    while cursor < bytes.len() {
        if triple {
            if bytes[cursor] == quote && is_triple_quote(bytes, cursor, quote) {
                return cursor + 3;
            }
        } else if bytes[cursor] == quote {
            return cursor + 1;
        } else if bytes[cursor] == b'\n' {
            return cursor;
        }
        cursor += 1;
    }
    cursor
}

fn scan_dart_string_end(content: &str, start: usize, quote: u8, triple: bool) -> (usize, bool) {
    let bytes = content.as_bytes();
    let mut cursor = start + if triple { 3 } else { 1 };
    let mut has_interp = false;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            let next_len = content[cursor + 1..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
            cursor += 1 + next_len;
            continue;
        }
        if triple {
            if bytes[cursor] == quote && is_triple_quote(bytes, cursor, quote) {
                return (cursor + 3, has_interp);
            }
        } else if bytes[cursor] == quote {
            return (cursor + 1, has_interp);
        } else if bytes[cursor] == b'\n' {
            return (cursor, has_interp);
        }
        if bytes[cursor] == b'$' {
            if bytes.get(cursor + 1) == Some(&b'{') {
                has_interp = true;
                let (_, next) = read_dart_braced(content, cursor + 2);
                cursor = next;
                continue;
            }
            if bytes.get(cursor + 1).is_some_and(|&b| is_ident_start(b)) {
                has_interp = true;
                cursor += 2;
                while cursor < bytes.len() && is_ident_byte(bytes[cursor]) {
                    cursor += 1;
                }
                continue;
            }
        }
        cursor += 1;
    }
    (cursor, has_interp)
}

/// Fallback for valid framework expressions that wrap a finite concatenation in
/// syntax the small parser intentionally does not understand (for example a
/// helper call). The first directory-like literal and final extension literal
/// are mandatory; only the bounded middle literals are optional alternatives.
fn literal_subsequence_candidates(expression: &str) -> Vec<String> {
    if !expression.contains('?') || !expression.contains('+') {
        return Vec::new();
    }
    let bytes = expression.as_bytes();
    let mut literals = Vec::new();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        if matches!(bytes[cursor], b'\'' | b'"') {
            let quote = bytes[cursor];
            let (literal, next) = read_quoted(expression, cursor, quote);
            literals.push(literal);
            cursor = next;
        } else {
            cursor += 1;
        }
    }
    let Some(anchor_index) = literals.iter().position(|literal| literal.contains('/')) else {
        return Vec::new();
    };
    let Some(extension_index) = literals
        .iter()
        .enumerate()
        .skip(anchor_index + 1)
        .rev()
        .find_map(|(index, literal)| {
            let extension = literal.split(['?', '#']).next().unwrap_or(literal);
            (extension.starts_with('.')
                && extension.len() >= 2
                && extension[1..]
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric()))
            .then_some(index)
        })
    else {
        return Vec::new();
    };
    let middle = &literals[anchor_index + 1..extension_index];
    if middle.len() >= usize::BITS as usize || (1usize << middle.len()) > MAX_ALTERNATIVES {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for mask in 0..(1usize << middle.len()) {
        let mut candidate = literals[anchor_index].clone();
        for (index, literal) in middle.iter().enumerate() {
            if mask & (1usize << index) != 0 {
                candidate.push_str(literal);
            }
        }
        candidate.push_str(&literals[extension_index]);
        let normalized = normalize_path(&candidate);
        if looks_like_asset_path(&normalized) {
            candidates.push(normalized);
        }
    }
    candidates
}

fn line_expression_spans(content: &str, mode: LangMode) -> Vec<(usize, usize, String)> {
    let is_php = mode == LangMode::Php;
    let is_dart = mode == LangMode::Dart;
    let mut spans = Vec::new();
    let mut line_offset = 0usize;
    for line in content.split_inclusive('\n') {
        let has_concat = line.contains('+')
            || (is_php && line.contains('.'))
            || (!is_dart && line.contains("${"));
        let has_literal = line.contains(['\'', '"', '`']);
        if has_concat && has_literal && line.len() <= MAX_EXPRESSION_BYTES {
            let start = line.find('=').map_or_else(
                || line.find(['\'', '"', '`']).unwrap_or(0),
                |index| index + 1,
            );
            let expression = line[start..]
                .trim()
                .trim_end_matches([';', '\n', '\r'])
                .trim();
            if !expression.is_empty() {
                let local = line[start..].find(expression).unwrap_or(0);
                let abs_start = line_offset + start + local;
                spans.push((
                    abs_start,
                    abs_start + expression.len(),
                    expression.to_owned(),
                ));
            }
            spans.extend(concatenated_literals(line, is_php).map(|index| {
                let slice = line[index..].trim_end();
                let abs_start = line_offset + index;
                (abs_start, abs_start + slice.len(), slice.to_owned())
            }));
        }
        line_offset += line.len();
    }
    spans
}

/// Start of every string literal that is followed by a concatenation operator.
/// Each quote is tried as an opening one because apostrophes in markup text make
/// it impossible to pair quotes reliably across a line.
fn concatenated_literals(line: &str, is_php: bool) -> impl Iterator<Item = usize> + '_ {
    let operator = if is_php { '.' } else { '+' };
    line.match_indices(['\'', '"', '`'])
        .map(|(index, _)| index)
        .filter(move |&index| {
            let (_, next) = read_quoted(line, index, line.as_bytes()[index]);
            line[next..].trim_start().starts_with(operator)
        })
}

fn evaluate_nested_expression(
    expression: &str,
    mode: LangMode,
    depth: usize,
) -> (Vec<Alternative>, bool) {
    let (alternatives, consumed_all, _) = evaluate_expression_full(expression, mode, depth);
    if consumed_all {
        (alternatives, true)
    } else {
        (vec![unknown()], false)
    }
}

fn evaluate_expression_full(
    expression: &str,
    mode: LangMode,
    depth: usize,
) -> (Vec<Alternative>, bool, bool) {
    if depth > MAX_PARSE_DEPTH {
        return (vec![unknown()], false, false);
    }
    let (tokens, expanded_interpolation, all_nested_consumed) = tokenize(expression, mode, depth);
    let mut parser = Parser { tokens, cursor: 0 };
    let alternatives = parser.parse_conditional(depth);
    let consumed_all = all_nested_consumed && parser.cursor == parser.tokens.len();
    (alternatives, consumed_all, expanded_interpolation)
}

fn tokenize(expression: &str, mode: LangMode, depth: usize) -> (Vec<Token>, bool, bool) {
    let is_php = mode == LangMode::Php;
    let is_dart = mode == LangMode::Dart;
    let bytes = expression.as_bytes();
    let mut tokens = Vec::new();
    let mut expanded_interpolation = false;
    let mut all_nested_consumed = true;
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'r' if is_dart
                && bytes
                    .get(cursor + 1)
                    .is_some_and(|&next| matches!(next, b'\'' | b'"'))
                && (cursor == 0 || !is_ident_byte(bytes[cursor - 1])) =>
            {
                let quote = bytes[cursor + 1];
                let triple = is_triple_quote(bytes, cursor + 1, quote);
                let inner_start = cursor + 1 + if triple { 3 } else { 1 };
                let end = scan_dart_raw_end(bytes, cursor + 1, quote, triple);
                let close_len = if triple { 3 } else { 1 };
                let inner_end = end.saturating_sub(close_len).max(inner_start);
                tokens.push(Token::Atom(vec![exact(
                    expression[inner_start..inner_end].to_owned(),
                )]));
                cursor = end;
            }
            b'\'' | b'"' => {
                let quote = bytes[cursor];
                if is_dart {
                    let (alternatives, next, expanded, nested_consumed) =
                        read_dart_string(expression, cursor, quote, depth + 1);
                    expanded_interpolation |= expanded;
                    all_nested_consumed &= nested_consumed;
                    tokens.push(Token::Atom(alternatives));
                    cursor = next;
                } else {
                    let (value, next) = read_quoted(expression, cursor, quote);
                    tokens.push(Token::Atom(vec![exact(value)]));
                    cursor = next;
                }
            }
            b'`' => {
                let (alternatives, next, expanded, nested_consumed) =
                    read_template(expression, cursor, mode, depth + 1);
                expanded_interpolation |= expanded;
                all_nested_consumed &= nested_consumed;
                tokens.push(Token::Atom(alternatives));
                cursor = next;
            }
            b'+' => {
                tokens.push(Token::Concat);
                cursor += 1;
            }
            b'.' if is_php => {
                tokens.push(Token::Concat);
                cursor += 1;
            }
            b'?' => {
                tokens.push(Token::Question);
                cursor += 1;
            }
            b':' => {
                tokens.push(Token::Colon);
                cursor += 1;
            }
            b'(' => {
                tokens.push(Token::LeftParen);
                cursor += 1;
            }
            b')' => {
                tokens.push(Token::RightParen);
                cursor += 1;
            }
            byte if byte.is_ascii_whitespace() || matches!(byte, b'{' | b'}' | b';' | b',') => {
                cursor += 1;
            }
            _ => {
                tokens.push(Token::Unknown);
                cursor += 1;
                while cursor < bytes.len()
                    && !matches!(
                        bytes[cursor],
                        b'\'' | b'"' | b'`' | b'+' | b'?' | b':' | b'(' | b')' | b'{' | b'}'
                    )
                    && !(is_php && bytes[cursor] == b'.')
                {
                    cursor += 1;
                }
            }
        }
    }
    (tokens, expanded_interpolation, all_nested_consumed)
}

struct Parser {
    tokens: Vec<Token>,
    cursor: usize,
}

impl Parser {
    fn parse_conditional(&mut self, depth: usize) -> Vec<Alternative> {
        if depth > MAX_PARSE_DEPTH {
            return vec![unknown()];
        }
        let condition = self.parse_concat(depth);
        if !matches!(self.peek(), Some(Token::Question)) {
            return condition;
        }
        self.cursor += 1;
        let truthy = self.parse_conditional(depth + 1);
        if matches!(self.peek(), Some(Token::Colon)) {
            self.cursor += 1;
            let falsy = self.parse_conditional(depth + 1);
            return bounded_union(truthy, falsy);
        }
        vec![unknown()]
    }

    fn parse_concat(&mut self, depth: usize) -> Vec<Alternative> {
        let mut value = self.parse_primary(depth);
        while matches!(self.peek(), Some(Token::Concat)) {
            self.cursor += 1;
            let right = self.parse_primary(depth);
            value = bounded_concat(value, right);
        }
        value
    }

    fn parse_primary(&mut self, depth: usize) -> Vec<Alternative> {
        match self.peek().cloned() {
            Some(Token::Atom(value)) => {
                self.cursor += 1;
                value
            }
            Some(Token::LeftParen) => {
                self.cursor += 1;
                let value = self.parse_conditional(depth + 1);
                if matches!(self.peek(), Some(Token::RightParen)) {
                    self.cursor += 1;
                    value
                } else {
                    vec![unknown()]
                }
            }
            Some(Token::Unknown) => {
                while matches!(self.peek(), Some(Token::Unknown | Token::Atom(_))) {
                    self.cursor += 1;
                }
                vec![unknown()]
            }
            _ => {
                if self.peek().is_some() {
                    self.cursor += 1;
                }
                vec![unknown()]
            }
        }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.cursor)
    }
}

fn push_char(target: &mut String, text: &str, index: usize) -> usize {
    let character = text[index..].chars().next().expect("index is inside text");
    target.push(character);
    character.len_utf8()
}

fn read_quoted(expression: &str, start: usize, quote: u8) -> (String, usize) {
    let bytes = expression.as_bytes();
    let mut value = String::new();
    let mut cursor = start + 1;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            cursor += 1 + push_char(&mut value, expression, cursor + 1);
        } else if bytes[cursor] == quote {
            return (value, cursor + 1);
        } else {
            cursor += push_char(&mut value, expression, cursor);
        }
    }
    (value, cursor)
}

fn read_template(
    expression: &str,
    start: usize,
    mode: LangMode,
    depth: usize,
) -> (Vec<Alternative>, usize, bool, bool) {
    let bytes = expression.as_bytes();
    let mut value = vec![exact(String::new())];
    let mut literal = String::new();
    let mut expanded = false;
    let mut all_consumed = true;
    let mut cursor = start + 1;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            cursor += 1 + push_char(&mut literal, expression, cursor + 1);
        } else if bytes[cursor] == b'`' {
            value = bounded_concat(value, vec![exact(literal)]);
            return (value, cursor + 1, expanded, all_consumed);
        } else if bytes[cursor] == b'$' && bytes.get(cursor + 1) == Some(&b'{') {
            expanded = true;
            value = bounded_concat(value, vec![exact(std::mem::take(&mut literal))]);
            let (inner, next) = read_braced(expression, cursor + 2);
            let (nested, consumed) = evaluate_nested_expression(inner, mode, depth + 1);
            all_consumed &= consumed;
            value = bounded_concat(value, nested);
            cursor = next;
        } else {
            cursor += push_char(&mut literal, expression, cursor);
        }
    }
    value = bounded_concat(value, vec![exact(literal)]);
    (value, cursor, expanded, all_consumed)
}

fn read_dart_string(
    expression: &str,
    start: usize,
    quote: u8,
    depth: usize,
) -> (Vec<Alternative>, usize, bool, bool) {
    let bytes = expression.as_bytes();
    let triple = is_triple_quote(bytes, start, quote);
    let mut value = vec![exact(String::new())];
    let mut literal = String::new();
    let mut expanded = false;
    let mut all_consumed = true;
    let mut cursor = start + if triple { 3 } else { 1 };
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            cursor += 1 + push_char(&mut literal, expression, cursor + 1);
        } else if triple && bytes[cursor] == quote && is_triple_quote(bytes, cursor, quote) {
            value = bounded_concat(value, vec![exact(literal)]);
            return (value, cursor + 3, expanded, all_consumed);
        } else if !triple && bytes[cursor] == quote {
            value = bounded_concat(value, vec![exact(literal)]);
            return (value, cursor + 1, expanded, all_consumed);
        } else if bytes[cursor] == b'$' && bytes.get(cursor + 1) == Some(&b'{') {
            expanded = true;
            value = bounded_concat(value, vec![exact(std::mem::take(&mut literal))]);
            let (inner, next) = read_dart_braced(expression, cursor + 2);
            let (nested, consumed) = evaluate_nested_expression(inner, LangMode::Dart, depth + 1);
            all_consumed &= consumed;
            value = bounded_concat(value, nested);
            cursor = next;
        } else if bytes[cursor] == b'$' && bytes.get(cursor + 1).is_some_and(|&b| is_ident_start(b))
        {
            expanded = true;
            value = bounded_concat(value, vec![exact(std::mem::take(&mut literal))]);
            value = bounded_concat(value, vec![unknown()]);
            cursor += 2;
            while cursor < bytes.len() && is_ident_byte(bytes[cursor]) {
                cursor += 1;
            }
        } else {
            cursor += push_char(&mut literal, expression, cursor);
        }
    }
    value = bounded_concat(value, vec![exact(literal)]);
    (value, cursor, expanded, all_consumed)
}

fn read_dart_braced(expression: &str, start: usize) -> (&str, usize) {
    let bytes = expression.as_bytes();
    let mut depth = 1usize;
    let mut cursor = start;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return (&expression[start..cursor], cursor + 1);
                }
            }
            b'\'' | b'"' => {
                let quote = bytes[cursor];
                let triple = is_triple_quote(bytes, cursor, quote);
                if is_dart_raw_prefix(bytes, cursor) {
                    cursor = scan_dart_raw_end(bytes, cursor, quote, triple);
                } else {
                    let (next, _) = scan_dart_string_end(expression, cursor, quote, triple);
                    cursor = next;
                }
                continue;
            }
            _ => {}
        }
        cursor += 1;
    }
    (&expression[start..], cursor)
}

fn read_braced(expression: &str, start: usize) -> (&str, usize) {
    let bytes = expression.as_bytes();
    let mut depth = 1usize;
    let mut cursor = start;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return (&expression[start..cursor], cursor + 1);
                }
            }
            b'\'' | b'"' | b'`' => {
                let quote = bytes[cursor];
                let (_, next) = read_quoted(expression, cursor, quote);
                cursor = next;
                continue;
            }
            _ => {}
        }
        cursor += 1;
    }
    (&expression[start..], cursor)
}

fn bounded_concat(left: Vec<Alternative>, right: Vec<Alternative>) -> Vec<Alternative> {
    let mut result = Vec::new();
    for lhs in &left {
        for rhs in &right {
            if result.len() >= MAX_ALTERNATIVES {
                return vec![unknown()];
            }
            result.push(match (lhs.exact, rhs.exact) {
                (true, true) => exact(format!("{}{}", lhs.prefix, rhs.prefix)),
                (true, false) => {
                    pattern(format!("{}{}", lhs.prefix, rhs.prefix), rhs.suffix.clone())
                }
                (false, true) => {
                    pattern(lhs.prefix.clone(), format!("{}{}", lhs.suffix, rhs.prefix))
                }
                (false, false) => pattern(lhs.prefix.clone(), rhs.suffix.clone()),
            });
        }
    }
    dedup(result)
}

fn bounded_union(mut left: Vec<Alternative>, right: Vec<Alternative>) -> Vec<Alternative> {
    left.extend(right);
    if left.len() > MAX_ALTERNATIVES {
        return vec![unknown()];
    }
    dedup(left)
}

fn dedup(values: Vec<Alternative>) -> Vec<Alternative> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

fn exact(value: String) -> Alternative {
    Alternative {
        prefix: value,
        suffix: String::new(),
        exact: true,
    }
}

fn pattern(prefix: String, suffix: String) -> Alternative {
    Alternative {
        prefix,
        suffix,
        exact: false,
    }
}

fn unknown() -> Alternative {
    pattern(String::new(), String::new())
}

fn normalize_path(value: &str) -> String {
    normalize_slashes(
        value
            .split(['?', '#'])
            .next()
            .unwrap_or(value)
            .trim()
            .trim_start_matches("./")
            .trim_start_matches('/'),
    )
}

fn normalize_fragment(value: &str) -> String {
    normalize_slashes(value.split(['?', '#']).next().unwrap_or(value).trim())
}

fn normalize_slashes(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut previous_slash = false;
    for character in value.chars() {
        let slash = matches!(character, '/' | '\\');
        if slash {
            if !previous_slash {
                result.push('/');
            }
        } else {
            result.push(character);
        }
        previous_slash = slash;
    }
    result
}

fn contains_unresolved_interpolation(value: &str) -> bool {
    value.contains('$') || value.contains("{{") || value.contains("<?")
}

fn looks_like_asset_path(value: &str) -> bool {
    value.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && !ext.is_empty()
            && ext.len() <= 12
            && ext
                .chars()
                .all(|character| character.is_ascii_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_optional_ternary_suffix() {
        let values = evaluate_expression_full(
            "'assets/img/welcome-card' + (isMobile ? '-mobile' : '') + '.svg'",
            LangMode::Default,
            0,
        )
        .0;
        let exact: HashSet<String> = values
            .into_iter()
            .filter(|value| value.exact)
            .map(|value| value.prefix)
            .collect();
        assert!(exact.contains("assets/img/welcome-card.svg"));
        assert!(exact.contains("assets/img/welcome-card-mobile.svg"));
    }

    #[test]
    fn keeps_unknown_interpolation_anchored() {
        let values =
            evaluate_expression_full("`assets/flags/${locale}.svg`", LangMode::Default, 0).0;
        assert_eq!(values, vec![pattern("assets/flags/".into(), ".svg".into())]);
    }

    #[test]
    fn expands_nested_quoted_dart_ternary() {
        let values = evaluate_expression_full(
            "'assets/images/${cond ? 'a.webp' : 'b.webp'}'",
            LangMode::Dart,
            0,
        )
        .0;
        let exact: HashSet<String> = values
            .into_iter()
            .filter(|value| value.exact)
            .map(|value| value.prefix)
            .collect();
        assert!(exact.contains("assets/images/a.webp"));
        assert!(exact.contains("assets/images/b.webp"));
    }

    #[test]
    fn fallback_expands_a_wrapped_angular_ternary() {
        let values = literal_subsequence_candidates(
            "resolve('assets/img/logo' + (mobile ? '-mobile' : '') + '.svg')",
        );
        assert!(values.contains(&"assets/img/logo.svg".to_owned()));
        assert!(values.contains(&"assets/img/logo-mobile.svg".to_owned()));
    }
}
