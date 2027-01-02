use std::fs::{self, Metadata, OpenOptions};
use std::io::{self, Read};
use std::path::Path;

use zorki_core::MAX_INPUT_BYTES;
use zorki_core::mcp::{Format, Source, SourceRole};

pub(crate) struct ConfigFile {
    format: Format,
    label: String,
    bytes: Vec<u8>,
}

impl ConfigFile {
    pub(crate) fn source(&self) -> Source<'_> {
        Source::new(self.format, &self.label, &self.bytes)
    }
}

pub(crate) fn read(
    path: &Path,
    role: SourceRole,
    explicit_format: Option<Format>,
) -> Result<ConfigFile, String> {
    let label = path
        .file_name()
        .map_or_else(|| "selected file".into(), |name| name.to_string_lossy());
    let role = source_role(role);
    let error = |reason: &str| format!("{role} source: {reason}");
    let read_error = |cause: io::Error| error(&format!("could not read file ({})", cause.kind()));

    check_metadata(&fs::metadata(path).map_err(read_error)?).map_err(|reason| error(&reason))?;
    let format = crate::discovery::file_format(path, explicit_format)
        .map_err(|reason| error(&format!("{reason} Use --format.")))?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A selected path can change between the metadata check and open.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(read_error)?;
    let metadata = file.metadata().map_err(read_error)?;
    check_metadata(&metadata).map_err(|reason| error(&reason))?;
    let bytes = read_bounded(file, metadata.len()).map_err(read_error)?;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(error(&size_message()));
    }

    Ok(ConfigFile {
        format,
        label: label.into_owned(),
        bytes,
    })
}

pub(crate) fn source_role(role: SourceRole) -> &'static str {
    match role {
        SourceRole::Current => "current",
        SourceRole::Before => "before",
        SourceRole::After => "after",
    }
}

pub(crate) fn read_bounded(file: impl Read, length: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(length.min(MAX_INPUT_BYTES as u64) as usize);
    file.take(MAX_INPUT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn check_metadata(metadata: &Metadata) -> Result<(), String> {
    if !metadata.is_file() {
        return Err("select a regular file".to_owned());
    }
    if metadata.len() > MAX_INPUT_BYTES as u64 {
        return Err(size_message());
    }
    Ok(())
}

fn size_message() -> String {
    format!("input exceeds {MAX_INPUT_BYTES} bytes")
}
