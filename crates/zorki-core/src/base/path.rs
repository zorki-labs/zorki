use std::fmt;
use std::ops::Deref;
use std::str::FromStr;
use std::sync::Arc;

use serde::{Deserialize, Serialize, Serializer};

/// A bounded, slash-separated identity relative to an observed source.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(try_from = "String")]
pub struct RelativePath(pub(super) Arc<str>);

impl RelativePath {
    /// Validate a relative path without interpreting it as an OS path.
    ///
    /// # Errors
    /// Returns an error for an absolute, ambiguous, or oversized path.
    pub fn new(path: &str) -> Result<Self, InvalidRelativePath> {
        if !is_relative(path) {
            return Err(InvalidRelativePath);
        }
        Ok(Self(path.into()))
    }

    /// The exact spelling of the relative path.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RelativePath {
    type Error = InvalidRelativePath;

    fn try_from(path: String) -> Result<Self, Self::Error> {
        Self::new(&path)
    }
}

impl FromStr for RelativePath {
    type Err = InvalidRelativePath;

    fn from_str(path: &str) -> Result<Self, Self::Err> {
        Self::new(path)
    }
}

impl Deref for RelativePath {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for RelativePath {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.as_str())
    }
}

impl Serialize for RelativePath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// A path cannot be used as a registered relative identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidRelativePath;

impl fmt::Display for InvalidRelativePath {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Invalid relative input path")
    }
}

impl std::error::Error for InvalidRelativePath {}

pub(crate) fn is_relative(path: &str) -> bool {
    path.len() <= 4096
        && !path.contains(['\\', ':', '\0'])
        && path
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}
