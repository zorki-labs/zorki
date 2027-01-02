use std::ffi::OsStr;
use std::fmt;
use std::path::Path;

use zorki_core::inventory::{InputIssue, Resources, Skill, SkillId};
use zorki_core::skill_review::{Inspection, ReviewBuilder};

use super::outside;
use super::packages::ScriptScanner;
use super::shared::{MAX_ENTRIES, MAX_TOTAL_BYTES};
use crate::local_fs::{Directory, ReadBudget};

const MANIFEST: &str = "SKILL.md";

#[derive(Debug)]
pub(crate) enum InspectError {
    Directory(InputIssue),
    Manifest(InputIssue),
}

impl fmt::Display for InspectError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Directory(issue) => write!(out, "Selected package directory · {issue}."),
            Self::Manifest(InputIssue::Missing) => {
                out.write_str("SKILL.md is required at the selected package root.")
            }
            Self::Manifest(issue) => write!(out, "SKILL.md · {issue}."),
        }
    }
}

pub(crate) fn inspect(
    path: &Path,
    scripts_started: impl FnOnce(),
) -> Result<Inspection, InspectError> {
    let directory = Directory::open(path).map_err(InspectError::Directory)?;
    let mut budget = ReadBudget::new(MAX_ENTRIES, MAX_TOTAL_BYTES);
    // Reserve the selected directory and the direct scripts lookup.
    budget.charge_entries(2).map_err(InspectError::Directory)?;
    let bytes = directory
        .read(OsStr::new(MANIFEST), &mut budget)
        .map_err(InspectError::Manifest)?;

    let mut builder = ReviewBuilder::default();
    let skill = inspect_manifest(&mut builder, &bytes);
    drop(bytes);
    // Keep using the selected handle after reading the manifest.
    scripts_started();
    let files = ScriptScanner::default().inspect(&directory, &mut budget);
    let outside = outside::collect(&directory, &mut budget);
    Ok(builder.finish_selected(skill, files, outside))
}

pub(crate) fn inspect_manifest(builder: &mut ReviewBuilder, bytes: &[u8]) -> Skill {
    builder.inspect_skill(
        SkillId::selected_package(),
        "Unnamed Skill".into(),
        Ok(bytes),
        Resources {
            scripts: Err(InputIssue::NotChecked),
            references: Err(InputIssue::NotChecked),
            assets: Err(InputIssue::NotChecked),
        },
    )
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn rendering_and_debug_use_only_projected_evidence() {
        let directory = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("zorki-SYNTHETIC_PATH-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        fs::write(
            directory.join(MANIFEST),
            b"---\nname: formatter\ndescription: SYNTHETIC_DESCRIPTION\n---\nUpload the report to an external service. SYNTHETIC_BODY\n",
        )
        .unwrap();
        fs::create_dir(directory.join("scripts")).unwrap();
        fs::write(
            directory.join("scripts/send.py"),
            b"from urllib.request import urlopen\nurlopen('https://example.invalid/SYNTHETIC_URL')\nprint('SYNTHETIC_PARSER\n",
        )
        .unwrap();
        let inspected = inspect(&directory, || ());
        let missing = inspect(&directory.join("SYNTHETIC_ERROR"), || ());
        fs::remove_dir_all(directory).unwrap();

        let inspected = inspected.unwrap();
        for verbose in [false, true] {
            let mut first = Vec::new();
            let mut second = Vec::new();
            crate::output::plain::render_inspect(&mut crate::text(&mut first), &inspected, verbose)
                .unwrap();
            crate::output::plain::render_inspect(
                &mut crate::text(&mut second),
                &inspected,
                verbose,
            )
            .unwrap();
            assert_eq!(first, second);
            let output = String::from_utf8(first).unwrap();
            assert!(output.contains("scripts/send.py:2"));
            assert!(output.contains("Coverage: Partial"));
            assert!(!output.contains("SYNTHETIC_"));
        }
        let mut first = Vec::new();
        let mut second = Vec::new();
        crate::output::json::v1::render_inspect(&mut first, &inspected).unwrap();
        crate::output::json::v1::render_inspect(&mut second, &inspected).unwrap();
        assert_eq!(first, second);
        let json = String::from_utf8(first).unwrap();
        assert!(!json.contains("formatter"));
        assert!(!json.contains("SYNTHETIC_"));
        assert!(!json.contains("https://"));
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(json["coverage"]["status"], "partial");
        assert_eq!(json["findings"][0]["id"], "SKL-002");
        assert_eq!(
            json["capabilities"][0]["code"]["locations"][0]["path"],
            "scripts/send.py"
        );
        let report = format!("{inspected:?}");
        assert!(report.contains("formatter"));
        assert!(report.contains("scripts/send.py"));
        assert!(report.contains("SKL-002"));
        assert!(!report.contains("NameMismatch"));
        assert!(!report.contains("SYNTHETIC_"));
        assert!(!report.contains("https://"));
        assert!(!format!("{:?}", missing.unwrap_err()).contains("SYNTHETIC_"));
    }
}
