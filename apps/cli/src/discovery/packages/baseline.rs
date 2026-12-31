use zorki_core::coverage::Problem;
use zorki_core::environment::{CapturedScript, PackageCapture};
use zorki_core::inventory::{ArtifactIdRef, SkillId};
use zorki_core::skill_package::{PackageFiles, Script, ScriptOutcome};

use super::inspect_scripts;
use crate::local_fs::{Directory, ReadBudget};

pub(in crate::discovery) fn capture_scripts(
    package: &Directory,
    skill: &SkillId,
    budget: &mut ReadBudget,
    capture: &PackageCapture<'_>,
) -> PackageFiles<CapturedScript> {
    inspect_scripts(
        package,
        budget,
        CapturedScript::unverified,
        |dir, name, path, language, budget| {
            let Some(artifact) = ArtifactIdRef::script(skill, &path) else {
                return CapturedScript::unverified(Script::unavailable_name());
            };
            match dir.file(name).and_then(|file| file.read_consistent(budget)) {
                Ok(bytes) => capture.inspect_script(artifact, language, &bytes),
                Err(issue) => CapturedScript::unverified(Script {
                    path,
                    outcome: ScriptOutcome::Skipped(Problem::Input(issue)),
                }),
            }
        },
    )
}
