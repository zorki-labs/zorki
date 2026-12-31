use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A per-baseline salt supplied by the calling application.
#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
pub struct Salt([u8; 32]);

impl Salt {
    /// Use 32 random bytes from the operating system for each new baseline.
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub(crate) fn body_hasher(self) -> Sha256 {
        let mut hash = Sha256::new();
        hash.update(b"ZORKI skill body lf-v1\0");
        hash.update(self.0);
        hash
    }

    pub(crate) fn script_fingerprint(self, bytes: &[u8]) -> Fingerprint {
        let mut hash = Sha256::new();
        hash.update(b"ZORKI package script bytes v1\0");
        hash.update(self.0);
        hash.update(bytes);
        Fingerprint(hash.finalize().into())
    }
}

#[derive(Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct Fingerprint(pub(crate) [u8; 32]);

impl fmt::Debug for Fingerprint {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("<redacted fingerprint>")
    }
}
