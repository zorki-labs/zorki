mod artifact;
pub(crate) mod bounded;
mod fingerprint;
mod format;
mod identity;
mod input;
mod path;

pub use artifact::{ArtifactId, ArtifactIdRef, ArtifactKind};
pub(crate) use fingerprint::Fingerprint;
pub use fingerprint::Salt;
pub(crate) use format::may_be_code;
pub use format::{Format, Language};
pub use identity::{Scope, SkillId, SourceId, SourceKind};
pub use input::InputIssue;
pub(crate) use path::is_relative;
pub use path::{InvalidRelativePath, RelativePath};

/// Maximum bytes accepted from one configuration, manifest, or script.
pub const MAX_INPUT_BYTES: usize = 1024 * 1024;
