use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::os::unix::ffi::OsStrExt;
use std::path::{self, Component, Path};

use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, Stat, fstat, open, openat, statat};
use rustix::io::Errno;
use zorki_core::{MAX_INPUT_BYTES, inventory::InputIssue};

use super::{Identity, Kind, OpenedFile, ReadBudget, descend};

const DIR_FLAGS: OFlags = OFlags::DIRECTORY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);
const READ_DIR_FLAGS: OFlags = DIR_FLAGS.union(OFlags::RDONLY);
#[cfg(target_os = "linux")]
const TRAVERSE_DIR_FLAGS: OFlags = DIR_FLAGS.union(OFlags::PATH);
#[cfg(not(target_os = "linux"))]
const TRAVERSE_DIR_FLAGS: OFlags = READ_DIR_FLAGS;

pub(crate) struct Directory(OwnedFd);

impl std::os::fd::AsFd for Directory {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.0.as_fd()
    }
}

fn issue(error: Errno) -> InputIssue {
    match error {
        Errno::NOENT => InputIssue::Missing,
        Errno::LOOP => InputIssue::Link,
        Errno::NOTDIR => InputIssue::UnsafeEntry,
        _ => InputIssue::Unreadable,
    }
}

#[allow(
    clippy::unnecessary_cast,
    reason = "Unix device and inode types vary by target"
)]
fn identity(stat: &Stat) -> Identity {
    Identity(stat.st_dev as u64, stat.st_ino as u64)
}

fn kind(stat: &Stat) -> Result<Kind, InputIssue> {
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::Directory => Ok(Kind::Directory),
        FileType::RegularFile if stat.st_nlink == 1 => Ok(Kind::File),
        FileType::Symlink | FileType::RegularFile => Err(InputIssue::Link),
        _ => Err(InputIssue::UnsafeEntry),
    }
}

impl Directory {
    pub(crate) fn open(path: &Path) -> Result<Self, InputIssue> {
        let path = path::absolute(path).map_err(|_| InputIssue::Unavailable)?;
        let mut components = path.components();
        if components.next() != Some(Component::RootDir) {
            return Err(InputIssue::Unavailable);
        }
        let root = Self(open("/", TRAVERSE_DIR_FLAGS, Mode::empty()).map_err(issue)?);
        let directory = descend(vec![root], components, |parent, name| {
            parent.open_child(name, TRAVERSE_DIR_FLAGS)
        })?;
        // Linux can traverse ancestors without permission to list them. Open the
        // selected directory for reading relative to its verified handle.
        #[cfg(target_os = "linux")]
        let directory =
            Self(openat(&directory.0, ".", READ_DIR_FLAGS, Mode::empty()).map_err(issue)?);
        Ok(directory)
    }

    fn stat(&self, name: &OsStr) -> Result<Stat, InputIssue> {
        statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW).map_err(issue)
    }

    pub(crate) fn check_search(&self) -> Result<(), InputIssue> {
        // Looking up "." checks search permission without listing this directory
        // or reopening its parent by name.
        self.stat(OsStr::new(".")).map(|_| ())
    }

    pub(crate) fn kind(&self, name: &OsStr) -> Result<Kind, InputIssue> {
        kind(&self.stat(name)?)
    }

    pub(crate) fn read_link<'a>(
        &self,
        name: &OsStr,
        buffer: &'a mut [u8],
        budget: &mut ReadBudget,
    ) -> Option<&'a Path> {
        let limit = buffer.len().min(budget.bytes_left);
        if limit == 0 {
            return None;
        }
        let len = rustix::fs::readlinkat_raw(self, name, &mut buffer[..limit]).ok()?;
        budget.bytes_left -= len;
        // A full buffer can be truncated. Reject it without another read.
        (len < limit).then(|| Path::new(OsStr::from_bytes(&buffer[..len])))
    }

    pub(crate) fn child(&self, name: &OsStr) -> Result<Self, InputIssue> {
        self.open_child(name, READ_DIR_FLAGS)
    }

    fn open_child(&self, name: &OsStr, flags: OFlags) -> Result<Self, InputIssue> {
        if self.kind(name)? != Kind::Directory {
            return Err(InputIssue::UnsafeEntry);
        }
        openat(&self.0, name, flags, Mode::empty())
            .map(Self)
            .map_err(issue)
    }

    pub(crate) fn file(&self, name: &OsStr) -> Result<OpenedFile, InputIssue> {
        let before = self.stat(name)?;
        if kind(&before)? != Kind::File {
            return Err(InputIssue::UnsafeEntry);
        }
        if before.st_size as u64 > MAX_INPUT_BYTES as u64 {
            return Err(InputIssue::FileLimit);
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let file = openat(&self.0, name, flags, Mode::empty()).map_err(issue)?;
        let after = fstat(&file).map_err(issue)?;
        if kind(&after)? != Kind::File
            || (before.st_dev, before.st_ino) != (after.st_dev, after.st_ino)
        {
            return Err(InputIssue::UnsafeEntry);
        }
        Ok(OpenedFile {
            file: File::from(file),
            len: after.st_size as u64,
            identity: identity(&after),
        })
    }

    pub(super) fn names(
        &self,
    ) -> Result<impl Iterator<Item = Result<OsString, InputIssue>>, InputIssue> {
        Ok(Dir::read_from(&self.0).map_err(issue)?.map(|entry| {
            entry
                .map(|entry| OsStr::from_bytes(entry.file_name().to_bytes()).to_owned())
                .map_err(issue)
        }))
    }

    pub(crate) fn same_as(&self, other: &Self) -> Result<bool, InputIssue> {
        Ok(self.identity()? == other.identity()?)
    }

    pub(crate) fn identity(&self) -> Result<Identity, InputIssue> {
        Ok(identity(&fstat(&self.0).map_err(issue)?))
    }
}

impl ReadBudget {
    pub(crate) fn has_bytes(&self) -> bool {
        self.bytes_left > 0
    }
}
