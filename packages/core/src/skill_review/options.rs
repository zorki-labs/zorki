pub use crate::analysis::CapabilityMode;

/// Options for manifest analysis in a single review.
///
/// The default extracts manifest capabilities.
/// Package inputs are supplied separately when finishing the review.
#[derive(Clone, Copy, Default)]
pub struct AnalysisOptions {
    /// Whether to analyze manifest capabilities.
    pub manifest_capabilities: CapabilityMode,
}
