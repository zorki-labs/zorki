use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::str::Lines;

use super::MAX_NESTING;
use super::lexer::{
    Kind, Token, clause_separator, comma_separated, comprehension_for, definition_separator,
    for_statement_parts, indentation, is_call, is_iterable_unpacking, kind, lambda_end,
    simple_assignment, statement_end,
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
    fn instance(self) -> Option<Self> {
        match self {
            Self::Path => Some(Self::PathValue),
            Self::HttpConnection => Some(Self::HttpConnectionValue),
            _ => None,
        }
    }
}

/// A tracked operation and whether the name still refers to it on every path.
#[derive(Clone, Copy)]
pub(super) struct Bound {
    pub(super) binding: Binding,
    pub(super) certain: bool,
}

impl Bound {
    const fn known(binding: Binding) -> Self {
        Self {
            binding,
            certain: true,
        }
    }

    const fn uncertain(self) -> Self {
        Self {
            certain: false,
            ..self
        }
    }

    /// The tracked object this constructor returns.
    pub(super) fn instance(self) -> Option<Self> {
        self.map(Binding::instance)
    }

    fn map(self, resolve: impl FnOnce(Binding) -> Option<Binding>) -> Option<Self> {
        let binding = resolve(self.binding)?;
        Some(Self { binding, ..self })
    }
}

/// Tracks whether `http.client` was imported, which makes it an attribute of
/// `http`. The dot keeps the entry distinct from every Python name.
const HTTP_CLIENT: &str = "http.client";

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

/// A statement whose suites can be skipped or replaced by another suite.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Compound {
    If,
    Loop,
    Try,
    Match,
}

#[derive(Default)]
struct Frame<'a> {
    names: BTreeMap<&'a str, Option<Bound>>,
    alternatives: Vec<Alternatives<'a>>,
}

/// Code that might not run. Each path starts with the bindings before all of them.
#[derive(Default)]
struct Alternatives<'a> {
    /// The compound statement and its indentation. None inside an expression.
    statement: Option<(Compound, usize)>,
    /// Whether one of the paths always runs.
    exhaustive: bool,
    /// Whether the current suite is the `else` that continues a `try` suite.
    after_try: bool,
    paths: usize,
    /// Names written on the current path, with their state before it.
    current: BTreeMap<&'a str, Prior>,
    /// Results of the finished paths, joined when the alternatives end.
    outcomes: BTreeMap<&'a str, Outcome>,
}

/// A name's state before a write.
#[derive(Clone, Copy)]
struct Prior {
    /// The entry in this scope, if any.
    entry: Option<Option<Bound>>,
    /// The tracked binding that the name resolves to.
    bound: Option<Bound>,
    /// The latest tracked binding written since, even if it was replaced again.
    written: Option<Bound>,
}

impl Prior {
    fn restore<'a>(self, name: &'a str, names: &mut BTreeMap<&'a str, Option<Bound>>) {
        match self.entry {
            Some(bound) => names.insert(name, bound),
            None => names.remove(name),
        };
    }

    /// The binding after an exception interrupts a suite that ends with `after`.
    fn interrupted(self, after: Option<Bound>) -> Option<Bound> {
        let after = after.or(self.written.map(Bound::uncertain));
        match (self.bound, after) {
            (Some(before), None) => Some(before.uncertain()),
            (Some(before), Some(after)) => Some(Bound {
                certain: before.certain && after.certain,
                ..after
            }),
            // An unbound name can only refer to the new binding.
            (None, after) if self.entry.is_none() => after,
            (None, after) => after.map(Bound::uncertain),
        }
    }
}

struct Outcome {
    /// State before the first path.
    prior: Prior,
    /// The binding that a path without a write leaves.
    unchanged: Option<Bound>,
    /// Number of paths that write the name.
    paths: usize,
    /// Result of the `try` suite, unless its `else` suite replaced it.
    completed: Option<Option<Bound>>,
    /// The latest tracked binding that another path leaves.
    tracked: Option<Bound>,
    /// Result of the last write in source order.
    last: Option<Bound>,
}

impl Outcome {
    fn new(prior: Prior) -> Self {
        Self {
            prior,
            unchanged: prior.bound,
            paths: 0,
            completed: None,
            tracked: None,
            last: None,
        }
    }

    fn record(&mut self, after: Option<Bound>) {
        self.last = after;
        self.tracked = after.or(self.tracked);
    }

    fn complete_try(&mut self, after: Option<Bound>) {
        self.last = after;
        self.completed = Some(after);
    }

    fn join(&self, always_written: bool) -> Option<Bound> {
        // The last recognized import or constructor establishes the binding.
        if self.last.is_some_and(|bound| bound.certain) {
            return self.last;
        }
        let unchanged = if always_written { None } else { self.unchanged };
        self.tracked
            .or(self.completed.flatten())
            .or(unchanged)
            .map(Bound::uncertain)
    }
}

impl<'a> Frame<'a> {
    /// Record the results of a path and restore the bindings for the next one.
    fn end_path(&mut self) {
        let Some(alternatives) = self.alternatives.last_mut() else {
            return;
        };
        let after_try = alternatives.after_try;
        if !after_try {
            alternatives.paths += 1;
        }
        let interrupted =
            alternatives.paths == 1 && matches!(alternatives.statement, Some((Compound::Try, _)));
        for (name, prior) in std::mem::take(&mut alternatives.current) {
            let after = self.names.get(name).copied().flatten();
            let outcome = alternatives
                .outcomes
                .entry(name)
                .or_insert_with(|| Outcome::new(prior));
            outcome.prior.written = prior.written.or(outcome.prior.written);
            // The `try` suite and its `else` suite are one path.
            if !(after_try && outcome.completed.take().is_some()) {
                outcome.paths += 1;
            }
            if interrupted {
                outcome.complete_try(after);
                // A handler can run before or after any assignment in the suite.
                outcome.unchanged = prior.interrupted(after);
                self.names.insert(name, outcome.unchanged);
            } else {
                outcome.record(after);
                prior.restore(name, &mut self.names);
            }
        }
    }

    /// Continue the path of a `try` suite that ran to its end.
    fn resume_try(&mut self) {
        let Some(alternatives) = self.alternatives.last_mut() else {
            return;
        };
        alternatives.after_try = true;
        for (name, outcome) in &alternatives.outcomes {
            match outcome.completed {
                Some(after) => {
                    self.names.insert(name, after);
                }
                None => outcome.prior.restore(name, &mut self.names),
            }
        }
    }

    /// Join the paths for a `finally` suite, which also runs when an exception
    /// interrupts any of them.
    fn interrupt_alternatives(&mut self) {
        if let Some(alternatives) = self.alternatives.last_mut() {
            alternatives.exhaustive = false;
            for outcome in alternatives.outcomes.values_mut() {
                outcome.unchanged = outcome.unchanged.or(outcome.prior.written);
            }
        }
        self.end_alternatives();
    }

    /// Keep the effects of a condition that runs before the paths still to come.
    fn commit_condition(&mut self) {
        let Some(alternatives) = self.alternatives.last_mut() else {
            return;
        };
        for (name, prior) in std::mem::take(&mut alternatives.current) {
            alternatives
                .outcomes
                .entry(name)
                .or_insert_with(|| Outcome::new(prior))
                .record(self.names.get(name).copied().flatten());
        }
    }

    fn end_alternatives(&mut self) {
        self.end_path();
        let Some(ended) = self.alternatives.pop() else {
            return;
        };
        for (name, outcome) in ended.outcomes {
            let always_written = ended.exhaustive && outcome.paths == ended.paths;
            self.names.insert(name, outcome.join(always_written));
            if let Some(outer) = self.alternatives.last_mut() {
                let prior = outer.current.entry(name).or_insert(outcome.prior);
                prior.written = outcome.prior.written.or(prior.written);
            }
        }
    }
}

impl<'a> Bindings<'a> {
    fn get(&self, name: &str) -> Option<Bound> {
        for (depth, scope) in self.scopes.iter().rev().enumerate() {
            // A class body can see its own bindings. Nested scopes bypass them.
            if depth != 0 && matches!(scope.kind, ScopeKind::Statement { class: true, .. }) {
                continue;
            }
            if let Some(bound) = scope.frame.names.get(name) {
                return *bound;
            }
            if scope.globals.contains(name) {
                break;
            }
        }
        match self.module.names.get(name) {
            Some(bound) => *bound,
            None if name == "open" => Some(Bound::known(Binding::Open)),
            None if name == "iter" => Some(Bound::known(Binding::Iter)),
            None => None,
        }
    }

    fn frame(&mut self) -> &mut Frame<'a> {
        self.scopes
            .last_mut()
            .map_or(&mut self.module, |scope| &mut scope.frame)
    }

    /// Bind a name in the innermost scope.
    pub(super) fn set(&mut self, name: &'a str, bound: Option<Bound>) {
        self.write(self.scopes.len(), name, bound);
    }

    fn assignment_depth(&self) -> usize {
        // A named expression in a comprehension binds in its enclosing scope.
        self.scopes
            .iter()
            .rposition(|scope| !matches!(scope.kind, ScopeKind::Comprehension))
            .map_or(0, |index| index + 1)
    }

    fn assignment_frame(&mut self) -> &mut Frame<'a> {
        match self.assignment_depth().checked_sub(1) {
            Some(index) => &mut self.scopes[index].frame,
            None => &mut self.module,
        }
    }

    fn write(&mut self, depth: usize, name: &'a str, bound: Option<Bound>) {
        let scope = depth.checked_sub(1).map(|index| &self.scopes[index]);
        let entry = scope
            .map_or(&self.module, |scope| &scope.frame)
            .names
            .get(name)
            .copied();
        let local = scope
            .is_some_and(|scope| !matches!(scope.kind, ScopeKind::Statement { class: true, .. }));
        // An unassigned function local is unbound even if an outer name is tracked.
        let before = entry.unwrap_or_else(|| if local { None } else { self.get(name) });
        let frame = match depth.checked_sub(1) {
            Some(index) => &mut self.scopes[index].frame,
            None => &mut self.module,
        };
        if let Some(alternatives) = frame.alternatives.last_mut() {
            let prior = alternatives.current.entry(name).or_insert(Prior {
                entry,
                bound: before,
                written: None,
            });
            prior.written = bound.or(prior.written);
        }
        frame.names.insert(name, bound);
    }

    /// Apply a named expression that replaces the previous binding.
    pub(super) fn rebind(&mut self, name: &'a str) {
        self.write(self.assignment_depth(), name, None);
    }

    /// Apply a named expression that might not run.
    fn forget(&mut self, name: &'a str) {
        let bound = self.get(name).map(Bound::uncertain);
        self.write(self.assignment_depth(), name, bound);
    }

    pub(super) fn alternative_depth(&self) -> usize {
        self.module.alternatives.len()
            + self
                .scopes
                .iter()
                .map(|scope| scope.frame.alternatives.len())
                .sum::<usize>()
    }

    /// Scan code that might not run in this expression.
    pub(super) fn optionally(&mut self, scan: impl FnOnce(&mut Self)) {
        self.begin_alternatives(false);
        scan(self);
        self.end_alternatives();
    }

    pub(super) fn begin_alternatives(&mut self, exhaustive: bool) {
        self.assignment_frame().alternatives.push(Alternatives {
            exhaustive,
            ..Alternatives::default()
        });
    }

    pub(super) fn next_path(&mut self) {
        self.assignment_frame().end_path();
    }

    pub(super) fn end_alternatives(&mut self) {
        self.assignment_frame().end_alternatives();
    }

    /// Scan code without keeping its effects and return the names it assigns.
    pub(super) fn isolated(&mut self, scan: impl FnOnce(&mut Self)) -> Vec<&'a str> {
        self.begin_alternatives(false);
        scan(self);
        let frame = self.assignment_frame();
        let written = frame.alternatives.pop().unwrap_or_default().current;
        for (name, prior) in &written {
            prior.restore(name, &mut frame.names);
        }
        written.into_keys().collect()
    }

    /// Begin the first suite of a compound statement.
    pub(super) fn begin_suite(
        &mut self,
        statement: Compound,
        indentation: usize,
    ) -> Result<(), Problem> {
        if self.alternative_depth() >= MAX_NESTING {
            return Err(Problem::Budget);
        }
        self.frame().alternatives.push(Alternatives {
            statement: Some((statement, indentation)),
            exhaustive: statement == Compound::Try,
            ..Alternatives::default()
        });
        Ok(())
    }

    /// Begin another suite of an open statement at this indentation.
    pub(super) fn next_suite(&mut self, statement: Compound, indentation: usize) -> bool {
        let frame = self.frame();
        let open = frame
            .alternatives
            .last()
            .is_some_and(|open| open.statement == Some((statement, indentation)));
        if open {
            frame.end_path();
        }
        open
    }

    /// Begin the `else` suite of a `try` statement at this indentation.
    pub(super) fn begin_try_else(&mut self, indentation: usize) -> bool {
        let open = self.next_suite(Compound::Try, indentation);
        if open {
            self.frame().resume_try();
        }
        open
    }

    /// Begin the `finally` suite of a `try` statement at this indentation.
    pub(super) fn begin_finally(&mut self, indentation: usize) {
        if self.next_suite(Compound::Try, indentation) {
            self.frame().interrupt_alternatives();
        }
    }

    pub(super) fn commit_condition(&mut self) {
        self.frame().commit_condition();
    }

    /// Record that one of the suites always runs.
    pub(super) fn set_exhaustive(&mut self) {
        if let Some(open) = self.frame().alternatives.last_mut() {
            open.exhaustive = true;
        }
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

    /// Leave the scopes and suites that end before a line at this indentation.
    /// A clause such as `else` continues the statement passed as `continues`.
    pub(super) fn dedent(&mut self, indentation: usize, continues: &[Compound]) {
        while self.scopes.last().is_some_and(|scope| {
            matches!(
                scope.kind,
                ScopeKind::Statement { indentation: block, .. } if block >= indentation
            )
        }) {
            self.scopes.pop();
        }
        let frame = self.frame();
        while let Some((statement, block)) =
            frame.alternatives.last().and_then(|open| open.statement)
            && block >= indentation
            && !(block == indentation && continues.contains(&statement))
        {
            frame.end_alternatives();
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
                names.set(HTTP_CLIENT, Some(Bound::known(Binding::HttpClient)));
            }
            binding
        } else {
            if path == ["http", "client"] {
                names.set(HTTP_CLIENT, Some(Bound::known(Binding::HttpClient)));
            }
            if alias.is_some() {
                module(&path)
            } else {
                module(&path[..1])
            }
        };
        names.set(name, binding.map(Bound::known));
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
) -> (Option<Bound>, usize) {
    let mut bound: Option<Bound> = None;
    let mut first = true;
    let end = dotted(tokens, index, |part| {
        bound = if first {
            names.get(part)
        } else {
            bound
                .filter(|root| {
                    !matches!(root.binding, Binding::Http) || names.get(HTTP_CLIENT).is_some()
                })
                .and_then(|root| root.map(|binding| member(binding, part)))
        };
        first = false;
    });
    (bound, end)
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
    let locals = names.isolated(|names| {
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
                    visit_iteration_targets(tokens, target, &mut |name| names.rebind(name));
                }
                let assignment_start =
                    clause_separator(&tokens[..scan_end], keyword).map_or(start, |colon| colon + 1);
                if let Some(name) = simple_assignment(&tokens[..scan_end], assignment_start) {
                    names.rebind(name);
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
    let declared: Vec<_> = globals.iter().copied().chain(nonlocals).collect();
    if let Some(scope) = names.scopes.last_mut() {
        scope.globals = globals;
    }
    // Declared names start with the outer binding, unlike unassigned locals.
    for name in declared {
        names.set(name, names.get(name));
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
                if lexical {
                    names.rebind(name);
                } else {
                    names.forget(name);
                }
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
        && matches!(
            names.get("iter"),
            Some(Bound {
                binding: Binding::Iter,
                certain: true,
            })
        );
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
