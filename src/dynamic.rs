use crate::advice::{advice_for, DynamicPatternFamily};
use regex::Regex;
use std::collections::HashSet;

const MAX_EXPRESSION_BYTES: usize = 4_096;
const MAX_ALTERNATIVES: usize = 64;
const MAX_PARSE_DEPTH: usize = 8;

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

pub fn evaluate_candidates(content: &str, extension: &str) -> Vec<EvaluatedReference> {
    let is_php = matches!(extension, "php" | "phtml");
    let mut spans = angular_binding_spans(content);
    spans.extend(line_expression_spans(content, is_php));
    spans.sort_by_key(|(offset, _)| *offset);
    spans.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);

    spans
        .into_iter()
        .filter_map(|(offset, expression)| {
            if expression.len() > MAX_EXPRESSION_BYTES {
                return None;
            }
            let alternatives = evaluate_expression(&expression, is_php, 0);
            let mut exact_paths = Vec::new();
            let mut patterns = Vec::new();
            for alternative in alternatives {
                if alternative.exact {
                    let path = normalize_path(&alternative.prefix);
                    if looks_like_asset_path(&path) {
                        exact_paths.push(path);
                    }
                } else {
                    let prefix = normalize_fragment(&alternative.prefix);
                    let suffix = normalize_fragment(&alternative.suffix);
                    if prefix.contains('/') {
                        patterns.push(AnchoredPattern { prefix, suffix });
                    }
                }
            }
            exact_paths.extend(literal_subsequence_candidates(&expression));
            exact_paths.sort();
            exact_paths.dedup();
            patterns.sort_by(|a, b| (&a.prefix, &a.suffix).cmp(&(&b.prefix, &b.suffix)));
            patterns.dedup();
            if exact_paths.is_empty() && patterns.is_empty() {
                return None;
            }
            let family = if expression.contains('?') {
                DynamicPatternFamily::TernarySuffix
            } else if expression.contains("${") {
                DynamicPatternFamily::TemplateInterpolation
            } else if expression.contains("[src]") || expression.contains("[ngSrc]") {
                DynamicPatternFamily::FrameworkBinding
            } else {
                DynamicPatternFamily::Concatenation
            };
            Some(EvaluatedReference {
                offset,
                matched_text: expression.chars().take(240).collect(),
                exact_paths,
                patterns,
                advice_code: advice_for(family).code,
            })
        })
        .collect()
}

fn angular_binding_spans(content: &str) -> Vec<(usize, String)> {
    let double = Regex::new(r#"(?is)\[\s*(?:src|ngSrc|attr\s*\.\s*src)\s*\]\s*=\s*"([^"]+)""#)
        .expect("valid Angular double-quoted binding regex");
    let single = Regex::new(r#"(?is)\[\s*(?:src|ngSrc|attr\s*\.\s*src)\s*\]\s*=\s*'([^']+)'"#)
        .expect("valid Angular single-quoted binding regex");
    double
        .captures_iter(content)
        .chain(single.captures_iter(content))
        .filter_map(|capture| {
            capture
                .get(1)
                .map(|value| (value.start(), value.as_str().to_owned()))
        })
        .collect()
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

fn line_expression_spans(content: &str, is_php: bool) -> Vec<(usize, String)> {
    let mut spans = Vec::new();
    let mut line_offset = 0usize;
    for line in content.split_inclusive('\n') {
        let has_concat =
            line.contains('+') || (is_php && line.contains('.')) || line.contains("${");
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
                spans.push((line_offset + start + local, expression.to_owned()));
            }
            spans.extend(
                concatenated_literals(line, is_php)
                    .map(|index| (line_offset + index, line[index..].trim_end().to_owned())),
            );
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

fn evaluate_expression(expression: &str, is_php: bool, depth: usize) -> Vec<Alternative> {
    if depth > MAX_PARSE_DEPTH {
        return vec![unknown()];
    }
    let tokens = tokenize(expression, is_php, depth);
    let mut parser = Parser { tokens, cursor: 0 };
    parser.parse_conditional(depth)
}

fn tokenize(expression: &str, is_php: bool, depth: usize) -> Vec<Token> {
    let bytes = expression.as_bytes();
    let mut tokens = Vec::new();
    let mut cursor = 0usize;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\'' | b'"' => {
                let quote = bytes[cursor];
                let (value, next) = read_quoted(expression, cursor, quote);
                tokens.push(Token::Atom(vec![exact(value)]));
                cursor = next;
            }
            b'`' => {
                let (alternatives, next) = read_template(expression, cursor, is_php, depth + 1);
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
    tokens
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
                }
                value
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
    is_php: bool,
    depth: usize,
) -> (Vec<Alternative>, usize) {
    let bytes = expression.as_bytes();
    let mut value = vec![exact(String::new())];
    let mut literal = String::new();
    let mut cursor = start + 1;
    while cursor < bytes.len() {
        if bytes[cursor] == b'\\' && cursor + 1 < bytes.len() {
            cursor += 1 + push_char(&mut literal, expression, cursor + 1);
        } else if bytes[cursor] == b'`' {
            value = bounded_concat(value, vec![exact(literal)]);
            return (value, cursor + 1);
        } else if bytes[cursor] == b'$' && bytes.get(cursor + 1) == Some(&b'{') {
            value = bounded_concat(value, vec![exact(std::mem::take(&mut literal))]);
            let (inner, next) = read_braced(expression, cursor + 2);
            value = bounded_concat(value, evaluate_expression(inner, is_php, depth + 1));
            cursor = next;
        } else {
            cursor += push_char(&mut literal, expression, cursor);
        }
    }
    value = bounded_concat(value, vec![exact(literal)]);
    (value, cursor)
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
        let values = evaluate_expression(
            "'assets/img/il-binding-poslite' + (isMobile ? '-mobile' : '') + '.svg'",
            false,
            0,
        );
        let exact: HashSet<String> = values
            .into_iter()
            .filter(|value| value.exact)
            .map(|value| value.prefix)
            .collect();
        assert!(exact.contains("assets/img/il-binding-poslite.svg"));
        assert!(exact.contains("assets/img/il-binding-poslite-mobile.svg"));
    }

    #[test]
    fn keeps_unknown_interpolation_anchored() {
        let values = evaluate_expression("`assets/flags/${locale}.svg`", false, 0);
        assert_eq!(values, vec![pattern("assets/flags/".into(), ".svg".into())]);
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
