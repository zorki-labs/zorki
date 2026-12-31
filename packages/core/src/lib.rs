//! Synchronous, in-memory analysis of AI assistant configuration.
//!
//! ```
//! use zorki_core::mcp::{Format, Source, scan};
//!
//! let bytes = b"[mcp_servers.docs]\ncommand = 'docs-example'\nenabled = false";
//! let report = scan(Source::new(Format::CodexToml, "config.toml", bytes))?;
//! assert!(!report.after().servers["docs"].is_enabled());
//! # Ok::<(), zorki_core::mcp::AnalysisError>(())
//! ```
//!
//! ```compile_fail,E0432
//! use zorki_core::Format;
//! ```
#![deny(missing_docs)]

mod adapters;
mod analysis;
mod base;
/// Coverage and bounded analysis failures for Skill inputs.
pub mod coverage;
mod detectors;
mod diff;
/// Typed environment baselines and coverage-aware comparison.
pub mod environment;
mod error;
/// Typed observations and finding locations for Skill review.
pub mod evidence;
/// Typed local configuration and Agent Skills inventory.
pub mod inventory;
pub mod mcp;
mod model;
/// Static catalog and metadata for built-in Skill security rules.
pub mod rules;
/// Static review of explicitly selected Agent Skill scripts.
pub mod skill_package;
/// Static, local review of Agent Skill instruction bodies.
pub mod skill_review;

pub use base::MAX_INPUT_BYTES;
