use std::collections::BTreeMap;

use super::MAX_NESTING;
use super::lexer::{Kind, Token, argument_end, kind};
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
    module: BTreeMap<&'a str, Option<Binding>>,
    module_http_client_imported: bool,
    scopes: Vec<Scope<'a>>,
}

struct Scope<'a> {
    indentation: usize,
    class: bool,
    names: BTreeMap<&'a str, Option<Binding>>,
    http_client_imported: bool,
}

impl<'a> Bindings<'a> {
    fn get(&self, name: &str) -> Option<Binding> {
        for (depth, scope) in self.scopes.iter().rev().enumerate() {
            // A class body can see its own bindings. Nested scopes bypass them.
            if (depth == 0 || !scope.class)
                && let Some(binding) = scope.names.get(name)
            {
                return *binding;
            }
        }
        match self.module.get(name) {
            Some(binding) => *binding,
            None if name == "open" => Some(Binding::Open),
            None => None,
        }
    }

    pub(super) fn set(&mut self, name: &'a str, binding: Option<Binding>) {
        let names = match self.scopes.last_mut() {
            Some(scope) => &mut scope.names,
            None => &mut self.module,
        };
        names.insert(name, binding);
    }

    fn import_http_client(&mut self) {
        match self.scopes.last_mut() {
            Some(scope) => scope.http_client_imported = true,
            None => self.module_http_client_imported = true,
        }
    }

    fn has_http_client(&self) -> bool {
        self.module_http_client_imported
            || self
                .scopes
                .iter()
                .rev()
                .enumerate()
                .any(|(depth, scope)| (depth == 0 || !scope.class) && scope.http_client_imported)
    }

    pub(super) fn dedent(&mut self, indentation: usize) {
        while self
            .scopes
            .last()
            .is_some_and(|scope| scope.indentation >= indentation)
        {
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
            indentation,
            class,
            names: BTreeMap::new(),
            http_client_imported: false,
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

pub(super) fn mask_parameters<'a>(tokens: &[Token<'a>], open: usize, names: &mut Bindings<'a>) {
    if kind(tokens, open) != Some(Kind::Symbol(b'(')) {
        return;
    }
    let close = tokens[open].close;
    let mut parameter = open + 1;
    while parameter < close {
        let next = argument_end(tokens, parameter, close);
        let first = (parameter..next).find(|index| tokens[*index].kind != Kind::Symbol(b'*'));
        if let Some(Kind::Name(name)) = first.and_then(|index| kind(tokens, index)) {
            names.set(name, None);
        }
        parameter = next + 1;
    }
}
