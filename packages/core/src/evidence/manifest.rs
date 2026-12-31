use std::num::NonZeroUsize;

use crate::rules::InstructionRule as Signal;

use super::{Capability, CapabilityEvidence, Lines};

#[derive(Clone, Copy, Default)]
struct Hits {
    first_line: usize,
    additional_lines: usize,
}

impl Hits {
    fn record(&mut self, line: usize) {
        if self.first_line == 0 {
            self.first_line = line;
        } else {
            self.additional_lines += 1;
        }
    }
}

#[derive(Default)]
pub(crate) struct ManifestAnalysis {
    findings: [Hits; Signal::ALL.len()],
    capabilities: [[Hits; 2]; Capability::ALL.len()],
}

impl ManifestAnalysis {
    pub(crate) fn findings(&self) -> impl Iterator<Item = (Signal, NonZeroUsize, usize)> {
        Signal::ALL
            .into_iter()
            .zip(self.findings)
            .filter_map(|(signal, hits)| {
                Some((
                    signal,
                    NonZeroUsize::new(hits.first_line)?,
                    hits.additional_lines,
                ))
            })
    }

    pub(crate) fn capabilities(
        &self,
    ) -> impl Iterator<Item = (Capability, CapabilityEvidence, Lines)> {
        let kinds = [
            CapabilityEvidence::Instruction,
            CapabilityEvidence::ShellExample,
        ];
        Capability::ALL
            .into_iter()
            .zip(self.capabilities)
            .flat_map(move |(category, hits)| {
                kinds.into_iter().zip(hits).filter_map(move |(kind, hits)| {
                    (hits.first_line != 0).then_some((
                        category,
                        kind,
                        Lines {
                            first: hits.first_line,
                            additional: hits.additional_lines,
                        },
                    ))
                })
            })
    }

    pub(crate) fn record_finding(&mut self, rule: Signal, line: usize) {
        self.findings[rule as usize].record(line);
    }

    pub(crate) fn record_capability(
        &mut self,
        capability: Capability,
        kind: CapabilityEvidence,
        line: usize,
    ) {
        self.capabilities[capability as usize][kind as usize].record(line);
    }
}
