use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::str::Lines;

use super::MAX_NESTING;
use super::lexer::{
    Kind, Token, comma_separated, comprehension_for, definition_separator, for_statement_parts,
    indentation, is_call, is_iterable_unpacking, kind, lambda_end, simple_assignment,
    statement_end,
};
use crate::coverage::Problem;

#[derive(Clone, Copy)]
pub(super) enum Binding {
    Requests,
    Urllib,
    UrllibRequest,
    Http,
    HttpClient,
    HttpConnection,
    HttpConnectionValue,
    Subprocess,
    Os,
    Pathlib,
    Path,
    PathValue,
    Sys,
    Network,
    Process,
    System,
    Open,
    Iter,
    OpenPath,
    WritePath,
    GetEnv,
    Environment,
    PythonExecutable,
}

impl Binding {
    pub(super) fn instance(self) -> Option<Self> {
        match self {
            Self::Path => Some(Self::PathValue),
            Self::HttpConnection => Some(Self::HttpConnectionValue),
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Bindings<'a> {
    module: Frame<'a>,
    scopes: Vec<Scope<'a>>,
    lambda_defaults_depth: usize,
    deferred_generator: Option<usize>,
}

struct Scope<'a> {
    kind: ScopeKind,
    frame: Frame<'a>,
    globals: BTreeSet<&'a str>,
}

pub(super) enum ScopeKind {
    Statement { indentation: usize, class: bool },
    Lambda,
    Comprehension,
}

#[derive(Default)]
struct Frame<'a> {
    names: BTreeMap<&'a str, Option<Binding>>,
    http_client_imported: bool,
    branches: Vec<BTreeSet<&'a str>>,
}

impl Frame<'_> {
    fn get(&self, name: &str) -> Option<Option<Binding>> {
        if self.branches.iter().any(|branch| branch.contains(name)) {
            Some(None)
        } else {
            self.names.get(name).copied()
        }
    }
}

impl<'a> Bindings<'a> {
    fn get(&self, name: &str) -> Option<Binding> {
        for (depth, scope) in self.scopes.iter().rev().enumerate() {
            // A class body can see its own bindings. Nested scopes bypass them.
            if depth != 0 && matches!(scope.kind, ScopeKind::Statement { class: true, .. }) {
                continue;
            }
            if let Some(binding) = scope.frame.get(name) {
                return binding;
            }
            if scope.globals.contains(name) {
                break;
            }
        }
        match self.module.get(name) {
            Some(binding) => binding,
            None if name == "open" => Some(Binding::Open),
            None if name == "iter" => Some(Binding::Iter),
            None => None,
        }
    }

    pub(super) fn set(&mut self, name: &'a str, binding: Option<Binding>) {
        self.scopes
            .last_mut()
            .map_or(&mut self.module, |scope| &mut scope.frame)
            .names
            .insert(name, binding);
    }

    fn assignment_frame(&mut self) -> &mut Frame<'a> {
        // A named expression in a comprehension binds in its enclosing scope.
        self.scopes
            .iter_mut()
            .rev()
            .find(|scope| !matches!(scope.kind, ScopeKind::Comprehension))
            .map_or(&mut self.module, |scope| &mut scope.frame)
    }

    pub(super) fn forget(&mut self, name: &'a str) {
        let frame = self.assignment_frame();
        if let Some(branch) = frame.branches.last_mut() {
            branch.insert(name);
        } else {
            frame.names.insert(name, None);
        }
    }

    pub(super) fn branch_depth(&self) -> usize {
        self.module.branches.len()
            + self
                .scopes
                .iter()
                .map(|scope| scope.frame.branches.len())
                .sum::<usize>()
    }

    pub(super) fn in_branch(&mut self, scan: impl FnOnce(&mut Self)) -> BTreeSet<&'a str> {
        self.assignment_frame().branches.push(BTreeSet::new());
        scan(self);
        self.assignment_frame().branches.pop().unwrap_or_default()
    }

    pub(super) fn defers_generator(&self, open: usize) -> bool {
        self.deferred_generator == Some(open)
    }

    pub(super) fn with_deferred_generator(&mut self, open: usize, scan: impl FnOnce(&mut Self)) {
        let previous = self.deferred_generator.replace(open);
        scan(self);
        self.deferred_generator = previous;
    }

    pub(super) fn in_expression_scope(
        &mut self,
        kind: ScopeKind,
        scan: impl FnOnce(&mut Self),
    ) -> Result<(), Problem> {
        if self.scopes.len() >= MAX_NESTING {
            return Err(Problem::Budget);
        }
        self.scopes.push(Scope {
            kind,
            frame: Frame::default(),
            globals: BTreeSet::new(),
        });
        scan(self);
        self.scopes.pop();
        Ok(())
    }

    pub(super) fn in_lambda_defaults(
        &mut self,
        scan: impl FnOnce(&mut Self),
    ) -> Result<(), Problem> {
        // Defaults can nest lambdas without entering a scope or opening a bracket.
        if self.lambda_defaults_depth >= MAX_NESTING {
            return Err(Problem::Budget);
        }
        self.lambda_defaults_depth += 1;
        scan(self);
        self.lambda_defaults_depth -= 1;
        Ok(())
    }

    fn import_http_client(&mut self) {
        self.scopes
            .last_mut()
            .map_or(&mut self.module, |scope| &mut scope.frame)
            .http_client_imported = true;
    }

    fn has_http_client(&self) -> bool {
        self.module.http_client_imported
            || self.scopes.iter().rev().enumerate().any(|(depth, scope)| {
                (depth == 0 || !matches!(scope.kind, ScopeKind::Statement { class: true, .. }))
                    && scope.frame.http_client_imported
            })
    }

    pub(super) fn dedent(&mut self, indentation: usize) {
        while self.scopes.last().is_some_and(|scope| {
            matches!(
                scope.kind,
                ScopeKind::Statement { indentation: block, .. } if block >= indentation
            )
        }) {
            self.scopes.pop();
        }
    }
    pub(super) fn enter_scope(
        &mut self,
        name: &'a str,
        indentation: usize,
        class: bool,
    ) -> Result<(), Problem> {
        if self.scopes.len() == MAX_NESTING {
            return Err(Problem::Budget);
        }
        self.set(name, None);
        self.scopes.push(Scope {
            kind: ScopeKind::Statement { indentation, class },
            frame: Frame::default(),
            globals: BTreeSet::new(),
        });
        Ok(())
    }
}

fn module(path: &[&str]) -> Option<Binding> {
    use Binding::*;
    match path {
        ["requests" | "httpx"] => Some(Requests),
        ["urllib"] => Some(Urllib),
        ["urllib", "request"] => Some(UrllibRequest),
        ["http"] => Some(Http),
        ["http", "client"] => Some(HttpClient),
        ["subprocess"] => Some(Subprocess),
        ["os"] => Some(Os),
        ["pathlib"] => Some(Pathlib),
        ["sys"] => Some(Sys),
        _ => None,
    }
}

fn member(binding: Binding, name: &str) -> Option<Binding> {
    use Binding::*;
    match (binding, name) {
        (
            Requests,
            "get" | "post" | "put" | "patch" | "delete" | "head" | "options" | "request",
        )
        | (UrllibRequest, "urlopen" | "urlretrieve") => Some(Network),
        (Urllib, "request") => Some(UrllibRequest),
        (Http, "client") => Some(HttpClient),
        (HttpClient, "HTTPConnection" | "HTTPSConnection") => Some(HttpConnection),
        (HttpConnectionValue, "request") => Some(Network),
        (Subprocess, "run" | "Popen" | "call" | "check_call" | "check_output") => Some(Process),
        (Os, "system") => Some(System),
        (Os, "getenv") | (Environment, "get") => Some(GetEnv),
        (Os, "environ") => Some(Environment),
        (Pathlib, "Path") => Some(Path),
        (PathValue, "open") => Some(OpenPath),
        (PathValue, "write_text" | "write_bytes") => Some(WritePath),
        (Sys, "executable") => Some(PythonExecutable),
        _ => None,
    }
}

fn dotted<'a>(tokens: &[Token<'a>], mut i: usize, mut segment: impl FnMut(&'a str)) -> usize {
    while let Some(Kind::Name(name)) = kind(tokens, i) {
        segment(name);
        i += 1;
        if kind(tokens, i) != Some(Kind::Symbol(b'.'))
            || !matches!(kind(tokens, i + 1), Some(Kind::Name(_)))
        {
            break;
        }
        i += 1;
    }
    i
}

pub(super) fn imported<'a>(tokens: &[Token<'a>], start: usize, names: &mut Bindings<'a>) -> bool {
    let from = kind(tokens, start) == Some(Kind::Name("from"));
    if !from && kind(tokens, start) != Some(Kind::Name("import")) {
        return false;
    }
    let mut index = start + 1;
    let mut from_module = None;
    if from {
        let absolute = kind(tokens, index) != Some(Kind::Symbol(b'.'));
        while kind(tokens, index) == Some(Kind::Symbol(b'.')) {
            index += 1;
        }
        let mut path = Vec::new();
        if absolute || kind(tokens, index) != Some(Kind::Name("import")) {
            index = dotted(tokens, index, |name| path.push(name));
        }
        if absolute {
            from_module = module(&path);
        }
        if kind(tokens, index) != Some(Kind::Name("import")) {
            return true;
        }
        index += 1;
    }
    if kind(tokens, index) == Some(Kind::Symbol(b'(')) {
        index += 1;
    }
    while matches!(kind(tokens, index), Some(Kind::Name(_))) {
        let mut path = Vec::new();
        index = dotted(tokens, index, |name| path.push(name));
        let alias = if let (Some(Kind::Name("as")), Some(Kind::Name(alias))) =
            (kind(tokens, index), kind(tokens, index + 1))
        {
            index += 2;
            Some(alias)
        } else {
            None
        };
        let name = alias.unwrap_or(path[0]);
        let binding = if from {
            let binding = from_module.and_then(|module| member(module, path[0]));
            if matches!(from_module, Some(Binding::HttpClient))
                || matches!(binding, Some(Binding::HttpClient))
            {
                names.import_http_client();
            }
            binding
        } else {
            if path == ["http", "client"] {
                names.import_http_client();
            }
            if alias.is_some() {
                module(&path)
            } else {
                module(&path[..1])
            }
        };
        names.set(name, binding);
        if kind(tokens, index) != Some(Kind::Symbol(b',')) {
            break;
        }
        index += 1;
    }
    true
}

pub(super) fn resolve(
    tokens: &[Token<'_>],
    index: usize,
    names: &Bindings<'_>,
) -> (Option<Binding>, usize) {
    let mut binding = None;
    let mut first = true;
    let end = dotted(tokens, index, |part| {
        binding = if first {
            names.get(part)
        } else {
            binding
                .filter(|root| !matches!(root, Binding::Http) || names.has_http_client())
                .and_then(|root| member(root, part))
        };
        first = false;
    });
    (binding, end)
}

pub(super) fn mask_parameters<'a>(
    tokens: &[Token<'a>],
    start: usize,
    end: usize,
    names: &mut Bindings<'a>,
) {
    for mut parameter in comma_separated(tokens, start, end) {
        let first = parameter.find(|index| tokens[*index].kind != Kind::Symbol(b'*'));
        if let Some(Kind::Name(name)) = first.and_then(|index| kind(tokens, index)) {
            names.set(name, None);
        }
    }
}

pub(super) fn mask_iteration_targets<'a>(
    tokens: &[Token<'a>],
    targets: Range<usize>,
    names: &mut Bindings<'a>,
) {
    visit_iteration_targets(tokens, targets, &mut |name| names.set(name, None));
}

fn visit_iteration_targets<'a>(
    tokens: &[Token<'a>],
    targets: Range<usize>,
    visit: &mut impl FnMut(&'a str),
) {
    for target in comma_separated(tokens, targets.start, targets.end) {
        let start = target.start + usize::from(is_iterable_unpacking(tokens, target.start));
        if start >= target.end {
            continue;
        }
        if start + 1 == target.end
            && let Kind::Name(name) = tokens[start].kind
        {
            visit(name);
        } else if matches!(tokens[start].kind, Kind::Symbol(b'(' | b'['))
            && tokens[start].close + 1 == target.end
        {
            visit_iteration_targets(tokens, start + 1..tokens[start].close, visit);
        }
    }
}

pub(super) fn mask_assignment_expressions<'a>(
    tokens: &[Token<'a>],
    index: usize,
    end: usize,
    names: &mut Bindings<'a>,
) {
    scan_named_expressions(tokens, index, end, names, false);
}

pub(super) fn mask_lambda_locals<'a>(
    tokens: &[Token<'a>],
    start: usize,
    end: usize,
    names: &mut Bindings<'a>,
) {
    // Named expressions make lambda locals even before the assignment executes.
    scan_named_expressions(tokens, start, end, names, true);
}

pub(super) fn mask_function_locals<'a>(
    tokens: &[Token<'a>],
    mut start: usize,
    function_indent: usize,
    mut lines: Lines<'_>,
    mut line: usize,
    names: &mut Bindings<'a>,
) {
    let inline = !matches!(kind(tokens, start), Some(Kind::Break { newline: true }));
    let mut globals = BTreeSet::new();
    let mut nonlocals = BTreeSet::new();
    let locals = names.in_branch(|names| {
        let mut new_line = false;
        let mut indent = function_indent;
        let mut nested_suite = None;
        while start < tokens.len() {
            let end = statement_end(tokens, start);
            let next_line = matches!(kind(tokens, end), Some(Kind::Break { newline: true }));
            if start == end {
                new_line |= next_line;
                start = end + 1;
                continue;
            }
            if new_line {
                let physical_line = tokens[start].line;
                indent = indentation(lines.nth(physical_line - line - 1).unwrap_or_default());
                line = physical_line;
                if indent <= function_indent {
                    break;
                }
            }
            if nested_suite.is_none_or(|nested| new_line && indent <= nested) {
                nested_suite = None;
                let keyword = start + usize::from(kind(tokens, start) == Some(Kind::Name("async")));
                let scan_end = if matches!(kind(tokens, keyword), Some(Kind::Name("def" | "class")))
                {
                    // Definition defaults and class bases belong to this block; the suite does not.
                    nested_suite = Some(indent);
                    definition_separator(tokens, keyword + 2, end).unwrap_or(end)
                } else {
                    end
                };
                if let Some(declaration) = tokens[start..scan_end]
                    .iter()
                    .position(|token| matches!(token.kind, Kind::Name("global" | "nonlocal")))
                {
                    let declaration = start + declaration;
                    let declared = if tokens[declaration].kind == Kind::Name("global") {
                        &mut globals
                    } else {
                        &mut nonlocals
                    };
                    declared.extend(
                        tokens[declaration + 1..scan_end]
                            .iter()
                            .filter_map(|token| match token.kind {
                                Kind::Name(name) => Some(name),
                                _ => None,
                            }),
                    );
                }
                if let Some((target, _)) = for_statement_parts(&tokens[..scan_end], keyword) {
                    visit_iteration_targets(tokens, target, &mut |name| names.forget(name));
                }
                let assignment_start = if matches!(
                    kind(tokens, keyword),
                    Some(Kind::Name(
                        "if" | "elif"
                            | "else"
                            | "for"
                            | "while"
                            | "with"
                            | "try"
                            | "except"
                            | "finally"
                            | "case"
                    ))
                ) {
                    definition_separator(tokens, keyword + 1, scan_end)
                        .map_or(start, |colon| colon + 1)
                } else {
                    start
                };
                if let Some(name) = simple_assignment(&tokens[..scan_end], assignment_start) {
                    names.forget(name);
                }
                scan_named_expressions(tokens, start, scan_end, names, true);
            }
            if inline && next_line {
                break;
            }
            start = end + 1;
            new_line = next_line;
        }
    });
    for name in locals {
        if !globals.contains(name) && !nonlocals.contains(name) {
            names.set(name, None);
        }
    }
    if let Some(scope) = names.scopes.last_mut() {
        scope.globals = globals;
    }
}

fn scan_named_expressions<'a>(
    tokens: &[Token<'a>],
    mut index: usize,
    end: usize,
    names: &mut Bindings<'a>,
    lexical: bool,
) {
    let mut lambda_headers = 0;
    while index < end {
        let close = tokens[index].close;
        match tokens[index].kind {
            Kind::Name("lambda") => lambda_headers += 1,
            Kind::Symbol(b':') if lambda_headers > 0 => {
                // Defaults can rebind names here. The lambda body has its own scope.
                lambda_headers -= 1;
                index = lambda_end(tokens, index + 1, end);
                continue;
            }
            Kind::Name(name) if kind(tokens, index + 1) == Some(Kind::Walrus) => {
                names.forget(name);
            }
            _ if close > index => {
                let generator = tokens[index].kind == Kind::Symbol(b'(')
                    && comprehension_for(tokens, index + 1, close).is_some();
                let call = may_consume_generator(tokens, index, names);
                if lexical || !generator || call {
                    scan_named_expressions(tokens, index + 1, close, names, lexical);
                }
                if !lexical && !generator {
                    for body in comma_separated(tokens, index + 1, close)
                        .filter_map(|argument| unpacked_generator(tokens, argument))
                    {
                        mask_assignment_expressions(tokens, body.start, body.end, names);
                    }
                    if call {
                        mask_generator_arguments(tokens, index + 1, close, names);
                    }
                }
                index = close;
            }
            _ => {}
        }
        index += 1;
    }
}

pub(super) fn may_consume_generator(
    tokens: &[Token<'_>],
    open: usize,
    names: &Bindings<'_>,
) -> bool {
    if !is_call(tokens, open) {
        return false;
    }
    let builtin_iter = kind(tokens, open - 1) == Some(Kind::Name("iter"))
        && open.checked_sub(2).and_then(|index| kind(tokens, index)) != Some(Kind::Symbol(b'.'))
        && matches!(names.get("iter"), Some(Binding::Iter));
    !builtin_iter
}

pub(super) fn mask_generator_arguments<'a>(
    tokens: &[Token<'a>],
    start: usize,
    end: usize,
    names: &mut Bindings<'a>,
) {
    for argument in comma_separated(tokens, start, end) {
        if let Some(body) = generator_argument(tokens, argument) {
            mask_assignment_expressions(tokens, body.start, body.end, names);
        }
    }
}

pub(super) fn generator_argument(
    tokens: &[Token<'_>],
    argument: Range<usize>,
) -> Option<Range<usize>> {
    let mut open = argument.start;
    if matches!(kind(tokens, open), Some(Kind::Name(_)))
        && matches!(
            kind(tokens, open + 1),
            Some(Kind::Symbol(b'=') | Kind::Walrus)
        )
    {
        open += 2;
    }
    generator_body(tokens, open, argument.end)
}

pub(super) fn unpacked_generator(
    tokens: &[Token<'_>],
    argument: Range<usize>,
) -> Option<Range<usize>> {
    if !is_iterable_unpacking(tokens, argument.start) {
        return None;
    }
    generator_body(tokens, argument.start + 1, argument.end)
}

pub(super) fn generator_body(
    tokens: &[Token<'_>],
    mut open: usize,
    mut close: usize,
) -> Option<Range<usize>> {
    while open < close {
        match tokens[open].kind {
            Kind::Name(_) if kind(tokens, open + 1) == Some(Kind::Walrus) => open += 2,
            Kind::Symbol(b'(') if tokens[open].close + 1 == close => {
                close = tokens[open].close;
                open += 1;
                if comprehension_for(tokens, open, close).is_some() {
                    return Some(open..close);
                }
            }
            _ => return None,
        }
    }
    None
}
