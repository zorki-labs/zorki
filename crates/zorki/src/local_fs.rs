use std::ffi::OsStr;
#[cfg(any(unix, windows))]
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
#[cfg(any(unix, windows))]
use std::path::Component;

use zorki_core::{MAX_INPUT_BYTES, inventory::InputIssue};

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod consistency;
#[cfg(unix)]
mod unix;
#[cfg(not(any(unix, windows)))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(crate) use unix::Directory;
#[cfg(not(any(unix, windows)))]
pub(crate) use unsupported::Directory;
#[cfg(windows)]
pub(crate) use windows::Directory;

#[derive(Clone, Copy, Eq, PartialEq)]
#[cfg_attr(
    not(any(unix, windows)),
    expect(
        dead_code,
        reason = "The fallback directory reader reports unavailable inputs"
    )
)]
pub(crate) enum Kind {
    File,
    Directory,
}

pub(crate) struct ReadBudget {
    entries_left: usize,
    bytes_left: usize,
}

impl ReadBudget {
    pub(crate) fn new(entries: usize, bytes: usize) -> Self {
        Self {
            entries_left: entries,
            bytes_left: bytes,
        }
    }

    pub(crate) fn charge_entries(&mut self, count: usize) -> Result<(), InputIssue> {
        self.entries_left = self
            .entries_left
            .checked_sub(count)
            .ok_or(InputIssue::EntryLimit)?;
        Ok(())
    }
}

#[cfg(any(unix, windows))]
fn descend<'a>(
    mut stack: Vec<Directory>,
    path: impl Iterator<Item = Component<'a>>,
    open_child: impl Fn(&Directory, &OsStr) -> Result<Directory, InputIssue>,
) -> Result<Directory, InputIssue> {
    for component in path {
        let directory = stack.last().ok_or(InputIssue::Unavailable)?;
        match component {
            Component::Normal(name) => stack.push(open_child(directory, name)?),
            Component::ParentDir => {
                #[cfg(unix)]
                directory.check_search()?;
                if stack.len() > 1 {
                    stack.pop();
                }
            }
            Component::CurDir => {}
            _ => return Err(InputIssue::UnsafeEntry),
        }
    }
    stack.pop().ok_or(InputIssue::Unavailable)
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Identity(u64, u64);

pub(crate) struct OpenedFile {
    file: File,
    len: u64,
    pub(crate) identity: Identity,
}

impl Directory {
    pub(crate) fn read(
        &self,
        name: &OsStr,
        budget: &mut ReadBudget,
    ) -> Result<Vec<u8>, InputIssue> {
        self.file(name)?.read(budget)
    }
}

impl OpenedFile {
    pub(crate) fn read(self, budget: &mut ReadBudget) -> Result<Vec<u8>, InputIssue> {
        read_bytes(&self.file, self.len, budget)
    }
}

fn read_bytes(file: &File, len: u64, budget: &mut ReadBudget) -> Result<Vec<u8>, InputIssue> {
    if len > MAX_INPUT_BYTES as u64 {
        return Err(InputIssue::FileLimit);
    }
    let limit = budget.bytes_left.min(MAX_INPUT_BYTES + 1);
    if len > limit as u64 {
        return Err(InputIssue::ByteLimit);
    }
    let mut bytes = Vec::with_capacity(len as usize);
    let mut reader = file.take(limit as u64);
    let result = reader.read_to_end(&mut bytes);
    budget.bytes_left -= bytes.len();
    result.map_err(|_| InputIssue::Unreadable)?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(InputIssue::FileLimit);
    }
    if bytes.len() == limit {
        // Confirm an exact fit on the opened handle without spending a probe byte.
        let len = reader
            .get_ref()
            .metadata()
            .map_err(|_| InputIssue::Unreadable)?
            .len();
        if len > MAX_INPUT_BYTES as u64 {
            return Err(InputIssue::FileLimit);
        }
        if len > limit as u64 {
            return Err(InputIssue::ByteLimit);
        }
    }
    Ok(bytes)
}

/// Names examined in one directory before a ranked listing gives up.
#[cfg(any(unix, windows))]
const MAX_EXAMINED: usize = 65_536;

/// Names selected from one directory within the entry budget.
pub(crate) struct Listing {
    pub(crate) names: Vec<OsString>,
    /// Why some names are missing. `EntryLimit` leaves no budget.
    pub(crate) issue: Option<InputIssue>,
}

#[cfg(any(unix, windows))]
impl Directory {
    /// List every name in order, or fail when the directory exceeds the budget.
    pub(crate) fn entries(&self, budget: &mut ReadBudget) -> Result<Vec<OsString>, InputIssue> {
        let mut names = Vec::new();
        for entry in own_entries(self.names()?) {
            let name = entry?;
            budget.charge_entries(1)?;
            names.push(name);
        }
        names.sort_unstable();
        Ok(names)
    }

    /// List names in order, keeping preferred ones when the budget is too small.
    pub(crate) fn ranked_entries(
        &self,
        budget: &mut ReadBudget,
        preferred: impl Fn(&OsStr) -> bool,
    ) -> Result<Listing, InputIssue> {
        select_entries(self.names()?, budget, preferred, MAX_EXAMINED)
    }
}

#[cfg(any(unix, windows))]
fn own_entries(
    entries: impl Iterator<Item = Result<OsString, InputIssue>>,
) -> impl Iterator<Item = Result<OsString, InputIssue>> {
    entries.filter(|entry| !matches!(entry, Ok(name) if name == "." || name == ".."))
}

/// The selection depends only on the set of names. Directory order varies
/// between filesystems, so it must not decide which names fit the budget. A
/// directory above `examined` contributes no names for the same reason. A failed
/// read keeps and charges the names it produced.
#[cfg(any(unix, windows))]
fn select_entries(
    entries: impl Iterator<Item = Result<OsString, InputIssue>>,
    budget: &mut ReadBudget,
    preferred: impl Fn(&OsStr) -> bool,
    examined: usize,
) -> Result<Listing, InputIssue> {
    let allowed = budget.entries_left;
    let limit = if allowed == 0 {
        0
    } else {
        examined.max(allowed)
    };
    let mut names = Vec::new();
    let mut issue = None;
    for entry in own_entries(entries) {
        if names.len() == limit {
            budget.entries_left = 0;
            return Ok(Listing {
                names: Vec::new(),
                issue: Some(InputIssue::EntryLimit),
            });
        }
        match entry {
            Ok(name) => names.push(name),
            Err(error) => {
                issue = Some(error);
                break;
            }
        }
    }
    if names.len() > allowed {
        issue = Some(InputIssue::EntryLimit);
        // Classify each name once instead of in every comparison.
        let mut ranked: Vec<_> = names
            .into_iter()
            .map(|name| (!preferred(&name), name))
            .collect();
        ranked.sort_unstable();
        ranked.truncate(allowed);
        names = ranked.into_iter().map(|(_, name)| name).collect();
    }
    budget.entries_left -= names.len();
    names.sort_unstable();
    Ok(Listing { names, issue })
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    fn select(names: &[&str], allowed: usize, examined: usize) -> (Vec<String>, bool, usize) {
        let mut budget = ReadBudget::new(allowed, 0);
        let entries = names.iter().map(|name| Ok(OsString::from(name)));
        let preferred = |name: &OsStr| name.to_str().is_some_and(|name| name.ends_with(".py"));
        let listing = select_entries(entries, &mut budget, preferred, examined).unwrap();
        let names = listing
            .names
            .into_iter()
            .map(|name| name.into_string().unwrap())
            .collect();
        (names, listing.issue.is_none(), budget.entries_left)
    }

    #[test]
    fn a_ranked_listing_does_not_depend_on_directory_order() {
        let mut names = [".", "..", "c.png", "z.py", "a.png", "b.png", "y.py"];
        for _ in 0..names.len() {
            names.rotate_left(1);
            let all = ["a.png", "b.png", "c.png", "y.py", "z.py"];
            assert_eq!(
                select(&names, 6, 6),
                (all.map(String::from).to_vec(), true, 1)
            );
            assert_eq!(
                select(&names, 5, 5),
                (all.map(String::from).to_vec(), true, 0)
            );
            let partial = ["a.png", "y.py", "z.py"].map(String::from).to_vec();
            assert_eq!(select(&names, 3, 5), (partial, false, 0));
            assert_eq!(select(&names, 1, 5), (vec!["y.py".into()], false, 0));
            assert_eq!(select(&names, 3, 4), (Vec::new(), false, 0));
            assert_eq!(select(&names, 0, 5), (Vec::new(), false, 0));
        }
        assert_eq!(select(&[".", ".."], 0, 5), (Vec::new(), true, 0));
    }

    #[test]
    fn a_failed_ranked_listing_keeps_and_charges_the_names_it_read() {
        for (allowed, read, left) in [(5, 0, 5), (5, 2, 3), (5, 5, 0), (2, 4, 0)] {
            let mut budget = ReadBudget::new(allowed, 0);
            let names = (0..read).map(|index| Ok(OsString::from(format!("{index}.py"))));
            let entries = [Ok(OsString::from("."))]
                .into_iter()
                .chain(names)
                .chain([Err(InputIssue::Unreadable)]);
            let listing = select_entries(entries, &mut budget, |_| true, 10).unwrap();
            let expected = if read > allowed {
                InputIssue::EntryLimit
            } else {
                InputIssue::Unreadable
            };
            assert_eq!(listing.issue, Some(expected));
            assert_eq!(listing.names.len(), read.min(allowed));
            assert_eq!(budget.entries_left, left, "{allowed} allowed, {read} read");
        }
    }

    #[test]
    fn a_ranked_listing_classifies_each_name_once() {
        let calls = std::cell::Cell::new(0);
        let entries = (0..100).map(|index| Ok(OsString::from(format!("{index}"))));
        let preferred = |_: &OsStr| {
            calls.set(calls.get() + 1);
            false
        };
        let mut budget = ReadBudget::new(10, 0);
        select_entries(entries, &mut budget, preferred, 100).unwrap();
        assert_eq!(calls.get(), 100);
    }
}
