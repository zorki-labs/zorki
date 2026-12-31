mod bindings;
mod lexer;

use self::bindings::{
    Binding, Bindings, Bound, Compound, ScopeKind, generator_argument, generator_body, imported,
    mask_assignment_expressions, mask_function_locals, mask_iteration_targets, mask_lambda_locals,
    mask_parameters, may_consume_generator, resolve, unpacked_generator,
};
use self::lexer::{
    ComprehensionClause, Kind, Token, argument_end, check_encoding, clause_separator,
    comma_separated, comprehension_clauses, comprehension_for, contents, definition_separator,
    expression_end, for_statement_parts, indentation, is_call, is_empty_iterable_literal,
    is_iterable_unpacking, is_keyword_argument, kind, lambda_bounds, lex, literal,
    simple_assignment, statement_end,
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

/// Whether a literal argument list installs dependencies, and whether that is certain.
fn install_args(tokens: &[Token<'_>], open: usize, names: &Bindings<'_>) -> Option<bool> {
    let list = open + 1;
    if !matches!(kind(tokens, list), Some(Kind::Symbol(b'[' | b'(')))
        || contents(tokens, list).is_none()
    {
        return None;
    }
    let end = tokens[list].close;
    let mut command = [""; 4];
    let mut count = 0;
    let mut certain = true;
    let mut i = list + 1;
    while i < end && count < command.len() {
        let next = argument_end(tokens, i, end);
        if let Some(value) = literal(&tokens[i..next]) {
            command[count] = value;
        } else if count == 0
            && let (Some(bound), stop) = resolve(tokens, i, names)
            && matches!(bound.binding, Binding::PythonExecutable)
            && stop == next
        {
            certain = bound.certain;
            command[count] = "python";
        } else {
            break;
        }
        count += 1;
        i = next + 1;
    }
    installs(&command[..count]).then_some(certain)
}

/// A recognized operation. An uncertain name leaves only a candidate.
struct Match {
    line: usize,
    capability: Capability,
    certain: bool,
}

fn observe(tokens: &[Token<'_>], index: usize, names: &Bindings<'_>, evidence: &mut Vec<Match>) {
    use Binding::*;
    let (bound, open) = resolve(tokens, index, names);
    let Some(Bound { binding, certain }) = bound else {
        return;
    };
    let line = tokens[index].line;
    let mut record_as = |capability, certain| {
        evidence.push(Match {
            line,
            capability,
            certain,
        });
    };
    let mut record = |capability| record_as(capability, certain);
    if matches!(binding, Environment)
        && kind(tokens, open) == Some(Kind::Symbol(b'['))
        && contents(tokens, open)
            .and_then(literal)
            .is_some_and(credential)
    {
        record(Capability::CredentialReferences);
    }
    if kind(tokens, open) != Some(Kind::Symbol(b'(')) || contents(tokens, open).is_none() {
        return;
    }
    let end = tokens[open].close;
    match binding {
        Network => record(Capability::NetworkAccess),
        Process | System => {
            record(Capability::ProgramExecution);
            if matches!(binding, Process)
                && let Some(interpreter) = install_args(tokens, open, names)
            {
                record_as(Capability::DependencyInstallation, certain && interpreter);
            }
        }
        GetEnv
            if literal(&tokens[open + 1..argument_end(tokens, open + 1, end)])
                .is_some_and(credential) =>
        {
            record(Capability::CredentialReferences);
        }
        Open if writes(tokens, open, 1) => record(Capability::FileWrites),
        OpenPath if writes(tokens, open, 0) => record(Capability::FileWrites),
        WritePath => record(Capability::FileWrites),
        Path if kind(tokens, end + 1) == Some(Kind::Symbol(b'.'))
            && kind(tokens, end + 3) == Some(Kind::Symbol(b'('))
            && contents(tokens, end + 3).is_some() =>
        {
            let method = kind(tokens, end + 2);
            if matches!(method, Some(Kind::Name("write_text" | "write_bytes")))
                || (method == Some(Kind::Name("open")) && writes(tokens, end + 3, 0))
            {
                record(Capability::FileWrites);
            }
        }
        _ => {}
    }
}

fn observe_range<'a>(
    tokens: &[Token<'a>],
    mut start: usize,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) {
    while start < tokens.len() {
        let (end, conditional) = expression_end(tokens, start);
        let mut scan = |names: &mut Bindings<'a>| {
            if let Some((condition, alternate)) = conditional {
                if names.alternative_depth() >= MAX_NESTING {
                    *problem = Some(Problem::Budget);
                    mask_assignment_expressions(tokens, start, end, names);
                } else {
                    observe_conditional(
                        &tokens[..end],
                        start,
                        condition,
                        alternate,
                        names,
                        evidence,
                        problem,
                    );
                }
            } else {
                observe_linear(&tokens[..end], start, names, evidence, problem);
            }
        };
        if let Some(body) = unpacked_generator(tokens, start..end) {
            names.with_deferred_generator(body.start - 1, scan);
            observe_generator_iteration(tokens, body, names, evidence, problem);
        } else {
            scan(names);
        }
        start = end + 1;
    }
}

fn observe_conditional<'a>(
    tokens: &[Token<'a>],
    start: usize,
    condition: usize,
    alternate: usize,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) {
    let target = start
        + usize::from(matches!(
            kind(tokens, start),
            Some(Kind::Name("if" | "elif" | "while"))
        ));
    let assignment = match (kind(tokens, target), kind(tokens, target + 1)) {
        (Some(Kind::Name(name)), Some(Kind::Walrus)) => Some(name),
        _ => None,
    };
    let consequent = assignment.map_or(start, |_| target + 2);

    observe_linear(
        &tokens[..alternate],
        condition + 1,
        names,
        evidence,
        problem,
    );
    names.begin_alternatives(true);
    observe_linear(&tokens[..condition], consequent, names, evidence, problem);
    names.next_path();
    observe_range(tokens, alternate + 1, names, evidence, problem);
    names.end_alternatives();
    if let Some(name) = assignment {
        names.rebind(name);
    }
}

fn observe_comprehension<'a>(
    tokens: &[Token<'a>],
    open: usize,
    first_for: usize,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) {
    let deferred =
        tokens[open].kind == Kind::Symbol(b'(') && !may_consume_generator(tokens, open, names);
    let Some(clauses) = comprehension_clauses(tokens, first_for, tokens.len()) else {
        problem.get_or_insert(Problem::MalformedSyntax);
        return;
    };
    if let Some(ComprehensionClause::For { iterable, .. }) = clauses.first() {
        observe_range(
            &tokens[..iterable.end],
            iterable.start,
            names,
            evidence,
            problem,
        );
    }
    if names.defers_generator(open) {
        return;
    }
    let mut scan = |names: &mut Bindings<'a>| {
        observe_comprehension_body(tokens, open, first_for, &clauses, names, evidence, problem);
    };
    if deferred {
        // Inspect the body for evidence without applying the effects of iteration.
        names.isolated(scan);
    } else {
        scan(names);
    }
}

fn observe_comprehension_body<'a>(
    tokens: &[Token<'a>],
    open: usize,
    first_for: usize,
    clauses: &[ComprehensionClause],
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) {
    let body_end =
        first_for - usize::from(kind(tokens, first_for - 1) == Some(Kind::Name("async")));
    let mut scan = |names: &mut Bindings<'a>| {
        // All iteration targets are local, including targets from later clauses.
        for clause in clauses {
            if let ComprehensionClause::For { target, .. } = clause {
                mask_iteration_targets(tokens, target.clone(), names);
            }
        }
        for (index, clause) in clauses.iter().enumerate() {
            match clause {
                ComprehensionClause::For { target, iterable } => {
                    if index != 0 {
                        observe_range(
                            &tokens[..iterable.end],
                            iterable.start,
                            names,
                            evidence,
                            problem,
                        );
                    }
                    observe_range(
                        &tokens[..target.end],
                        target.start,
                        names,
                        evidence,
                        problem,
                    );
                }
                ComprehensionClause::If(filter) => {
                    observe_range(
                        &tokens[..filter.end],
                        filter.start,
                        names,
                        evidence,
                        problem,
                    );
                }
            }
        }
        observe_range(&tokens[..body_end], open + 1, names, evidence, problem);
    };
    // The iterable can be empty, so an assignment in the body might not run.
    let mut limit = Ok(());
    names.optionally(|names| {
        limit = names.in_expression_scope(ScopeKind::Comprehension, &mut scan);
    });
    if let Err(issue) = limit {
        *problem = Some(issue);
    }
}

fn observe_generator_iteration<'a>(
    tokens: &[Token<'a>],
    body: std::ops::Range<usize>,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) {
    let Some(first_for) = comprehension_for(tokens, body.start, body.end) else {
        return;
    };
    let Some(clauses) = comprehension_clauses(tokens, first_for, body.end) else {
        problem.get_or_insert(Problem::MalformedSyntax);
        return;
    };
    observe_comprehension_body(
        &tokens[..body.end],
        body.start - 1,
        first_for,
        &clauses,
        names,
        evidence,
        problem,
    );
}

fn observe_linear<'a>(
    tokens: &[Token<'a>],
    start: usize,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) {
    let mut index = start;
    let mut assignment = None;
    let mut short_circuit = None;
    while index < tokens.len() {
        let close = tokens[index].close;
        match tokens[index].kind {
            Kind::Name("lambda") => {
                let (separator, end) = lambda_bounds(tokens, index, tokens.len());
                if let Some(separator) = separator.filter(|&separator| separator + 1 < end) {
                    if let Err(issue) = names.in_lambda_defaults(|names| {
                        observe_range(&tokens[..separator], index + 1, names, evidence, problem);
                    }) {
                        *problem = Some(issue);
                    }
                    if let Err(issue) = names.in_expression_scope(ScopeKind::Lambda, |names| {
                        mask_parameters(tokens, index + 1, separator, names);
                        mask_lambda_locals(tokens, separator + 1, end, names);
                        observe_range(&tokens[..end], separator + 1, names, evidence, problem);
                    }) {
                        *problem = Some(issue);
                    }
                } else {
                    problem.get_or_insert(Problem::MalformedSyntax);
                }
                index = end;
                continue;
            }
            Kind::Name(operator @ ("and" | "or")) => {
                // The operands after the first one might not run.
                if (short_circuit, operator) == (Some("and"), "or") {
                    names.next_path();
                } else if short_circuit.is_none() {
                    names.begin_alternatives(false);
                }
                short_circuit = Some(operator);
            }
            Kind::Name(name) if kind(tokens, index + 1) == Some(Kind::Walrus) => {
                // Keep the old binding available while scanning the assigned expression.
                assignment = Some(name);
                index += 1;
            }
            Kind::Name(_)
                if index == start || kind(tokens, index - 1) != Some(Kind::Symbol(b'.')) =>
            {
                observe(tokens, index, names, evidence);
            }
            _ if close > index => {
                if let Some(clause) = comprehension_for(tokens, index + 1, close) {
                    observe_comprehension(
                        &tokens[..close],
                        index,
                        clause,
                        names,
                        evidence,
                        problem,
                    );
                } else if is_call(tokens, index) {
                    let call = may_consume_generator(tokens, index, names);
                    observe_call_arguments(
                        &tokens[..close],
                        index + 1,
                        call,
                        names,
                        evidence,
                        problem,
                    );
                } else {
                    observe_range(&tokens[..close], index + 1, names, evidence, problem);
                }
                index = close;
            }
            _ => {}
        }
        index += 1;
    }
    if short_circuit.is_some() {
        names.end_alternatives();
    }
    if let Some(name) = assignment {
        names.rebind(name);
    }
}

fn observe_call_arguments<'a>(
    tokens: &[Token<'a>],
    start: usize,
    may_consume: bool,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) {
    let arguments = || comma_separated(tokens, start, tokens.len());
    if !arguments().any(|argument| {
        is_iterable_unpacking(tokens, argument.start)
            || (may_consume && generator_argument(tokens, argument).is_some())
    }) {
        observe_range(tokens, start, names, evidence, problem);
        return;
    }

    let positional = || arguments().filter(|argument| !is_keyword_argument(tokens, argument.start));
    // A sole starred positional argument can be forwarded as an iterable until
    // the call, after keyword expressions have been evaluated.
    let defer_unpacking = positional().count() == 1;
    let mut deferred_unpacking = None;
    let mut generator_arguments = Vec::new();
    let keyword = arguments().filter(|argument| is_keyword_argument(tokens, argument.start));
    for argument in positional().chain(keyword) {
        // Scan the operand here and apply unpacking at the call's evaluation point.
        let starred = is_iterable_unpacking(tokens, argument.start);
        let value = argument.start + usize::from(starred);
        let mut scan = |names: &mut Bindings<'a>| {
            observe_range(&tokens[..argument.end], value, names, evidence, problem);
        };
        let generator = if starred {
            unpacked_generator(tokens, argument.clone())
        } else if may_consume {
            generator_argument(tokens, argument.clone())
        } else {
            None
        };
        if let Some(body) = generator {
            names.with_deferred_generator(body.start - 1, scan);
            if !starred {
                generator_arguments.push(body);
            } else if defer_unpacking {
                deferred_unpacking = Some(body);
            } else {
                observe_generator_iteration(tokens, body, names, evidence, problem);
            }
        } else {
            scan(names);
        }
    }
    if let Some(body) = deferred_unpacking {
        observe_generator_iteration(tokens, body, names, evidence, problem);
    }
    // A callee can consume these generators in any order after evaluating its arguments.
    names.optionally(|names| {
        for body in generator_arguments {
            observe_generator_iteration(tokens, body, names, evidence, problem);
            names.next_path();
        }
    });
}

/// Scan the header of a compound statement and begin its suite. Returns whether
/// the suite can run.
fn observe_clause<'a>(
    header: &[Token<'a>],
    start: usize,
    keyword: usize,
    indent: usize,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) -> Result<bool, Problem> {
    let word = match kind(header, keyword) {
        Some(Kind::Name(word)) => word,
        _ => "",
    };
    let colon = header.len() - 1;
    match word {
        "elif" | "except" | "case" => {
            let statement = continued(word)[0];
            if !names.next_suite(statement, indent) {
                names.begin_suite(statement, indent)?;
            }
            observe_range(header, start, names, evidence, problem);
            names.commit_condition();
            if word == "case"
                && matches!(&header[keyword + 1..colon], [token] if token.kind == Kind::Name("_"))
            {
                names.set_exhaustive();
            }
        }
        "else" => {
            if names.next_suite(Compound::If, indent) {
                names.set_exhaustive();
            } else if !names.begin_try_else(indent) {
                names.begin_suite(Compound::Loop, indent)?;
            }
        }
        "finally" => names.begin_finally(indent),
        "for" => return observe_for_statement(header, keyword, indent, names, evidence, problem),
        _ => {
            observe_range(header, start, names, evidence, problem);
            match word {
                "if" => names.begin_suite(Compound::If, indent)?,
                "while" => names.begin_suite(Compound::Loop, indent)?,
                "try" => names.begin_suite(Compound::Try, indent)?,
                // The suite of `with` runs whenever it is reached.
                _ => {}
            }
        }
    }
    Ok(true)
}

/// Statements that a clause at the same indentation can continue.
fn continued(clause: &str) -> &'static [Compound] {
    match clause {
        "elif" => &[Compound::If],
        "else" => &[Compound::If, Compound::Try],
        "except" | "finally" => &[Compound::Try],
        "case" => &[Compound::Match],
        _ => &[],
    }
}

fn observe_for_statement<'a>(
    header: &[Token<'a>],
    keyword: usize,
    indent: usize,
    names: &mut Bindings<'a>,
    evidence: &mut Vec<Match>,
    problem: &mut Option<Problem>,
) -> Result<bool, Problem> {
    let Some((target, iterable)) = for_statement_parts(header, keyword) else {
        observe_range(header, keyword, names, evidence, problem);
        names.begin_suite(Compound::Loop, indent)?;
        return Ok(true);
    };
    let mut scan = |names: &mut Bindings<'a>| {
        observe_range(
            &header[..iterable.end],
            iterable.start,
            names,
            evidence,
            problem,
        );
    };
    if let Some(body) = generator_body(header, iterable.start, iterable.end) {
        names.with_deferred_generator(body.start - 1, scan);
        if let Some(first_for) = comprehension_for(header, body.start, body.end)
            && let Some(clauses) = comprehension_clauses(header, first_for, body.end)
            && let Some(ComprehensionClause::For { iterable, .. }) = clauses.first()
            && is_empty_iterable_literal(header, iterable.clone())
        {
            return Ok(false);
        }
        observe_generator_iteration(header, body, names, evidence, problem);
    } else {
        scan(names);
        if is_empty_iterable_literal(header, iterable.clone()) {
            return Ok(false);
        }
    }
    names.begin_suite(Compound::Loop, indent)?;
    observe_range(
        &header[..target.end],
        target.start,
        names,
        evidence,
        problem,
    );
    mask_iteration_targets(header, target, names);
    Ok(true)
}

pub(crate) fn inspect(text: &str) -> Result<ScriptReview, Problem> {
    check_encoding(text)?;
    let (tokens, mut problem) = lex(text);
    let mut names = Bindings::default();
    let mut observations = Vec::new();
    let mut lines = text.lines();
    let mut physical_line = 0;
    let mut indent = 0;
    let mut new_line = true;
    let mut start = 0;
    let mut empty_loop = None;
    while start < tokens.len() {
        let end = statement_end(&tokens, start);
        if start == end {
            new_line |= matches!(tokens[end].kind, Kind::Break { newline: true });
            start = end + 1;
            continue;
        }
        if new_line {
            let line = tokens[start].line;
            indent = indentation(lines.nth(line - physical_line - 1).unwrap_or_default());
            physical_line = line;
            let clause = match kind(&tokens, start) {
                Some(Kind::Name(word)) if clause_separator(&tokens[..end], start).is_some() => word,
                _ => "",
            };
            names.dedent(indent, continued(clause));
            if empty_loop.is_some_and(|loop_indent| indent <= loop_indent) {
                empty_loop = None;
            }
        }
        if empty_loop.is_some() {
            new_line = matches!(kind(&tokens, end), Some(Kind::Break { newline: true }));
            start = end + 1;
            continue;
        }
        let statement = &tokens[..end];
        if !imported(statement, start, &mut names) {
            let head = kind(statement, start);
            let keyword = start + usize::from(head == Some(Kind::Name("async")));
            if let (Some(Kind::Name(declaration @ ("def" | "class"))), Some(Kind::Name(name))) =
                (kind(statement, keyword), kind(statement, keyword + 1))
            {
                let Some(colon) = definition_separator(statement, keyword + 2, end) else {
                    problem = Some(Problem::MalformedSyntax);
                    break;
                };
                let class = declaration == "class";
                let mut parameters = keyword + 2;
                if !class {
                    if kind(statement, parameters) == Some(Kind::Symbol(b'[')) {
                        parameters = statement[parameters].close + 1;
                    }
                    if kind(statement, parameters) == Some(Kind::Symbol(b'(')) {
                        // Defaults resolve before the definition binds its name or parameters.
                        let close = statement[parameters].close;
                        observe_range(
                            &statement[..close],
                            parameters + 1,
                            &mut names,
                            &mut observations,
                            &mut problem,
                        );
                    }
                }
                if let Err(issue) = names.enter_scope(name, indent, class) {
                    problem = Some(issue);
                    break;
                }
                if !class && kind(statement, parameters) == Some(Kind::Symbol(b'(')) {
                    mask_parameters(
                        statement,
                        parameters + 1,
                        statement[parameters].close,
                        &mut names,
                    );
                    mask_function_locals(
                        &tokens,
                        colon + 1,
                        indent,
                        lines.clone(),
                        physical_line,
                        &mut names,
                    );
                }
                if colon + 1 < end {
                    new_line = false;
                    start = colon + 1;
                    continue;
                }
            } else if let Some(colon) = clause_separator(statement, keyword) {
                match observe_clause(
                    &statement[..=colon],
                    start,
                    keyword,
                    indent,
                    &mut names,
                    &mut observations,
                    &mut problem,
                ) {
                    Err(issue) => {
                        problem = Some(issue);
                        break;
                    }
                    Ok(false) => empty_loop = Some(indent),
                    Ok(true) if colon + 1 < end => {
                        new_line = false;
                        start = colon + 1;
                        continue;
                    }
                    Ok(true) => {}
                }
            } else {
                let assignment = simple_assignment(statement, start).map(|name| {
                    // The constructor is selected before its arguments can rebind names.
                    let (bound, open) = resolve(statement, start + 2, &names);
                    let instance = if kind(statement, open) == Some(Kind::Symbol(b'('))
                        && statement[open].close + 1 == end
                    {
                        bound.and_then(Bound::instance)
                    } else {
                        None
                    };
                    (name, instance)
                });
                let value_start = if assignment.is_some() {
                    start + 2
                } else {
                    start
                };
                observe_range(
                    statement,
                    value_start,
                    &mut names,
                    &mut observations,
                    &mut problem,
                );
                if let Some((name, instance)) = assignment {
                    names.set(name, instance);
                }
            }
        }
        new_line = matches!(kind(&tokens, end), Some(Kind::Break { newline: true }));
        start = end + 1;
    }
    // Conditional evaluation can visit lines out of source order.
    observations.sort_unstable_by_key(|item| item.line);
    let mut evidence = ScriptEvidence::default();
    for item in observations {
        if item.certain {
            evidence.record(item.capability, item.line);
        } else {
            evidence.record_candidate(item.capability, item.line);
        }
    }
    Ok(evidence.finish(Language::Python, problem))
}
