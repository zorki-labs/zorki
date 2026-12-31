use cap_fs_ext::{DirExt, FollowSymlinks, MetadataExt as FileIdExt, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, Metadata, MetadataExt as WindowsMetadataExt, OpenOptions},
};
use std::{
    io,
    path::{self, PathBuf, Prefix},
};

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path};

use zorki_core::{MAX_INPUT_BYTES, inventory::InputIssue};

use super::{Identity, Kind, OpenedFile, ReadBudget, collect_entries, descend};

pub(crate) struct Directory(Dir);

fn issue(error: io::Error) -> InputIssue {
    match error.kind() {
        io::ErrorKind::NotFound => InputIssue::Missing,
        io::ErrorKind::NotADirectory => InputIssue::UnsafeEntry,
        _ => InputIssue::Unreadable,
    }
}

fn kind(metadata: &Metadata) -> Result<Kind, InputIssue> {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(InputIssue::Link);
    }
    if metadata.is_dir() {
        Ok(Kind::Directory)
    } else if metadata.is_file() {
        Ok(Kind::File)
    } else {
        Err(InputIssue::UnsafeEntry)
    }
}

impl Directory {
    pub(crate) fn open(path: &Path) -> Result<Self, InputIssue> {
        let path = path::absolute(path).map_err(|_| InputIssue::Unavailable)?;
        let mut components = path.components();
        let Some(Component::Prefix(prefix)) = components.next() else {
            return Err(InputIssue::Unavailable);
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            || components.next() != Some(Component::RootDir)
        {
            return Err(InputIssue::UnsafeEntry);
        }
        let mut root = PathBuf::from(prefix.as_os_str());
        root.push(r"\");
        let root = Dir::open_ambient_dir(root, ambient_authority())
            .map(Self)
            .map_err(issue)?;
        descend(vec![root], components)
    }

    fn stat(&self, name: &OsStr) -> Result<Metadata, InputIssue> {
        if name.as_encoded_bytes().contains(&b':') {
            return Err(InputIssue::UnsafeEntry);
        }
        self.0.symlink_metadata(name).map_err(issue)
    }

    pub(crate) fn kind(&self, name: &OsStr) -> Result<Kind, InputIssue> {
        let metadata = self.stat(name)?;
        let kind = kind(&metadata)?;
        if kind == Kind::File && metadata.nlink() != 1 {
            return Err(InputIssue::Link);
        }
        Ok(kind)
    }

    pub(crate) fn child(&self, name: &OsStr) -> Result<Self, InputIssue> {
        if self.kind(name)? != Kind::Directory {
            return Err(InputIssue::UnsafeEntry);
        }
        let directory = self.0.open_dir_nofollow(name).map_err(issue)?;
        kind(&directory.dir_metadata().map_err(issue)?)?;
        Ok(Self(directory))
    }

    pub(crate) fn file(&self, name: &OsStr) -> Result<OpenedFile, InputIssue> {
        let before = self.stat(name)?;
        if kind(&before)? != Kind::File {
            return Err(InputIssue::UnsafeEntry);
        }
        if before.len() > MAX_INPUT_BYTES as u64 {
            return Err(InputIssue::FileLimit);
        }
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        let file = self.0.open_with(name, &options).map_err(issue)?;
        let after = file.metadata().map_err(issue)?;
        if kind(&after)? != Kind::File || (before.dev(), before.ino()) != (after.dev(), after.ino())
        {
            return Err(InputIssue::UnsafeEntry);
        }
        if after.nlink() != 1 {
            return Err(InputIssue::Link);
        }
        Ok(OpenedFile {
            file: file.into_std(),
            len: after.len(),
            identity: Identity(after.dev(), after.ino()),
        })
    }

    pub(crate) fn entries(&self, budget: &mut ReadBudget) -> Result<Vec<OsString>, InputIssue> {
        let entries = self
            .0
            .entries()
            .map_err(issue)?
            .map(|entry| entry.map(|entry| entry.file_name()).map_err(issue));
        collect_entries(entries, budget)
    }

    pub(crate) fn same_as(&self, other: &Self) -> Result<bool, InputIssue> {
        Ok(self.identity()? == other.identity()?)
    }

    pub(crate) fn identity(&self) -> Result<Identity, InputIssue> {
        let metadata = self.0.dir_metadata().map_err(issue)?;
        Ok(Identity(metadata.dev(), metadata.ino()))
    }
}
