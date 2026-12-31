mod dependencies;
mod instructions;
pub(crate) mod manifest;
pub(crate) mod python;
pub(crate) mod shell;

#[cfg(test)]
pub(crate) use instructions::{MAX_BYTES as INSTRUCTION_BYTES, MAX_WORDS as INSTRUCTION_WORDS};

use crate::base::Language;
use crate::coverage::Problem;
use crate::evidence::{Capability, CodeEvidence, Lines, ScriptReview};

pub(crate) const MAX_TOKENS: usize = 32_768;

/// Matches in one script, in source order.
#[derive(Default)]
struct ScriptEvidence {
    observed: Matches,
    /// Operations whose tracked name may have been reassigned.
    candidates: Matches,
}

#[derive(Clone, Copy, Default)]
struct Matches([[usize; 3]; Capability::ALL.len()]);

impl Matches {
    fn record(&mut self, capability: Capability, line: usize) {
        let [first, last, additional] = &mut self.0[capability as usize];
        if *first == 0 {
            *first = line;
            *last = line;
        } else if line > *last {
            *last = line;
            *additional += 1;
        }
    }

    fn contains(&self, capability: Capability) -> bool {
        self.0[capability as usize][0] != 0
    }

    fn evidence(self) -> Vec<CodeEvidence> {
        Capability::ALL
            .into_iter()
            .zip(self.0)
            .filter_map(|(capability, [first, _, additional])| {
                (first != 0).then_some(CodeEvidence {
                    capability,
                    lines: Lines { first, additional },
                })
            })
            .collect()
    }
}

impl ScriptEvidence {
    fn record(&mut self, capability: Capability, line: usize) {
        self.observed.record(capability, line);
    }

    fn record_candidate(&mut self, capability: Capability, line: usize) {
        self.candidates.record(capability, line);
    }

    fn finish(self, language: Language, problem: Option<Problem>) -> ScriptReview {
        let mut ambiguous = self.candidates.evidence();
        ambiguous.retain(|item| !self.observed.contains(item.capability));
        ScriptReview {
            language,
            evidence: self.observed.evidence(),
            ambiguous,
            problem,
        }
    }
}

fn credential(name: &str) -> bool {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return false;
    }
    ["TOKEN", "PASSWORD", "API_KEY", "SECRET", "ACCESS_KEY"]
        .iter()
        .any(|suffix| {
            let Some(start) = name.len().checked_sub(suffix.len()) else {
                return false;
            };
            (start == 0 || name.as_bytes()[start - 1] == b'_')
                && name[start..].eq_ignore_ascii_case(suffix)
        })
}
