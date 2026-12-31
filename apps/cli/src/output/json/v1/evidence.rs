use serde::ser::{Error as _, SerializeSeq as _};
use serde::{Serialize, Serializer};
use zorki_core::evidence::{CodeMatch, Lines, TextEvidence};
use zorki_core::evidence::{Evidence, Finding};
use zorki_core::rules::{Confidence, Priority};
use zorki_core::skill_package::{CapabilitySources, PackageReport};

use super::{MANIFEST, SafePath, coverage::Reason};

pub(super) struct Findings<'a>(pub(super) &'a [Finding]);

impl Serialize for Findings<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for finding in self.0 {
            let Evidence::Instruction {
                line,
                additional_lines,
                ..
            } = finding.evidence()
            else {
                return Err(S::Error::custom(
                    "inspect evidence must cite a manifest instruction",
                ));
            };
            seq.serialize_element(&FindingV1 {
                id: finding.rule_id().as_str(),
                priority: match finding.rule().priority {
                    Priority::High => "high",
                    Priority::Medium => "medium",
                    Priority::Info => "info",
                },
                confidence: match finding.rule().confidence {
                    Confidence::High => "high",
                    Confidence::Medium => "medium",
                },
                evidence: InstructionV1 {
                    kind: "instruction",
                    location: ManifestLocation::from(Lines {
                        first: *line,
                        additional: *additional_lines,
                    }),
                },
            })?;
        }
        seq.end()
    }
}

#[derive(Debug, Serialize)]
struct FindingV1 {
    id: &'static str,
    priority: &'static str,
    confidence: &'static str,
    evidence: InstructionV1,
}

#[derive(Debug, Serialize)]
struct InstructionV1 {
    kind: &'static str,
    #[serde(flatten)]
    location: ManifestLocation,
}

pub(super) struct Capabilities<'a>(pub(super) &'a PackageReport);

impl Serialize for Capabilities<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.matched_capabilities().map(|sources| CapabilityV1 {
            id: sources.capability.id(),
            text: TextV1::from(sources.text),
            code: match sources.code_match() {
                CodeMatch::Observed => CodeV1::Observed {
                    locations: CodeLocations(sources),
                },
                CodeMatch::Ambiguous => CodeV1::Ambiguous {
                    locations: CodeLocations(sources),
                },
                CodeMatch::Absent => CodeV1::Absent,
                CodeMatch::NoSupportedScripts => CodeV1::NoSupportedScripts,
                CodeMatch::Unknown => CodeV1::Unknown,
            },
        }))
    }
}

#[derive(Serialize)]
struct CapabilityV1<'a> {
    id: &'static str,
    text: TextV1,
    code: CodeV1<'a>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum TextV1 {
    Unknown {
        reason: Reason,
    },
    Absent,
    ExampleOnly {
        example: ManifestLocation,
    },
    Direct {
        instruction: ManifestLocation,
    },
    DirectAndExample {
        instruction: ManifestLocation,
        example: ManifestLocation,
    },
}

impl From<TextEvidence> for TextV1 {
    fn from(text: TextEvidence) -> Self {
        match text {
            TextEvidence::Unknown(reason) => Self::Unknown {
                reason: Reason::from(reason),
            },
            TextEvidence::Absent => Self::Absent,
            TextEvidence::ExampleOnly(example) => Self::ExampleOnly {
                example: example.into(),
            },
            TextEvidence::Direct(instruction) => Self::Direct {
                instruction: instruction.into(),
            },
            TextEvidence::DirectAndExample {
                instruction,
                example,
            } => Self::DirectAndExample {
                instruction: instruction.into(),
                example: example.into(),
            },
        }
    }
}

#[derive(Debug, Serialize)]
struct ManifestLocation {
    path: &'static str,
    first_line: usize,
    additional_lines: usize,
}

impl From<Lines> for ManifestLocation {
    fn from(lines: Lines) -> Self {
        Self {
            path: MANIFEST,
            first_line: lines.first,
            additional_lines: lines.additional,
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum CodeV1<'a> {
    Observed { locations: CodeLocations<'a> },
    Ambiguous { locations: CodeLocations<'a> },
    Absent,
    NoSupportedScripts,
    Unknown,
}

struct CodeLocations<'a>(CapabilitySources<'a>);

impl Serialize for CodeLocations<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(
            self.0
                .code_observations()
                .map(|observation| ScriptLocation {
                    path: SafePath::script(observation.artifact),
                    first_line: observation.lines.first,
                    additional_lines: observation.lines.additional,
                }),
        )
    }
}

#[derive(Debug, Serialize)]
struct ScriptLocation<'a> {
    #[serde(flatten)]
    path: SafePath<'a>,
    first_line: usize,
    additional_lines: usize,
}
