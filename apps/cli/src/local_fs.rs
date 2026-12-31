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
) -> Result<Directory, InputIssue> {
    for component in path {
        let directory = stack.last().ok_or(InputIssue::Unavailable)?;
        match component {
            Component::Normal(name) => stack.push(directory.child(name)?),
            Component::ParentDir if stack.len() > 1 => {
                stack.pop();
            }
            Component::ParentDir | Component::CurDir => {}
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

#[cfg(any(unix, windows))]
fn collect_entries(
    entries: impl Iterator<Item = Result<OsString, InputIssue>>,
    budget: &mut ReadBudget,
) -> Result<Vec<OsString>, InputIssue> {
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry == "." || entry == ".." {
            continue;
        }
        budget.charge_entries(1)?;
        names.push(entry);
    }
    names.sort_unstable();
    Ok(names)
}
