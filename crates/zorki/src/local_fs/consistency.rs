use std::fs::File;
use std::os::unix::fs::MetadataExt;
use std::time::SystemTime;

use zorki_core::inventory::InputIssue;

use super::{OpenedFile, ReadBudget, read_bytes};

impl OpenedFile {
    pub(crate) fn read_consistent(self, budget: &mut ReadBudget) -> Result<Vec<u8>, InputIssue> {
        self.read_with_check(budget, || {})
    }

    fn read_with_check(
        self,
        budget: &mut ReadBudget,
        after_read: impl FnOnce(),
    ) -> Result<Vec<u8>, InputIssue> {
        let before = FileStamp::read(&self.file)?;
        let bytes = read_bytes(&self.file, before.len, budget)?;
        after_read();
        let after = FileStamp::read(&self.file)?;
        if before != after || bytes.len() as u64 != after.len {
            return Err(InputIssue::UnstableRead);
        }
        Ok(bytes)
    }
}

#[derive(Eq, PartialEq)]
struct FileStamp {
    len: u64,
    modified: SystemTime,
    changed: (i64, i64),
}

impl FileStamp {
    fn read(file: &File) -> Result<Self, InputIssue> {
        let metadata = file.metadata().map_err(|_| InputIssue::UnstableRead)?;
        if metadata.nlink() != 1 {
            return Err(InputIssue::UnstableRead);
        }
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified().map_err(|_| InputIssue::UnstableRead)?,
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

#[cfg(test)]
mod consistency_tests {
    use std::ffi::OsStr;
    use std::fs;
    use std::io::Write;

    use super::*;
    use crate::local_fs::Directory;

    #[test]
    fn a_file_changed_between_read_and_verification_is_unknown() {
        let temp = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("zorki-read-stamp-{}", std::process::id()));
        fs::create_dir(&temp).unwrap();
        let path = temp.join("example.py");
        fs::write(&path, b"print('example')\n").unwrap();
        let directory = Directory::open(&temp).unwrap();
        let file = directory.file(OsStr::new("example.py")).unwrap();
        let unchanged = directory
            .file(OsStr::new("example.py"))
            .unwrap()
            .read_consistent(&mut ReadBudget::new(0, 100))
            .unwrap();
        let result = file.read_with_check(&mut ReadBudget::new(0, 100), || {
            fs::File::options()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(b"# synthetic\n")
                .unwrap();
        });
        fs::remove_dir_all(&temp).unwrap();
        assert_eq!(unchanged, b"print('example')\n");
        assert_eq!(result, Err(InputIssue::UnstableRead));
    }
}
