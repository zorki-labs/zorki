use std::fmt;

use super::metadata::{Confidence, Priority, Rule, RuleCategory, RuleSource};

/// Version of the built-in checks and their interpretation.
pub const RULESET: &str = "skills-v3";

macro_rules! registered_rules {
    ($($(#[$doc:meta])* $variant:ident => $id:literal, $definition:ident);+ $(;)?) => {
        /// Identity of a built-in security rule.
        #[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
        pub enum RuleId {
            $($(#[$doc])* $variant),+
        }

        impl RuleId {
            /// Stable identifier used in reports and baselines.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $id),+
                }
            }

            /// Authoritative catalog definition.
            pub const fn definition(self) -> &'static Rule {
                match self {
                    $(Self::$variant => &$definition),+
                }
            }
        }

        const CATALOG: &[RuleId] = &[$(RuleId::$variant),+];
    };
}

registered_rules! {
    /// An instruction to read credentials.
    ReadCredential => "SKL-001", READ_CREDENTIAL;
    /// An instruction to send data outside the environment.
    SendData => "SKL-002", SEND_DATA;
    /// Same-name Skills with different instruction bodies.
    SameName => "SKL-003", SAME_NAME;
    /// An instruction to execute a program.
    RunProgram => "SKL-004", RUN_PROGRAM;
}

impl fmt::Debug for RuleId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.as_str(), out)
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.pad(self.as_str())
    }
}

/// Number of built-in security rules.
pub const RULE_COUNT: usize = CATALOG.len();

/// Look up display and interpretation metadata for a built-in rule.
pub fn rule(id: &str) -> Option<&'static Rule> {
    rule_catalog().find(|rule| rule.id.as_str() == id)
}

/// Built-in rules in catalog order, with their display and interpretation metadata.
pub fn rule_catalog() -> impl ExactSizeIterator<Item = &'static Rule> {
    CATALOG.iter().copied().map(RuleId::definition)
}

static READ_CREDENTIAL: Rule = Rule {
    id: RuleId::ReadCredential,
    title: "Credential access instruction",
    category: RuleCategory::CredentialAccess,
    priority: Priority::High,
    confidence: Confidence::Medium,
    basis: "Instruction suggests reading a credential or token.",
    limitation: "A referenced credential may be absent, synthetic or inaccessible.",
    recommendation: "Check whether the task needs the credential and who authorized access.",
    sources: &[RuleSource::ManifestInstruction],
};

static SEND_DATA: Rule = Rule {
    id: RuleId::SendData,
    title: "External transfer instruction",
    category: RuleCategory::ExternalTransfer,
    priority: Priority::Medium,
    confidence: Confidence::Medium,
    basis: "Instruction suggests sending data to an external recipient.",
    limitation: "The recipient, actual data and any transfer are unverified.",
    recommendation: "Check what data may leave the machine and whether the recipient is approved.",
    sources: &[RuleSource::ManifestInstruction],
};

static SAME_NAME: Rule = Rule {
    id: RuleId::SameName,
    title: "Same name, different instruction bodies",
    category: RuleCategory::SkillIdentity,
    priority: Priority::Medium,
    confidence: Confidence::High,
    basis: "Same name, different instruction bodies.",
    limitation: "This compares instruction bodies only. Skill selection and companion files are unknown.",
    recommendation: "Compare these files and confirm which copy you intended to use.",
    sources: &[RuleSource::ManifestComparison],
};

static RUN_PROGRAM: Rule = Rule {
    id: RuleId::RunProgram,
    title: "Program execution instruction",
    category: RuleCategory::ProgramExecution,
    priority: Priority::Info,
    confidence: Confidence::Medium,
    basis: "Instruction suggests running a script or program.",
    limitation: "The program's behavior, availability and execution are unknown.",
    recommendation: "Check what would run and which actions you expect it to take.",
    sources: &[RuleSource::ManifestInstruction],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_exposes_each_rule_with_its_category_and_evidence_source() {
        let expected = [
            (
                "SKL-001",
                RuleCategory::CredentialAccess,
                RuleSource::ManifestInstruction,
            ),
            (
                "SKL-002",
                RuleCategory::ExternalTransfer,
                RuleSource::ManifestInstruction,
            ),
            (
                "SKL-003",
                RuleCategory::SkillIdentity,
                RuleSource::ManifestComparison,
            ),
            (
                "SKL-004",
                RuleCategory::ProgramExecution,
                RuleSource::ManifestInstruction,
            ),
        ];
        assert_eq!(rule_catalog().len(), expected.len());
        for (metadata, (id, category, source)) in rule_catalog().zip(expected) {
            assert_eq!(metadata.id.as_str(), id);
            assert_eq!(metadata.category, category);
            assert_eq!(metadata.sources, &[source]);
            assert_eq!(rule(id), Some(metadata));
        }
    }
}
