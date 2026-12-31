use crate::base::{InputIssue, RelativePath, may_be_code};
use crate::coverage::{InspectionOutcome, InspectionReason};

/// Total bytes of the paths kept in one listing. This keeps a JSON report with
/// long names within the output limit of the CI adapter.
const MAX_PATH_BYTES: usize = 1024 * 1024;

/// What the collector learned about an entry without opening a file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutsideKind {
    /// A regular or special file, classified by its name.
    File,
    /// A link whose target was not resolved.
    Link,
    /// A directory whose entries were deliberately left unlisted.
    Directory,
}

/// One entry outside `scripts/` that can contain code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutsideEntry {
    path: RelativePath,
    kind: OutsideKind,
}

impl OutsideEntry {
    /// Slash-separated path within the package.
    pub fn relative_path(&self) -> &str {
        self.path.as_str()
    }

    /// The kind of entry behind the name.
    pub const fn kind(&self) -> OutsideKind {
        self.kind
    }
}

/// Names of possible code outside `scripts/`, collected without reading files.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OutsideCode {
    entries: Vec<OutsideEntry>,
    issue: Option<InputIssue>,
    path_bytes: usize,
}

impl OutsideCode {
    /// Whether a file or directory name alone can identify code.
    pub fn may_be_code(name: &str) -> bool {
        may_be_code(name)
    }

    /// Record one package-relative name and keep it only if it can identify code.
    ///
    /// Files with a resource name are dropped. Links and unlisted directories
    /// are kept because their contents are unknown. The manifest and entries
    /// under `scripts/` belong to other checks and are ignored. An invalid path
    /// leaves the listing incomplete. So does the first path beyond 1 MiB of
    /// kept paths. That path and all later ones are dropped.
    pub fn observe(&mut self, path: &str, kind: OutsideKind) {
        let Ok(path) = RelativePath::new(path) else {
            self.interrupt(InputIssue::UnsafeEntry);
            return;
        };
        let name = match path.rsplit_once('/') {
            Some((_, name)) => name,
            None => path.as_str(),
        };
        if matches!(path.as_str(), "SKILL.md" | "scripts")
            || path.starts_with("scripts/")
            || (kind == OutsideKind::File && !may_be_code(name))
        {
            return;
        }
        let path_bytes = self.path_bytes.saturating_add(path.len());
        if path_bytes > MAX_PATH_BYTES {
            // Close the listing so that a shorter later path cannot reopen it.
            self.path_bytes = MAX_PATH_BYTES;
            self.interrupt(InputIssue::PathLimit);
            return;
        }
        self.path_bytes = path_bytes;
        self.entries.push(OutsideEntry { path, kind });
    }

    /// Record that some names could not be listed. The first reason is kept.
    pub fn interrupt(&mut self, issue: InputIssue) {
        self.issue.get_or_insert(issue);
    }

    /// Entries that can contain code. A finished review orders them by path.
    pub fn entries(&self) -> &[OutsideEntry] {
        &self.entries
    }

    /// Why the listing is incomplete.
    pub const fn issue(&self) -> Option<InputIssue> {
        self.issue
    }

    pub(super) fn normalize(&mut self) {
        self.entries
            .sort_unstable_by(|left, right| left.path.cmp(&right.path));
        self.entries.dedup_by(|next, first| next.path == first.path);
    }

    pub(super) fn inspection_outcome(&self) -> InspectionOutcome {
        match self.issue {
            Some(issue) => InspectionOutcome::Partial(InspectionReason::Input(issue)),
            None if self.entries.is_empty() => InspectionOutcome::Completed,
            None => InspectionOutcome::OutOfScope(InspectionReason::CodeOutsideScripts),
        }
    }
}
