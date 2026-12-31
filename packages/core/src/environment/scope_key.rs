use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Opaque partition key for environment baselines.
#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
pub struct ScopeKey([u8; 32]);

impl ScopeKey {
    /// Derive a scope key from ordered tags and roots chosen by the application.
    pub fn derive(parts: &[&[u8]]) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"ZORKI environment scope v1\0");
        for part in parts {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
        Self(hash.finalize().into())
    }

    /// The storage filename for this scope. Keep it out of reports.
    pub fn filename(self) -> String {
        use std::fmt::Write as _;
        let mut name = String::with_capacity(78);
        name.push_str("baseline-");
        for byte in self.0 {
            let _ = write!(name, "{byte:02x}");
        }
        name.push_str(".json");
        name
    }
}
