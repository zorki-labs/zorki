mod bindings;
mod lexer;

use self::bindings::{Binding, Bindings, imported, mask_parameters, resolve};
use self::lexer::{
    Kind, Token, argument_end, check_encoding, contents, indentation, kind, lex, literal,
};
use crate::base::Language;
use crate::coverage::Problem;
use crate::evidence::{Capability, ScriptReview};

use super::dependencies::installs;
use super::{ScriptEvidence, credential};

pub(crate) const MAX_NESTING: usize = 64;

fn writes(tokens: &[Token<'_>], open: usize, mode_position: usize) -> bool {
    let end = tokens[open].close;
    let mut index = open + 1;
    let mut position = 0;
    while index < end {
        let next = argument_end(tokens, index, end);
        let mode = if kind(tokens, index) == Some(Kind::Name("mode"))
            && kind(tokens, index + 1) == Some(Kind::Symbol(b'='))
        {
            literal(&tokens[index + 2..next])
        } else if position == mode_position {
            literal(&tokens[index..next])
        } else {
            None
        };
        if let Some(mode) = mode {
            let mut chars = mode.bytes();
            let Some(base @ (b'r' | b'w' | b'a' | b'x')) = chars.next() else {
                return false;
            };
            let (mut text_or_binary, mut plus) = (false, false);
            for byte in chars {
                match byte {
                    b'b' | b't' if !text_or_binary => text_or_binary = true,
                    b'+' if !plus => plus = true,
                    _ => return false,
                }
            }
            return base != b'r' || plus;
        }
        index = next + 1;
        position += 1;
    }
    false
}

fn install_args(tokens: &[Token<'_>], open: usize, names: &Bindings<'_>) -> bool {
    let list = open + 1;
    if !matches!(kind(tokens, list), Some(Kind::Symbol(b'[' | b'(')))
        || contents(tokens, list).is_none()
    {
        return false;
    }
    let end = tokens[list].close;
    let mut command = [""; 4];
    let mut count = 0;
    let mut i = list + 1;
    while i < end && count < command.len() {
        let next = argument_end(tokens, i, end);
        if let Some(value) = literal(&tokens[i..next]) {
            command[count] = value;
        } else if count == 0
            && matches!(resolve(tokens, i, names),
            (Some(Binding::PythonExecutable), stop) if stop == next)
        {
            command[count] = "python";
        } else {
            break;
        }
        count += 1;
        i = next + 1;
    }
    installs(&command[..count])
}

fn observe(
    tokens: &[Token<'_>],
    index: usize,
    names: &Bindings<'_>,
    evidence: &mut ScriptEvidence,
) {
    use Binding::*;
    let (binding, open) = resolve(tokens, index, names);
    let Some(binding) = binding else {
        return;
    };
    let line = tokens[index].line;
    if matches!(binding, Environment)
        && kind(tokens, open) == Some(Kind::Symbol(b'['))
        && contents(tokens, open)
            .and_then(literal)
            .is_some_and(credential)
    {
        evidence.record(Capability::CredentialReferences, line);
    }
    if kind(tokens, open) != Some(Kind::Symbol(b'(')) || contents(tokens, open).is_none() {
        return;
    }
    let end = tokens[open].close;
    match binding {
        Network => evidence.record(Capability::NetworkAccess, line),
        Process | System => {
            evidence.record(Capability::ProgramExecution, line);
            if matches!(binding, Process) && install_args(tokens, open, names) {
                evidence.record(Capability::DependencyInstallation, line);
            }
        }
        GetEnv
            if literal(&tokens[open + 1..argument_end(tokens, open + 1, end)])
                .is_some_and(credential) =>
        {
            evidence.record(Capability::CredentialReferences, line);
        }
        Open if writes(tokens, open, 1) => evidence.record(Capability::FileWrites, line),
        OpenPath if writes(tokens, open, 0) => evidence.record(Capability::FileWrites, line),
        WritePath => evidence.record(Capability::FileWrites, line),
        Path if kind(tokens, end + 1) == Some(Kind::Symbol(b'.'))
            && kind(tokens, end + 3) == Some(Kind::Symbol(b'('))
            && contents(tokens, end + 3).is_some() =>
        {
            let method = kind(tokens, end + 2);
            if matches!(method, Some(Kind::Name("write_text" | "write_bytes")))
                || (method == Some(Kind::Name("open")) && writes(tokens, end + 3, 0))
            {
                evidence.record(Capability::FileWrites, line);
            }
        }
        _ => {}
    }
}

pub(crate) fn inspect(text: &str) -> Result<ScriptReview, Problem> {
    check_encoding(text)?;
    let (tokens, mut problem) = lex(text);
    let mut names = Bindings::default();
    let mut evidence = ScriptEvidence::default();
    let mut lines = text.lines();
    let mut physical_line = 0;
    let mut indent = 0;
    let mut new_line = true;
    let mut start = 0;
    while start < tokens.len() {
        let end = (start..tokens.len())
            .find(|index| matches!(tokens[*index].kind, Kind::Break { .. }))
            .unwrap_or(tokens.len());
        if start == end {
            new_line |= matches!(tokens[end].kind, Kind::Break { newline: true });
            start = end + 1;
            continue;
        }
        if new_line {
            let line = tokens[start].line;
            indent = indentation(lines.nth(line - physical_line - 1).unwrap_or_default());
            physical_line = line;
            names.dedent(indent);
        }
        let statement = &tokens[..end];
        if !imported(statement, start, &mut names) {
            let head = kind(statement, start);
            let keyword = start + usize::from(head == Some(Kind::Name("async")));
            if let (Some(Kind::Name(declaration @ ("def" | "class"))), Some(Kind::Name(name))) =
                (kind(statement, keyword), kind(statement, keyword + 1))
            {
                let mut colon = keyword + 2;
                while colon < end && statement[colon].kind != Kind::Symbol(b':') {
                    colon = colon.max(statement[colon].close) + 1;
                }
                if colon == end {
                    problem = Some(Problem::Syntax);
                    break;
                }
                let class = declaration == "class";
                if let Err(issue) = names.enter_scope(name, indent, class) {
                    problem = Some(issue);
                    break;
                }
                if !class {
                    let mut open = keyword + 2;
                    if kind(statement, open) == Some(Kind::Symbol(b'[')) {
                        open = statement[open].close + 1;
                    }
                    mask_parameters(statement, open, &mut names);
                }
                if colon + 1 < end {
                    new_line = false;
                    start = colon + 1;
                    continue;
                }
            } else {
                for index in start..end {
                    if matches!(kind(statement, index), Some(Kind::Name(_)))
                        && (index == start
                            || kind(statement, index - 1) != Some(Kind::Symbol(b'.')))
                    {
                        observe(statement, index, &names, &mut evidence);
                    }
                }
                if let (Some(Kind::Name(name)), Some(Kind::Symbol(b'='))) =
                    (head, kind(statement, start + 1))
                    && kind(statement, start + 2) != Some(Kind::Symbol(b'='))
                {
                    let (binding, open) = resolve(statement, start + 2, &names);
                    let instance = if kind(statement, open) == Some(Kind::Symbol(b'('))
                        && statement[open].close + 1 == end
                    {
                        binding.and_then(Binding::instance)
                    } else {
                        None
                    };
                    names.set(name, instance);
                }
            }
        }
        new_line = matches!(kind(&tokens, end), Some(Kind::Break { newline: true }));
        start = end + 1;
    }
    Ok(evidence.finish(Language::Python, problem))
}
