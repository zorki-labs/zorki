use std::ffi::OsStr;
use std::fmt;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path};

use rustix::fs::{
    AtFlags, FileType, FlockOperation, Mode, OFlags, RenameFlags, Stat, flock, fstat, fsync,
    mkdirat, openat, renameat, renameat_with, statat, unlinkat,
};
use rustix::io::Errno;
use rustix::process::geteuid;
use zorki_core::environment::{
    Baseline, BaselineError, BaselineProfile, MAX_BASELINE_BYTES, ScopeKey,
};
use zorki_core::inventory::InputIssue;

use crate::local_fs::Directory;

const PENDING: &str = ".pending-baseline";

#[derive(Debug)]
pub(crate) enum StateError {
    Missing(BaselineProfile),
    Exists(BaselineProfile),
    Busy,
    Unsafe,
    PathUnavailable,
    InsideProject,
    Read,
    Write,
    Randomness,
    Clock,
    Baseline(BaselineError),
}

impl From<BaselineError> for StateError {
    fn from(error: BaselineError) -> Self {
        Self::Baseline(error)
    }
}

impl fmt::Display for StateError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(profile) => write!(out, "No baseline for this scope. Run 'zorki snapshot{}' with the same scope.", profile_flag(*profile)),
            Self::Exists(profile) => write!(out, "A baseline already exists for this scope. Use 'zorki snapshot{} --replace' to update it.", profile_flag(*profile)),
            Self::Busy => out.write_str("Another process is updating local state. Retry the command."),
            Self::Unsafe => out.write_str("State requires a private owner-only directory and singly linked owner-only regular files."),
            Self::PathUnavailable => out.write_str("Could not determine an absolute local state or discovery path."),
            Self::InsideProject => out.write_str("The state directory must be outside the project. Set ZORKI_STATE_DIR to a private location outside it."),
            Self::Read => out.write_str("Could not read local baseline state."),
            Self::Write => out.write_str("Could not update local baseline state."),
            Self::Randomness => out.write_str("Could not obtain a baseline fingerprint salt."),
            Self::Clock => out.write_str("Could not determine the baseline creation time."),
            Self::Baseline(error) => error.fmt(out),
        }
    }
}

fn profile_flag(profile: BaselineProfile) -> &'static str {
    match profile {
        BaselineProfile::Environment => "",
        BaselineProfile::Packages => " --packages",
    }
}

pub(crate) struct Store(Directory, BaselineProfile);

impl Store {
    pub(crate) fn open(
        path: &Path,
        create: bool,
        excluded: Option<&Path>,
        profile: BaselineProfile,
    ) -> Result<Option<Self>, StateError> {
        let mut components = path.components().peekable();
        if components.next() != Some(Component::RootDir) || components.peek().is_none() {
            return Err(StateError::PathUnavailable);
        }
        let excluded = excluded.and_then(|path| Directory::open(path).ok());
        let mut dir = Directory::open(Path::new("/")).map_err(directory_error)?;
        for component in components {
            reject_project(&dir, excluded.as_ref())?;
            let Component::Normal(name) = component else {
                return Err(StateError::PathUnavailable);
            };
            check_ancestor(&dir)?;
            dir = match dir.child(name) {
                Ok(next) => next,
                Err(InputIssue::Missing) if create => {
                    match mkdirat(&dir, name, Mode::RWXU) {
                        Ok(()) => {
                            let _ = fsync(&dir);
                        }
                        Err(Errno::EXIST) => {}
                        Err(_) => return Err(StateError::Write),
                    }
                    dir.child(name).map_err(directory_error)?
                }
                Err(InputIssue::Missing) => return Ok(None),
                Err(issue) => return Err(directory_error(issue)),
            };
        }
        reject_project(&dir, excluded.as_ref())?;
        let stat = fstat(&dir).map_err(|_| StateError::Read)?;
        if stat.st_uid != geteuid().as_raw() || stat.st_mode & 0o077 != 0 {
            return Err(StateError::Unsafe);
        }
        Ok(Some(Self(dir, profile)))
    }

    pub(crate) fn load(&self, scope: ScopeKey) -> Result<Baseline, StateError> {
        let name = scope.filename();
        if !self.exists(&name)? {
            return Err(StateError::Missing(self.1));
        }
        let mut bytes = Vec::new();
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = openat(&self.0, name.as_str(), flags, Mode::empty()).map_err(|err| match err {
            Errno::NOENT => StateError::Missing(self.1),
            Errno::LOOP => StateError::Unsafe,
            _ => StateError::Read,
        })?;
        let stat = fstat(&fd).map_err(|_| StateError::Read)?;
        check_file(&stat, true)?;
        if stat.st_size as u64 > MAX_BASELINE_BYTES as u64 {
            return Err(BaselineError::Limit.into());
        }
        File::from(fd)
            .take((MAX_BASELINE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| StateError::Read)?;
        Ok(Baseline::decode(&bytes, scope, self.1)?)
    }

    pub(crate) fn check_target(&self, scope: ScopeKey, replace: bool) -> Result<(), StateError> {
        if replace {
            self.load(scope)?;
        } else if self.exists(&scope.filename())? {
            return Err(StateError::Exists(self.1));
        }
        Ok(())
    }

    /// Returns whether syncing the committed directory succeeded.
    pub(crate) fn commit(
        self,
        scope: ScopeKey,
        replace: bool,
        bytes: &[u8],
    ) -> Result<bool, StateError> {
        self.lock()?;
        self.check_target(scope, replace)?;
        if self.exists(PENDING)? {
            unlinkat(&self.0, PENDING, AtFlags::empty()).map_err(|_| StateError::Write)?;
        }
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd = openat(&self.0, PENDING, flags, Mode::RUSR | Mode::WUSR)
            .map_err(|_| StateError::Write)?;
        let result = (|| {
            let mut file = File::from(fd);
            check_file(&fstat(&file).map_err(|_| StateError::Write)?, false)?;
            file.write_all(bytes).map_err(|_| StateError::Write)?;
            file.sync_all().map_err(|_| StateError::Write)?;
            let name = scope.filename();
            if replace {
                renameat(&self.0, PENDING, &self.0, name.as_str())
                    .map_err(|_| StateError::Write)?;
            } else {
                renameat_with(
                    &self.0,
                    PENDING,
                    &self.0,
                    name.as_str(),
                    RenameFlags::NOREPLACE,
                )
                .map_err(|error| {
                    if error == Errno::EXIST {
                        StateError::Exists(self.1)
                    } else {
                        StateError::Write
                    }
                })?;
            }
            Ok(fsync(&self.0).is_ok())
        })();
        if result.is_err() {
            let _ = unlinkat(&self.0, PENDING, AtFlags::empty());
        }
        result
    }

    pub(crate) fn delete(self, scope: ScopeKey) -> Result<bool, StateError> {
        self.lock()?;
        let name = scope.filename();
        if !self.exists(&name)? {
            return Err(StateError::Missing(self.1));
        }
        unlinkat(&self.0, name.as_str(), AtFlags::empty()).map_err(|_| StateError::Write)?;
        Ok(fsync(&self.0).is_ok())
    }

    fn lock(&self) -> Result<(), StateError> {
        flock(&self.0, FlockOperation::NonBlockingLockExclusive).map_err(|error| {
            if error == Errno::WOULDBLOCK || error == Errno::AGAIN {
                StateError::Busy
            } else {
                StateError::Write
            }
        })
    }

    fn exists(&self, name: &str) -> Result<bool, StateError> {
        match statat(&self.0, OsStr::new(name), AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => {
                check_file(&stat, false)?;
                Ok(true)
            }
            Err(Errno::NOENT) => Ok(false),
            Err(_) => Err(StateError::Read),
        }
    }
}

fn reject_project(directory: &Directory, project: Option<&Directory>) -> Result<(), StateError> {
    if let Some(project) = project
        && directory.same_as(project).map_err(directory_error)?
    {
        return Err(StateError::InsideProject);
    }
    Ok(())
}

fn check_file(stat: &Stat, opened: bool) -> Result<(), StateError> {
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile
        || stat.st_uid != geteuid().as_raw()
        || stat.st_mode & 0o077 != 0
        || stat.st_nlink > 1
        || (!opened && stat.st_nlink != 1)
    {
        return Err(StateError::Unsafe);
    }
    Ok(())
}

fn check_ancestor(directory: &Directory) -> Result<(), StateError> {
    let stat = fstat(directory).map_err(|_| StateError::Read)?;
    if (stat.st_uid != 0 && stat.st_uid != geteuid().as_raw())
        || (stat.st_mode & 0o022 != 0 && stat.st_mode & 0o1000 == 0)
    {
        return Err(StateError::Unsafe);
    }
    Ok(())
}

fn directory_error(issue: InputIssue) -> StateError {
    match issue {
        InputIssue::Link | InputIssue::UnsafeEntry => StateError::Unsafe,
        _ => StateError::Read,
    }
}
