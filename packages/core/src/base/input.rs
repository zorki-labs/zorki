use std::fmt;

/// A filesystem observation supplied by the application, without OS diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputIssue {
    /// The entry was outside the requested checks.
    NotChecked,
    /// The entry did not exist.
    Missing,
    /// The path was a symbolic link, hard link, or reparse point.
    Link,
    /// The entry had an incompatible file type or unsafe name.
    UnsafeEntry,
    /// The entry could not be inspected or read.
    Unreadable,
    /// The location itself was unavailable.
    Unavailable,
    /// The file exceeded 1 MiB.
    FileLimit,
    /// The inventory read budget was exhausted.
    ByteLimit,
    /// The inventory entry budget was exhausted.
    EntryLimit,
    /// The listing reached the maximum directory depth.
    DepthLimit,
    /// The listed names reached their total size limit.
    PathLimit,
    /// Metadata could not establish a consistent read of an open file.
    UnstableRead,
    /// Repeated or conflicting input identities prevent a reliable association.
    AmbiguousIdentity,
}

impl fmt::Display for InputIssue {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::NotChecked => "Not checked",
            Self::Missing => "Not found",
            Self::Link => "Skipped a link",
            Self::UnsafeEntry => "Skipped an unsafe or non-regular entry",
            Self::Unreadable => "Could not read the entry",
            Self::Unavailable => "Location unavailable",
            Self::FileLimit => "File exceeds the 1 MiB limit",
            Self::ByteLimit => "Inventory byte limit reached",
            Self::EntryLimit => "Inventory entry limit reached",
            Self::DepthLimit => "Directory depth limit reached",
            Self::PathLimit => "Listed path size limit reached",
            Self::UnstableRead => "File read consistency could not be verified",
            Self::AmbiguousIdentity => "Ambiguous input identity",
        })
    }
}
