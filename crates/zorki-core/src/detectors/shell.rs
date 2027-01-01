mod network;

use std::collections::BTreeMap;

use self::network::NetworkArgs;

use crate::base::Language;
use crate::coverage::Problem;
use crate::evidence::{Capability, ScriptReview};

use super::dependencies::installs;
use super::{MAX_TOKENS, ScriptEvidence, credential};

#[derive(Clone, Copy)]
enum Token<'a> {
    Word {
        literal: Option<&'a str>,
        spelling: &'a str,
        expands: bool,
        line: usize,
    },
    Write(usize),
    OtherRedirect,
}

struct Reader<'a> {
    text: &'a str,
    cursor: usize,
    line: usize,
}

impl<'a> Reader<'a> {
    fn remaining(&self) -> &'a [u8] {
        &self.text.as_bytes()[self.cursor..]
    }

    fn advance(&mut self, count: usize) {
        self.line += self.remaining()[..count]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count();
        self.cursor += count;
    }

    fn word(&mut self, evidence: &mut ScriptEvidence) -> Result<Token<'a>, Problem> {
        let start = self.cursor;
        let line = self.line;
        let mut quote = None;
        let mut literal_start = start;
        let mut literal_end = None;
        let mut plain = true;
        let mut expands = false;
        while let Some(&byte) = self.remaining().first() {
            if quote.is_none() && boundary(byte) {
                break;
            }
            match byte {
                close if quote == Some(close) => {
                    quote = None;
                    literal_end = Some(self.cursor);
                }
                b'\'' | b'"' if quote.is_none() => {
                    plain &= self.cursor == start;
                    quote = Some(byte);
                    literal_start = self.cursor + 1;
                }
                b'\\' if quote != Some(b'\'') => {
                    plain = false;
                    self.advance(1);
                    match self.remaining() {
                        [b'\r', b'\n', ..] => self.advance(2),
                        [_, ..] => self.advance(1),
                        // A shell keeps this backslash as text unless a quote is still open.
                        [] if quote.is_none() => return Err(Problem::UnsupportedSyntax),
                        [] => return Err(Problem::MalformedSyntax),
                    }
                    continue;
                }
                b'`' if quote != Some(b'\'') => return Err(Problem::UnsupportedSyntax),
                b'$' if quote != Some(b'\'') => {
                    plain = false;
                    let expansion_line = self.line;
                    self.advance(1);
                    let rest = self.remaining();
                    if rest.starts_with(b"(") || rest.starts_with(b"'") || rest.starts_with(b"\"") {
                        return Err(Problem::UnsupportedSyntax);
                    }
                    let mut variable = rest;
                    let braced = variable.starts_with(b"{");
                    if braced {
                        variable = &variable[1..];
                    }
                    let width = variable
                        .iter()
                        .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
                        .count();
                    if braced && variable.get(width) != Some(&b'}') {
                        return Err(if variable.len() == width {
                            Problem::MalformedSyntax
                        } else {
                            Problem::UnsupportedSyntax
                        });
                    }
                    if variable
                        .first()
                        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
                        && let Ok(name) = std::str::from_utf8(&variable[..width])
                        && credential(name)
                    {
                        evidence.record(Capability::CredentialReferences, expansion_line);
                    }
                    expands |=
                        width > 0 || rest.first().is_some_and(|byte| b"?@*#-!$".contains(byte));
                    self.advance(width + usize::from(braced) * 2);
                    continue;
                }
                _ if quote.is_none() && literal_end.is_some() => plain = false,
                _ => {}
            }
            self.advance(1);
        }
        if quote.is_some() {
            return Err(Problem::MalformedSyntax);
        }
        let literal = plain.then(|| &self.text[literal_start..literal_end.unwrap_or(self.cursor)]);
        Ok(Token::Word {
            literal,
            spelling: &self.text[start..self.cursor],
            expands,
            line,
        })
    }
}

fn boundary(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b';' | b'|' | b'&' | b'<' | b'>' | b'(' | b')')
}

fn literal<'a>(token: &Token<'a>) -> Option<&'a str> {
    match token {
        Token::Word { literal, .. } => *literal,
        _ => None,
    }
}

fn output_file(path: &str) -> bool {
    !matches!(
        path,
        "" | "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty"
    ) && !path.starts_with("/dev/fd/")
}

fn assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    name.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '_')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn local_script(path: &str) -> bool {
    !path.starts_with('-')
        && [".sh", ".bash", ".py"]
            .iter()
            .any(|extension| path.ends_with(extension))
}

/// Functions defined so far.
#[derive(Default)]
struct Functions<'a> {
    /// Whether each name is certain to refer to the function.
    names: BTreeMap<&'a str, bool>,
    /// Open compound commands, including function bodies.
    depth: usize,
    /// Whether the next command follows `&&` or `||`.
    chained: bool,
}

impl<'a> Functions<'a> {
    fn define(&mut self, name: &'a str) {
        let certain = self.depth == 0 && !self.chained;
        *self.names.entry(name).or_default() |= certain;
    }

    /// Track compound commands from a word in command position.
    fn enter(&mut self, word: &str) {
        match word {
            "if" | "while" | "until" | "{" => self.depth += 1,
            "fi" | "done" | "}" => self.depth = self.depth.saturating_sub(1),
            _ => {}
        }
    }
}

/// Words before a command that keep the next word in command position.
fn precedes_command(word: &str) -> bool {
    matches!(
        word,
        "if" | "then" | "else" | "elif" | "do" | "while" | "until" | "!" | "{"
    )
}

fn command(tokens: &[Token<'_>], functions: &Functions<'_>, evidence: &mut ScriptEvidence) {
    let mut args = [""; 4];
    let mut count = 0;
    let mut head_line = 0;
    let mut redirect = None;
    let mut writes = None;
    let mut network = NetworkArgs::default();
    let mut explicit_interpreter_script = false;
    for token in tokens {
        match *token {
            Token::Write(line) => redirect = Some(Some(line)),
            Token::OtherRedirect => redirect = Some(None),
            Token::Word {
                literal,
                spelling,
                expands,
                line,
            } => {
                if let Some(target) = redirect.take() {
                    if let Some(at) = target
                        && literal.is_some_and(output_file)
                    {
                        writes.get_or_insert(at);
                    }
                    continue;
                }
                let value = literal.unwrap_or("");
                if count == 0
                    && (assignment(value) || precedes_command(value) || value == "command")
                {
                    continue;
                }
                if count == 0 {
                    head_line = line;
                }
                if count < args.len() {
                    args[count] = value;
                }
                if count > 0 {
                    if matches!(args[0], "curl" | "wget") {
                        network.observe(args[0], literal, spelling, expands);
                    }
                    explicit_interpreter_script |= count == 1 && local_script(value);
                }
                count += 1;
            }
        }
    }
    if let Some(line) = writes {
        evidence.record(Capability::FileWrites, line);
    }
    let args = &args[..count.min(args.len())];
    let Some(head) = args.first().copied() else {
        return;
    };
    let evidence = match functions.names.get(head) {
        Some(true) => return,
        Some(false) => &mut evidence.candidates,
        None => &mut evidence.observed,
    };
    if network.has_request() {
        evidence.record(Capability::NetworkAccess, head_line);
    }
    let installs = installs(args);
    let executes = installs
        || (head.starts_with("./") && local_script(head))
        || (matches!(head, "sh" | "bash" | "python" | "python3") && explicit_interpreter_script)
        || matches!(args, ["npm", "test", ..]);
    if executes {
        evidence.record(Capability::ProgramExecution, head_line);
    }
    if installs {
        evidence.record(Capability::DependencyInstallation, head_line);
    }
}

pub(super) fn network_example(text: &str) -> bool {
    let Some(arguments) = text.strip_prefix("curl") else {
        return false;
    };
    if !arguments.starts_with([' ', '\t']) {
        return false;
    }
    // The manifest scanner bounds and supplies one line. Only a standalone
    // command is eligible here. Script inspection handles shell operators.
    let mut reader = Reader {
        text: arguments,
        cursor: 0,
        line: 1,
    };
    let mut network = NetworkArgs::default();
    let mut ignored = ScriptEvidence::default();
    loop {
        let space = reader
            .remaining()
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count();
        reader.advance(space);
        match reader.remaining().first().copied() {
            None | Some(b'#') => return network.has_request(),
            Some(byte) if boundary(byte) => return false,
            Some(_) => {}
        }
        let Ok(Token::Word {
            literal,
            spelling,
            expands,
            ..
        }) = reader.word(&mut ignored)
        else {
            return false;
        };
        network.observe("curl", literal, spelling, expands);
    }
}

pub(crate) fn inspect(text: &str) -> ScriptReview {
    let mut reader = Reader {
        text,
        cursor: 0,
        line: 1,
    };
    let mut tokens = Vec::new();
    let mut total = 0;
    let mut functions = Functions::default();
    // Whether the next word can be a command or a reserved word.
    let mut command_position = true;
    let mut evidence = ScriptEvidence::default();
    let mut problem = None;
    while let Some(&byte) = reader.remaining().first() {
        let line = reader.line;
        let rest = reader.remaining();
        if total == MAX_TOKENS {
            problem = Some(Problem::Budget);
            break;
        }
        match byte {
            b'\n' | b';' | b'|' | b'&' if !rest.starts_with(b"&>") => {
                command(&tokens, &functions, &mut evidence);
                let operator = rest.starts_with(b"&&") || rest.starts_with(b"||");
                // Line breaks and comments can separate an operator from its operand.
                functions.chained = operator || (functions.chained && tokens.is_empty());
                tokens.clear();
                command_position = true;
                reader.advance(1 + usize::from(operator));
            }
            b'\\' if rest.starts_with(b"\\\n") || rest.starts_with(b"\\\r\n") => {
                reader.advance(if rest[1] == b'\r' { 3 } else { 2 });
            }
            b' ' | b'\t' | b'\r' | 12 => reader.advance(1),
            b'#' => {
                let width = rest.iter().take_while(|byte| **byte != b'\n').count();
                reader.advance(width);
            }
            b'(' if rest.starts_with(b"()")
                && matches!(
                    tokens.as_slice(),
                    [Token::Word {
                        literal: Some(_),
                        ..
                    }]
                ) =>
            {
                if let Some(name) = tokens.first().and_then(literal) {
                    functions.define(name);
                }
                tokens.clear();
                command_position = true;
                reader.advance(2);
            }
            b'(' | b')' => {
                problem = Some(Problem::UnsupportedSyntax);
                break;
            }
            b'[' if rest.starts_with(b"[[") => {
                problem = Some(Problem::UnsupportedSyntax);
                break;
            }
            b'<' if rest.starts_with(b"<<") => {
                problem = Some(Problem::UnsupportedSyntax);
                break;
            }
            b'<' | b'>' | b'&' => {
                let (token, width) = if rest.starts_with(b">&") || rest.starts_with(b"<&") {
                    (Token::OtherRedirect, 2)
                } else if rest.starts_with(b">>")
                    || rest.starts_with(b">|")
                    || rest.starts_with(b"&>")
                    || rest.starts_with(b"<>")
                {
                    let width = if rest.starts_with(b"&>>") { 3 } else { 2 };
                    (Token::Write(line), width)
                } else if byte == b'>' {
                    (Token::Write(line), 1)
                } else {
                    (Token::OtherRedirect, 1)
                };
                command_position = false;
                tokens.push(token);
                total += 1;
                reader.advance(width);
            }
            _ => {
                let credential_index = Capability::CredentialReferences as usize;
                let previous = evidence.observed.0[credential_index];
                match reader.word(&mut evidence) {
                    Ok(word) => {
                        if tokens.is_empty()
                            && matches!(
                                literal(&word),
                                Some("case" | "for" | "select" | "function")
                            )
                        {
                            problem = Some(Problem::UnsupportedSyntax);
                            break;
                        }
                        if command_position {
                            let word = literal(&word).unwrap_or_default();
                            functions.enter(word);
                            command_position = precedes_command(word);
                        }
                        tokens.push(word);
                        total += 1;
                    }
                    Err(reason) => {
                        evidence.observed.0[credential_index] = previous;
                        problem = Some(reason);
                        break;
                    }
                }
            }
        }
    }
    if problem.is_none() {
        command(&tokens, &functions, &mut evidence);
    }
    evidence.finish(Language::Shell, problem)
}
