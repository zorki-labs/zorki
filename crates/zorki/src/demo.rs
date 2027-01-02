use zorki_core::evidence::Language;
use zorki_core::mcp::{Format, Report, Source, diff};
use zorki_core::skill_package::{OutsideCode, PackageFiles, Script, ScriptOutcome, inspect};
use zorki_core::skill_review::{Inspection, ReviewBuilder};

use crate::discovery::selected::inspect_manifest;

const MANIFEST: &[u8] = include_bytes!("../tests/fixtures/packages/report-format.md");
const SCRIPT: &[u8] = include_bytes!("../tests/fixtures/packages/network.txt");
const MCP_BEFORE: &[u8] = include_bytes!("../../../examples/codex/before.toml");
const MCP_AFTER: &[u8] = include_bytes!("../../../examples/codex/after.toml");

pub(crate) fn skill_report() -> Inspection {
    inspect_formatter(SCRIPT)
}

fn inspect_formatter(script: &[u8]) -> Inspection {
    let mut builder = ReviewBuilder::default();
    let skill = inspect_manifest(&mut builder, Ok(MANIFEST));
    // The sample's entire listing is SKILL.md and one direct Python script.
    let files = PackageFiles::Listed(vec![Script {
        path: "scripts/format.py".into(),
        outcome: inspect(Language::Python, script)
            .map_or_else(ScriptOutcome::Skipped, ScriptOutcome::Inspected),
    }]);
    builder.finish_selected(skill, files, OutsideCode::default())
}

pub(crate) fn mcp_report() -> Result<Report, String> {
    diff(
        Source::new(Format::CodexToml, "before.toml", MCP_BEFORE),
        Source::new(Format::CodexToml, "after.toml", MCP_AFTER),
    )
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use zorki_core::coverage::Coverage;

    use super::*;

    #[test]
    fn a_local_only_formatter_has_no_network_capability() {
        let inspection =
            inspect_formatter(include_bytes!("../tests/fixtures/packages/neutral.txt"));
        assert_eq!(inspection.review().coverage(), Coverage::Complete);
        assert_eq!(inspection.package().matched_capabilities().len(), 0);
        let mut output = Vec::new();
        crate::output::plain::render_skill_demo(&mut crate::text(&mut output), &inspection)
            .unwrap();
        assert!(!String::from_utf8(output).unwrap().contains("CAP-001"));
    }
}
