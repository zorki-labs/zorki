use super::MAX_NESTING;
use crate::coverage::Problem;
use crate::detectors::MAX_TOKENS;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind<'a> {
    Name(&'a str),
    Text(Option<&'a str>),
    Symbol(u8),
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
                            problem = Some(Problem::Syntax);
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
                        problem = Some(Problem::Syntax);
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
                                problem = Some(Problem::Syntax);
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
        problem = problem.or(Some(Problem::Syntax));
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
        if tokens[index].kind == Kind::Symbol(b',') {
            break;
        }
        index = index.max(tokens[index].close) + 1;
    }
    index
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
