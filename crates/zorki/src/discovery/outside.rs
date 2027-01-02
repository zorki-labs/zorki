use std::collections::BTreeSet;
use std::ffi::OsStr;

use zorki_core::inventory::InputIssue;
use zorki_core::skill_package::{OutsideCode, OutsideKind};

use super::shared::safe_segment;
use crate::local_fs::{Directory, Identity, Kind, ReadBudget};

/// Nested directories visited below the package root.
const MAX_DEPTH: usize = 16;
const SCRIPTS: &str = "scripts";

/// Version-control data and installed dependencies. Report the directory by
/// name because listing it could exhaust the entry budget.
const UNLISTED: &[&str] = &[".git", ".hg", ".svn", ".venv", "node_modules", "venv"];

/// List names of possible code outside `scripts/` without opening any file.
///
/// The walk opens directories relative to the selected handle, never follows
/// links and charges each entry to the shared budget. When the budget runs out,
/// it still reports every name already listed and enters no further directory.
pub(super) fn collect(package: &Directory, budget: &mut ReadBudget) -> OutsideCode {
    collect_excluding(package, budget, &BTreeSet::new())
}

pub(super) fn collect_excluding(
    package: &Directory,
    budget: &mut ReadBudget,
    selected_packages: &BTreeSet<Identity>,
) -> OutsideCode {
    let mut walk = Walk {
        package,
        budget,
        selected_packages,
        found: OutsideCode::default(),
        exhausted: false,
    };
    walk.visit(package, "", 0);
    walk.found
}

/// Ignore ASCII case because some filesystems do.
fn is_unlisted(label: &str) -> bool {
    UNLISTED
        .iter()
        .any(|unlisted| unlisted.eq_ignore_ascii_case(label))
}

/// Whether an entry appears in the report by itself. An ordinary directory does
/// not, so it must not displace a file when the budget is too small to enter it.
fn is_reported(directory: &Directory, name: &OsStr) -> bool {
    safe_segment(name).is_some_and(|label| match directory.kind(name) {
        Ok(Kind::File) | Err(InputIssue::UnsafeEntry) => OutsideCode::may_be_code(label),
        Ok(Kind::Directory) => is_unlisted(label),
        Err(issue) => issue == InputIssue::Link,
    })
}

struct Walk<'a> {
    package: &'a Directory,
    budget: &'a mut ReadBudget,
    selected_packages: &'a BTreeSet<Identity>,
    found: OutsideCode,
    exhausted: bool,
}

impl Walk<'_> {
    fn visit(&mut self, directory: &Directory, parent: &str, depth: usize) {
        let reported = |name: &OsStr| is_reported(directory, name);
        let listing = match directory.ranked_entries(self.budget, reported) {
            Ok(listing) => listing,
            Err(issue) => return self.found.interrupt(issue),
        };
        if let Some(issue) = listing.issue {
            self.exhausted |= issue == InputIssue::EntryLimit;
            self.found.interrupt(issue);
        }
        for name in listing.names {
            let Some(label) = safe_segment(&name) else {
                self.found.interrupt(InputIssue::UnsafeEntry);
                continue;
            };
            if depth == 0 && self.is_scripts(&name, label) {
                continue;
            }
            let path = if parent.is_empty() {
                label.to_owned()
            } else {
                format!("{parent}/{label}")
            };
            match directory.kind(&name) {
                // Special files are classified by name and never opened.
                Ok(Kind::File) | Err(InputIssue::UnsafeEntry) => {
                    self.found.observe(&path, OutsideKind::File);
                }
                Err(InputIssue::Link) => self.found.observe(&path, OutsideKind::Link),
                Err(issue) => self.found.interrupt(issue),
                Ok(Kind::Directory) if is_unlisted(label) => {
                    self.found.observe(&path, OutsideKind::Directory);
                }
                Ok(Kind::Directory) if self.exhausted => {}
                Ok(Kind::Directory) if depth == MAX_DEPTH => {
                    self.found.interrupt(InputIssue::DepthLimit);
                }
                Ok(Kind::Directory) => match directory.child(&name) {
                    Ok(child) => self.visit_child(&child, &path, depth + 1),
                    Err(issue) => self.found.interrupt(issue),
                },
            }
        }
    }

    fn visit_child(&mut self, child: &Directory, path: &str, depth: usize) {
        // A selected nested Skill owns its listing, including when names
        // differ in case on a case-insensitive filesystem.
        if !self.selected_packages.is_empty() {
            match child.identity() {
                Ok(identity) if self.selected_packages.contains(&identity) => return,
                Ok(_) => {}
                Err(issue) => return self.found.interrupt(issue),
            }
        }
        self.visit(child, path, depth);
    }

    /// Match the directory already covered by script inspection. A filesystem
    /// that ignores case can list it under another spelling.
    fn is_scripts(&self, name: &OsStr, label: &str) -> bool {
        label == SCRIPTS
            || (label.eq_ignore_ascii_case(SCRIPTS)
                && self
                    .package
                    .child(name)
                    .and_then(|listed| listed.same_as(&self.package.child(OsStr::new(SCRIPTS))?))
                    .unwrap_or(false))
    }
}
