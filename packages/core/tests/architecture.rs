use std::fs;
use std::path::Path;

use syn::buffer::{Cursor, TokenBuffer};
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};

// Each module can depend only on the listed modules, which must appear earlier.
const MODULES: &[(&str, &[&str])] = &[
    ("base", &[]),
    ("rules", &[]),
    ("model", &["base"]),
    ("error", &["base", "model"]),
    ("adapters", &["base", "error", "model"]),
    ("diff", &["model"]),
    ("mcp", &["adapters", "base", "diff", "error", "model"]),
    ("coverage", &["base"]),
    ("evidence", &["base", "coverage", "rules"]),
    ("detectors", &["base", "coverage", "evidence", "rules"]),
    (
        "analysis",
        &["base", "coverage", "detectors", "evidence", "rules"],
    ),
    ("inventory", &["base", "coverage", "error", "model"]),
    (
        "skill_package",
        &["analysis", "base", "coverage", "evidence"],
    ),
    (
        "skill_review",
        &[
            "analysis",
            "base",
            "coverage",
            "evidence",
            "inventory",
            "rules",
            "skill_package",
        ],
    ),
    (
        "environment",
        &[
            "analysis",
            "base",
            "coverage",
            "diff",
            "evidence",
            "inventory",
            "model",
            "rules",
            "skill_package",
            "skill_review",
        ],
    ),
];

#[test]
fn core_module_dependencies_follow_the_architecture() {
    for (index, (module, allowed)) in MODULES.iter().enumerate() {
        for dependency in *allowed {
            assert!(
                MODULES[..index]
                    .iter()
                    .any(|(earlier, _)| earlier == dependency),
                "{module} lists {dependency} before its prerequisites",
            );
        }
    }

    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let root = parse(&src.join("lib.rs"));
    let mut violations = Vec::new();
    let mut count = 0;
    for item in root.items {
        let syn::Item::Mod(module) = item else {
            continue;
        };
        let name = module.ident.to_string();
        let (_, allowed) = MODULES
            .iter()
            .find(|(module, _)| *module == name)
            .unwrap_or_else(|| panic!("Missing architecture entry for {name}"));
        assert!(
            module.content.is_none(),
            "Keep {name} in its own source file"
        );
        count += 1;
        let mut check = Dependencies::new(&name, allowed);
        let file = src.join(format!("{name}.rs"));
        if file.is_file() {
            check.file(&file, 1, &mut violations);
        }
        let directory = src.join(&name);
        if directory.is_dir() {
            check.directory(&directory, 1, &mut violations);
        }
    }
    assert_eq!(count, MODULES.len(), "Remove stale architecture entries");
    violations.sort();
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

fn parse(path: &Path) -> syn::File {
    let source =
        fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    syn::parse_file(&source).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

struct Dependencies<'a> {
    module: &'a str,
    allowed: &'a [&'a str],
    depth: usize,
    forbidden: Vec<String>,
}

impl<'a> Dependencies<'a> {
    fn new(module: &'a str, allowed: &'a [&'a str]) -> Self {
        Self {
            module,
            allowed,
            depth: 1,
            forbidden: Vec::new(),
        }
    }

    fn file(&mut self, path: &Path, depth: usize, violations: &mut Vec<String>) {
        self.depth = depth;
        self.visit_file(&parse(path));
        self.forbidden.sort();
        self.forbidden.dedup();
        violations.extend(
            self.forbidden
                .drain(..)
                .map(|name| format!("{} cannot reference {name}", path.display())),
        );
    }

    fn directory(&mut self, path: &Path, depth: usize, violations: &mut Vec<String>) {
        for entry in path.read_dir().unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                self.directory(&path, depth + 1, violations);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let depth = depth + usize::from(path.file_name().unwrap() != "mod.rs");
                self.file(&path, depth, violations);
            }
        }
    }

    fn path(&mut self, segments: &[String]) {
        let relative = segments
            .iter()
            .take_while(|segment| *segment == "super")
            .count();
        let from_root = match segments.first().map(String::as_str) {
            Some("crate") => &segments[1..],
            Some("super") if relative == self.depth => &segments[relative..],
            _ => return,
        };
        let target = from_root.first().map_or("<crate root>", String::as_str);
        if target != self.module && !self.allowed.contains(&target) {
            self.forbidden.push(target.to_owned());
        }
    }

    fn import(&mut self, tree: &syn::UseTree, segments: &mut Vec<String>) {
        match tree {
            syn::UseTree::Path(path) => {
                segments.push(path.ident.to_string());
                self.import(&path.tree, segments);
                segments.pop();
            }
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    self.import(item, segments);
                }
            }
            syn::UseTree::Name(name) => self.import_end(segments, name.ident.to_string()),
            syn::UseTree::Rename(name) => self.import_end(segments, name.ident.to_string()),
            syn::UseTree::Glob(_) => self.import_end(segments, "*".to_owned()),
        }
    }

    fn import_end(&mut self, segments: &mut Vec<String>, name: String) {
        segments.push(name);
        self.path(segments);
        segments.pop();
    }

    fn serde_paths(&mut self, options: &syn::MetaList) {
        let options = options
            .parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
            .expect("Parse Serde attribute options");
        for option in options {
            if let syn::Meta::NameValue(option) = option
                && ["with", "serialize_with", "deserialize_with"]
                    .iter()
                    .any(|name| option.path.is_ident(name))
                && let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(value),
                    ..
                }) = option.value
            {
                let path = value.parse::<syn::ExprPath>().expect("Parse Serde path");
                self.visit_expr_path(&path);
            }
        }
    }

    fn macro_paths(&mut self, mut cursor: Cursor<'_>) {
        while let Some((_, rest)) = cursor.token_tree() {
            if let Some((group, _, _, _)) = cursor.any_group() {
                self.macro_paths(group);
            } else if let Some((root, mut next)) = cursor.ident()
                && (root == "crate" || root == "super")
            {
                let mut segments = vec![root.to_string()];
                while let Some((segment, rest)) = macro_path_segment(next) {
                    segments.push(segment.to_string());
                    next = rest;
                }
                if segments.len() > 1 {
                    self.path(&segments);
                    cursor = next;
                    continue;
                }
            }
            cursor = rest;
        }
    }
}

fn macro_path_segment(cursor: Cursor<'_>) -> Option<(syn::Ident, Cursor<'_>)> {
    let (first, cursor) = cursor.punct()?;
    let (second, cursor) = cursor.punct()?;
    if first.as_char() == ':' && second.as_char() == ':' {
        cursor.ident()
    } else {
        None
    }
}

impl<'ast> Visit<'ast> for Dependencies<'_> {
    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        if attribute.path().is_ident("serde")
            && let syn::Meta::List(options) = &attribute.meta
        {
            self.serde_paths(options);
        }
        visit::visit_attribute(self, attribute);
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        self.import(&item.tree, &mut Vec::new());
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        let tokens = TokenBuffer::new2(mac.tokens.clone());
        self.macro_paths(tokens.begin());
        visit::visit_macro(self, mac);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let segments: Vec<_> = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        self.path(&segments);
        visit::visit_path(self, path);
    }

    fn visit_vis_restricted(&mut self, _visibility: &'ast syn::VisRestricted) {}

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        self.depth += 1;
        visit::visit_item_mod(self, item);
        self.depth -= 1;
    }
}

#[test]
fn guard_detects_grouped_imports_aliases_and_qualified_paths() {
    let source = syn::parse_file(
        r#"
        use crate::{inventory as inv, analysis::{self as plans}};
        const LIMIT: usize = crate::MAX_INPUT_BYTES;
        use super::{rules::*};
        mod nested {
            use super::local;
            type Error = super::super::environment::BaselineError;
            const DOC: &str = "crate::detectors";
        }
        "#,
    )
    .unwrap();
    let mut check = Dependencies::new("skill_review", &["analysis", "rules"]);
    check.visit_file(&source);
    assert_eq!(
        check.forbidden,
        ["inventory", "MAX_INPUT_BYTES", "environment"]
    );
}

#[test]
fn model_cannot_depend_on_the_public_mcp_facade() {
    let source = syn::parse_file("use crate::mcp::Format;").unwrap();
    let (_, allowed) = MODULES
        .iter()
        .find(|(module, _)| *module == "model")
        .unwrap();
    let mut check = Dependencies::new("model", allowed);
    check.visit_file(&source);
    assert_eq!(check.forbidden, ["mcp"]);
}

#[test]
fn guard_detects_paths_in_serde_attributes() {
    let source = syn::parse_file(
        r#"
        #[serde(rename = "crate::rules::not_a_path")]
        struct Model {
            #[serde(with = "crate::adapters::serde")]
            first: String,
            #[serde(
                deserialize_with = "crate::environment::bounded::map::<_, _, _, 65536>",
                serialize_with = "<crate::inventory::Serializer as Serializer>::serialize"
            )]
            second: String,
            #[serde(with = "crate::base::serde")]
            third: String,
        }
        "#,
    )
    .unwrap();
    let mut check = Dependencies::new("model", &["base"]);
    check.visit_file(&source);
    assert_eq!(check.forbidden, ["adapters", "environment", "inventory"]);
}

#[test]
fn guard_detects_paths_in_macro_arguments() {
    let source = syn::parse_file(
        r#"
        fn describe() {
            let _ = matches!(error, crate::coverage::Problem::MalformedSyntax);
            let _ = format!("crate::inventory::not_a_path");
        }
        mod nested {
            fn describe() {
                let _ = format!("{}", (super::super::detectors::COUNT));
                let _ = format!("{}", super::local::COUNT);
                let _ = format!("{}", crate::base::MAX_INPUT_BYTES);
            }
        }
        "#,
    )
    .unwrap();
    let mut check = Dependencies::new("model", &["base"]);
    check.visit_file(&source);
    assert_eq!(check.forbidden, ["coverage", "detectors"]);
}
