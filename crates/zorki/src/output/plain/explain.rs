use crate::output::plain::Text;
use std::io::{self, Write};
use std::process::ExitCode;

use zorki_core::evidence::Capability;
use zorki_core::rules::{RULESET, Rule, rule_catalog};
use zorki_core::skill_package::ANALYZER;

use super::{inventory::wrapped, package_review::capability_check, review::capability_label};
use crate::{print_text, terminal::Console};

enum Explanation {
    Rule(&'static Rule),
    Capability(Capability),
}

impl Explanation {
    fn lookup(id: &str) -> Option<Self> {
        if let Some(rule) = rule_catalog().find(|rule| rule.id.as_str().eq_ignore_ascii_case(id)) {
            return Some(Self::Rule(rule));
        }
        Capability::ALL
            .into_iter()
            .find(|capability| capability.id().eq_ignore_ascii_case(id))
            .map(Self::Capability)
    }

    fn render(&self, out: &mut Text<'_>) -> io::Result<()> {
        match self {
            Self::Rule(rule) => render_rule(out, rule),
            Self::Capability(capability) => render_capability(out, *capability),
        }
    }
}

pub(crate) fn run(id: Option<&str>, console: Console) -> ExitCode {
    if let Some(explanation) = id.and_then(Explanation::lookup) {
        return print_text(console, ExitCode::SUCCESS, None, |out| {
            explanation.render(out)
        });
    }

    let reason = if id.is_some() {
        "unknown explanation ID"
    } else {
        "missing explanation ID"
    };
    eprintln!("zorki: {reason}. Try 'zorki explain CAP-001'.");
    let rules = rule_catalog()
        .map(|rule| rule.id.as_str())
        .collect::<Vec<_>>();
    let capabilities = Capability::ALL.map(Capability::id);
    eprintln!("  Rules         {}", rules.join(", "));
    eprintln!("  Capabilities  {}", capabilities.join(", "));
    ExitCode::from(2)
}

fn render_rule(out: &mut Text<'_>, rule: &Rule) -> io::Result<()> {
    out.heading(format_args!("{} · {}", rule.id, rule.title))?;
    writeln!(
        out,
        "  Type        Security finding\n  Ruleset     {RULESET}\n  Priority    {}\n  Confidence  {}",
        rule.priority, rule.confidence,
    )?;
    section(out, "Basis", rule.basis)?;
    section(out, "What to review", rule.recommendation)?;
    section(out, "Limits", rule.limitation)
}

fn render_capability(out: &mut Text<'_>, capability: Capability) -> io::Result<()> {
    let (action, evidence, limit) = match capability {
        Capability::NetworkAccess => (
            "Access a network resource.",
            "Direct instructions, supported curl examples in Markdown, and supported Python and shell operations.",
            "A static match cannot confirm a connection, recipient or data transfer.",
        ),
        Capability::ProgramExecution => (
            "Run a script or program.",
            "Direct instructions, supported npm examples in Markdown, and supported Python and shell operations.",
            "A static match cannot confirm what runs, whether it is reachable or what it does.",
        ),
        Capability::FileWrites => (
            "Create, edit or save a file.",
            "Direct instructions and supported Python file operations and shell redirections.",
            "A static match cannot confirm a write, destination or effect on disk.",
        ),
        Capability::DependencyInstallation => (
            "Install or upgrade packages or dependencies.",
            "Direct instructions, npm install examples in Markdown, and supported Python and shell package-manager calls.",
            "A static match cannot confirm an install or which dependency versions are used.",
        ),
        Capability::CredentialReferences => (
            "Read a credential or refer to one for authentication.",
            "Direct instructions and supported Python and shell references to credential variables.",
            "A static match cannot confirm that a credential exists, was accessed or was disclosed.",
        ),
    };
    out.heading(format_args!(
        "{} · {}",
        capability.id(),
        capability_label(capability)
    ))?;
    writeln!(
        out,
        "  Type        Capability\n  Ruleset     {RULESET}\n  Scripts     {ANALYZER}"
    )?;
    section(out, "Action", action)?;
    section(out, "Evidence", evidence)?;
    section(out, "What to review", capability_check(capability))?;
    section(out, "Limits", limit)
}

fn section(out: &mut Text<'_>, title: &str, text: &str) -> io::Result<()> {
    writeln!(out, "\n  {title}")?;
    wrapped(out, "    ", text)
}
