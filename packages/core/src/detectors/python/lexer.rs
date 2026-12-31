use std::ops::Range;

use super::MAX_NESTING;
use crate::coverage::Problem;
use crate::detectors::MAX_TOKENS;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind<'a> {
    Name(&'a str),
    Text(Option<&'a str>),
    Symbol(u8),
    Walrus,
    Break { newline: bool },
}

pub(super) struct Token<'a> {
    pub(super) kind: Kind<'a>,
    pub(super) line: usize,
    pub(super) close: usize,
}

pub(super) fn lex(text: &str) -> (Vec<Token<'_>>, Option<Problem>) {
    let source = text.as_bytes();
    let mut tokens: Vec<Token<'_>> = Vec::new();
    let mut stack = Vec::<(u8, usize)>::new();
    let mut line = 1;
    let mut cursor = 0;
    let mut complete = 0;
    let mut problem = None;
    while let Some(&byte) = source.get(cursor) {
        let start = cursor;
        let start_line = line;
        cursor += 1;
        if tokens.len() == MAX_TOKENS || stack.len() > MAX_NESTING {
            problem = Some(Problem::Budget);
            break;
        }
        let kind = match byte {
            b' ' | b'\t' | b'\r' | 12 => continue,
            b'#' => {
                cursor += source[cursor..]
                    .iter()
                    .take_while(|byte| **byte != b'\n')
                    .count();
                continue;
            }
            b'\\'
                if source[cursor..].starts_with(b"\n") || source[cursor..].starts_with(b"\r\n") =>
            {
                cursor += if source[cursor] == b'\r' { 2 } else { 1 };
                line += 1;
                continue;
            }
            b'\n' => {
                line += 1;
                if !stack.is_empty() {
                    continue;
                }
                Kind::Break { newline: true }
            }
            b';' if stack.is_empty() => Kind::Break { newline: false },
            b':' if source.get(cursor) == Some(&b'=') => {
                cursor += 1;
                Kind::Walrus
            }
            _ => {
                let mut quote_at = start;
                let mut prefixed = false;
                if identifier(byte) {
                    cursor += source[cursor..]
                        .iter()
                        .take_while(|byte| identifier(**byte))
                        .count();
                    let name = &text[start..cursor];
                    if source
                        .get(cursor)
                        .is_some_and(|byte| matches!(byte, b'\'' | b'"'))
                        && matches!(
                            name.to_ascii_lowercase().as_str(),
                            "r" | "b" | "u" | "f" | "fr" | "rf" | "br" | "rb" | "t" | "tr" | "rt"
                        )
                    {
                        if name
                            .bytes()
                            .any(|byte| matches!(byte.to_ascii_lowercase(), b'f' | b't'))
                        {
                            problem = Some(Problem::UnsupportedSyntax);
                            break;
                        }
                        prefixed =
                            !name.eq_ignore_ascii_case("r") && !name.eq_ignore_ascii_case("u");
                        quote_at = cursor;
                    } else {
                        tokens.push(Token {
                            kind: Kind::Name(name),
                            line: start_line,
                            close: 0,
                        });
                        continue;
                    }
                }
                if matches!(source[quote_at], b'\'' | b'"') {
                    let Some((end, value, newlines)) = quoted(text, quote_at) else {
                        problem = Some(Problem::MalformedSyntax);
                        break;
                    };
                    cursor = end;
                    line += newlines;
                    Kind::Text(if prefixed { None } else { value })
                } else {
                    if byte >= 128 {
                        continue;
                    }
                    match byte {
                        b'(' | b'[' | b'{' => stack.push((byte, tokens.len())),
                        b')' | b']' | b'}' => {
                            let expected = match byte {
                                b')' => b'(',
                                b']' => b'[',
                                _ => b'{',
                            };
                            let Some((_, index)) =
                                stack.pop().filter(|(open, _)| *open == expected)
                            else {
                                problem = Some(Problem::MalformedSyntax);
                                break;
                            };
                            tokens[index].close = tokens.len();
                        }
                        _ => {}
                    }
                    Kind::Symbol(byte)
                }
            }
        };
        tokens.push(Token {
            kind,
            line: start_line,
            close: 0,
        });
        if matches!(kind, Kind::Break { .. }) {
            complete = tokens.len();
        }
    }
    if !stack.is_empty() {
        problem = problem.or(Some(Problem::MalformedSyntax));
    }
    if problem.is_some() {
        tokens.truncate(complete);
    }
    (tokens, problem)
}

fn identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 128
}

fn quoted(text: &str, start: usize) -> Option<(usize, Option<&str>, usize)> {
    let source = text.as_bytes();
    let quote = source[start];
    let triple = source
        .get(start..start + 3)
        .is_some_and(|prefix| prefix == [quote; 3]);
    let width = if triple { 3 } else { 1 };
    let content = start + width;
    let mut cursor = content;
    let mut newlines = 0;
    let mut literal = !triple;
    while let Some(&byte) = source.get(cursor) {
        if byte == quote && (!triple || source.get(cursor..cursor + 3) == Some(&[quote; 3])) {
            return Some((
                cursor + width,
                literal.then(|| &text[content..cursor]),
                newlines,
            ));
        }
        if byte == b'\\' {
            literal = false;
            cursor += 1;
            if source.get(cursor) == Some(&b'\r') && source.get(cursor + 1) == Some(&b'\n') {
                cursor += 1;
            }
            if source.get(cursor) == Some(&b'\n') {
                newlines += 1;
            }
        } else if byte == b'\n' {
            if !triple {
                return None;
            }
            newlines += 1;
        }
        cursor += 1;
    }
    None
}

pub(super) fn kind<'a>(tokens: &[Token<'a>], index: usize) -> Option<Kind<'a>> {
    tokens.get(index).map(|token| token.kind)
}

pub(super) fn argument_end(tokens: &[Token<'_>], mut index: usize, end: usize) -> usize {
    while index < end {
        match tokens[index].kind {
            Kind::Symbol(b',') => break,
            Kind::Name("lambda") => index = lambda_end(tokens, index, end),
            _ => index = index.max(tokens[index].close) + 1,
        }
    }
    index
}

pub(super) fn comma_separated<'t>(
    tokens: &'t [Token<'_>],
    mut start: usize,
    end: usize,
) -> impl Iterator<Item = Range<usize>> + 't {
    std::iter::from_fn(move || {
        if start >= end {
            return None;
        }
        let next = argument_end(tokens, start, end);
        let argument = start..next;
        start = next + 1;
        Some(argument)
    })
}

pub(super) fn is_iterable_unpacking(tokens: &[Token<'_>], start: usize) -> bool {
    kind(tokens, start) == Some(Kind::Symbol(b'*'))
        && kind(tokens, start + 1) != Some(Kind::Symbol(b'*'))
}

pub(super) fn is_keyword_argument(tokens: &[Token<'_>], start: usize) -> bool {
    match (kind(tokens, start), kind(tokens, start + 1)) {
        (Some(Kind::Symbol(b'*')), Some(Kind::Symbol(b'*'))) => true,
        (Some(Kind::Name(_)), Some(Kind::Symbol(b'='))) => {
            kind(tokens, start + 2) != Some(Kind::Symbol(b'='))
        }
        _ => false,
    }
}

pub(super) fn simple_assignment<'a>(tokens: &[Token<'a>], start: usize) -> Option<&'a str> {
    match (
        kind(tokens, start),
        kind(tokens, start + 1),
        kind(tokens, start + 2),
    ) {
        (Some(Kind::Name(name)), Some(Kind::Symbol(b'=')), value)
            if value != Some(Kind::Symbol(b'=')) =>
        {
            Some(name)
        }
        _ => None,
    }
}

pub(super) fn is_empty_iterable_literal(tokens: &[Token<'_>], mut range: Range<usize>) -> bool {
    while range.start < range.end {
        let token = &tokens[range.start];
        match token.kind {
            Kind::Text(Some("")) => return range.len() == 1,
            Kind::Symbol(b'(' | b'[' | b'{') if token.close + 1 == range.end => {
                if range.len() == 2 {
                    return true;
                }
                if token.kind != Kind::Symbol(b'(') {
                    return false;
                }
                range = range.start + 1..token.close;
            }
            _ => return false,
        }
    }
    false
}

pub(super) fn expression_end(
    tokens: &[Token<'_>],
    mut index: usize,
) -> (usize, Option<(usize, usize)>) {
    let start = index;
    let mut condition = None;
    let mut conditional = None;
    while index < tokens.len() {
        match tokens[index].kind {
            Kind::Symbol(b',' | b':') => break,
            Kind::Name("lambda") => {
                index = lambda_end(tokens, index, tokens.len());
                continue;
            }
            Kind::Name("if") if index > start => {
                condition.get_or_insert(index);
            }
            Kind::Name("else") => {
                if let Some(condition) = condition {
                    conditional.get_or_insert((condition, index));
                }
            }
            _ => {}
        }
        index = index.max(tokens[index].close) + 1;
    }
    (index, conditional)
}

pub(super) fn is_call(tokens: &[Token<'_>], open: usize) -> bool {
    if kind(tokens, open) != Some(Kind::Symbol(b'(')) {
        return false;
    }
    match open.checked_sub(1).and_then(|index| kind(tokens, index)) {
        Some(Kind::Name(name)) => !matches!(
            name,
            "and"
                | "as"
                | "assert"
                | "await"
                | "elif"
                | "else"
                | "except"
                | "for"
                | "from"
                | "if"
                | "in"
                | "is"
                | "lambda"
                | "not"
                | "or"
                | "raise"
                | "return"
                | "while"
                | "with"
                | "yield"
        ),
        Some(Kind::Symbol(b')' | b']' | b'}')) => true,
        _ => false,
    }
}

pub(super) fn lambda_end(tokens: &[Token<'_>], index: usize, end: usize) -> usize {
    lambda_bounds(tokens, index, end).1
}

pub(super) fn lambda_bounds(
    tokens: &[Token<'_>],
    mut index: usize,
    end: usize,
) -> (Option<usize>, usize) {
    let mut headers = 0;
    let mut separator = None;
    while index < end {
        match tokens[index].kind {
            Kind::Name("lambda") => headers += 1,
            Kind::Symbol(b':') if headers > 0 => {
                headers -= 1;
                if headers == 0 {
                    separator.get_or_insert(index);
                }
            }
            Kind::Name("for") | Kind::Symbol(b':' | b',') if headers == 0 => break,
            Kind::Symbol(b')' | b']' | b'}') => break,
            _ => {}
        }
        index = index.max(tokens[index].close) + 1;
    }
    (separator, index)
}

pub(super) fn comprehension_for(
    tokens: &[Token<'_>],
    mut start: usize,
    end: usize,
) -> Option<usize> {
    while start < end {
        if tokens[start].kind == Kind::Name("for") {
            return Some(start);
        }
        start = start.max(tokens[start].close) + 1;
    }
    None
}

pub(super) fn for_target_end(tokens: &[Token<'_>], mut index: usize, end: usize) -> Option<usize> {
    let start = index;
    while index < end {
        if tokens[index].kind == Kind::Name("in") {
            return (index > start).then_some(index);
        }
        if tokens[index].kind == Kind::Symbol(b':') {
            return None;
        }
        index = index.max(tokens[index].close) + 1;
    }
    None
}

pub(super) fn for_statement_parts(
    tokens: &[Token<'_>],
    start: usize,
) -> Option<(Range<usize>, Range<usize>)> {
    if kind(tokens, start) != Some(Kind::Name("for")) {
        return None;
    }
    let target_end = for_target_end(tokens, start + 1, tokens.len())?;
    let iterable_start = target_end + 1;
    let mut index = iterable_start;
    while index < tokens.len() {
        match tokens[index].kind {
            Kind::Symbol(b':') => {
                return (index > iterable_start)
                    .then_some((start + 1..target_end, iterable_start..index));
            }
            Kind::Name("lambda") => index = lambda_end(tokens, index, tokens.len()),
            _ => index = index.max(tokens[index].close) + 1,
        }
    }
    None
}

pub(super) fn statement_end(tokens: &[Token<'_>], start: usize) -> usize {
    (start..tokens.len())
        .find(|index| matches!(tokens[*index].kind, Kind::Break { .. }))
        .unwrap_or(tokens.len())
}

pub(super) fn definition_separator(
    tokens: &[Token<'_>],
    start: usize,
    end: usize,
) -> Option<usize> {
    let mut index = start;
    while index < end {
        if tokens[index].kind == Kind::Symbol(b':') {
            return Some(index);
        }
        index = index.max(tokens[index].close) + 1;
    }
    None
}

/// The colon after a compound statement header other than a definition.
pub(super) fn clause_separator(tokens: &[Token<'_>], keyword: usize) -> Option<usize> {
    let Some(Kind::Name(
        word @ ("if" | "elif" | "else" | "for" | "while" | "with" | "try" | "except" | "finally"
        | "case"),
    )) = kind(tokens, keyword)
    else {
        return None;
    };
    let mut index = keyword + 1;
    while index < tokens.len() {
        match tokens[index].kind {
            // `case` is also a valid name, as in `case: int = 1`.
            Kind::Symbol(b':') => return (word != "case" || index > keyword + 1).then_some(index),
            Kind::Name("lambda") => index = lambda_end(tokens, index, tokens.len()),
            _ => index = index.max(tokens[index].close) + 1,
        }
    }
    None
}

pub(super) enum ComprehensionClause {
    For {
        target: Range<usize>,
        iterable: Range<usize>,
    },
    If(Range<usize>),
}

pub(super) fn comprehension_clauses(
    tokens: &[Token<'_>],
    mut index: usize,
    end: usize,
) -> Option<Vec<ComprehensionClause>> {
    let mut clauses = Vec::new();
    while index < end {
        if tokens[index].kind == Kind::Name("async")
            && kind(tokens, index + 1) == Some(Kind::Name("for"))
        {
            index += 1;
        }
        let target = match tokens[index].kind {
            Kind::Name("for") => {
                let start = index + 1;
                index = for_target_end(tokens, start, end)?;
                Some(start..index)
            }
            Kind::Name("if") => None,
            _ => return None,
        };
        let start = index + 1;
        index = start;
        while index < end && !matches!(tokens[index].kind, Kind::Name("if" | "for" | "async")) {
            index = index.max(tokens[index].close) + 1;
        }
        if index == start {
            return None;
        }
        let expression = start..index;
        clauses.push(match target {
            Some(target) => ComprehensionClause::For {
                target,
                iterable: expression,
            },
            None => ComprehensionClause::If(expression),
        });
    }
    Some(clauses)
}

pub(super) fn contents<'t, 'a>(tokens: &'t [Token<'a>], open: usize) -> Option<&'t [Token<'a>]> {
    let end = tokens.get(open)?.close;
    (end > open).then(|| &tokens[open + 1..end])
}

pub(super) fn literal<'a>(tokens: &[Token<'a>]) -> Option<&'a str> {
    match tokens {
        [
            Token {
                kind: Kind::Text(Some(value)),
                ..
            },
        ] => Some(value),
        _ => None,
    }
}

pub(super) fn check_encoding(text: &str) -> Result<(), Problem> {
    for line in text.lines().take(2) {
        let line = line.trim_start_matches([' ', '\t', '\x0c']);
        if line.is_empty() {
            continue;
        }
        let Some(comment) = line.strip_prefix('#') else {
            break;
        };
        let Some(encoding) = comment
            .match_indices("coding")
            .filter_map(|(index, marker)| comment[index + marker.len()..].strip_prefix([':', '=']))
            .map(|value| {
                value
                    .trim_ascii_start()
                    .split(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | '_' | '.'))
                    .next()
                    .unwrap_or_default()
            })
            .find(|value| !value.is_empty())
        else {
            continue;
        };
        return match encoding.to_ascii_lowercase().as_str() {
            "utf-8" | "utf8" | "utf_8" => Ok(()),
            "ascii" | "us-ascii" if text.is_ascii() => Ok(()),
            _ => Err(Problem::Encoding),
        };
    }
    Ok(())
}

pub(super) fn indentation(line: &str) -> usize {
    line.bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t' | 12))
        .fold(0, |column, byte| match byte {
            b'\t' => (column / 8 + 1) * 8,
            12 => 0,
            _ => column + 1,
        })
}
