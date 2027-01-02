#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) mod baseline;

use std::collections::BTreeMap;
use std::ffi::OsStr;

use zorki_core::coverage::Problem;
use zorki_core::evidence::Language;
use zorki_core::inventory::{InputIssue, Inventory, Skill, SkillId, SourceId};
use zorki_core::skill_package::{PackageFiles, Script, ScriptOutcome, inspect};

use super::{locations::open_relative, shared::safe_segment};
use crate::local_fs::{Directory, Identity, Kind, ReadBudget};

#[derive(Default)]
pub(super) struct PackageInputs {
    roots: BTreeMap<SkillId, Result<Identity, InputIssue>>,
    scripts: ScriptScanner,
}

#[derive(Default)]
pub(super) struct ScriptScanner {
    inspected: BTreeMap<(Identity, Language), ScriptOutcome>,
}

impl PackageInputs {
    pub(super) fn track(&mut self, skill: &Skill, child: &Directory) {
        self.roots.insert(skill.id().clone(), child.identity());
    }

    pub(super) fn collect<Entry>(
        &mut self,
        inventory: &Inventory,
        parents: &BTreeMap<SourceId, Directory>,
        budget: &mut ReadBudget,
        mut inspect: impl FnMut(
            &mut ScriptScanner,
            &SkillId,
            &Directory,
            &mut ReadBudget,
        ) -> PackageFiles<Entry>,
    ) -> BTreeMap<SkillId, PackageFiles<Entry>> {
        inventory
            .inputs()
            .groups()
            .iter()
            .flat_map(|location| &location.skills)
            .map(|skill| {
                let files = match self.roots.get(skill.id()).copied() {
                    None => PackageFiles::ManifestUnavailable,
                    Some(Err(issue)) => PackageFiles::Skipped(issue),
                    Some(Ok(identity)) => match parents
                        .get(&skill.id().source)
                        .ok_or(InputIssue::Unavailable)
                        .and_then(|parent| reopen(parent, skill.id(), identity, budget))
                    {
                        Ok(child) => inspect(&mut self.scripts, skill.id(), &child, budget),
                        Err(issue) => PackageFiles::Skipped(issue),
                    },
                };
                (skill.id().clone(), files)
            })
            .collect()
    }
}

fn reopen(
    parent: &Directory,
    skill: &SkillId,
    identity: Identity,
    budget: &mut ReadBudget,
) -> Result<Directory, InputIssue> {
    let path = skill.directory().ok_or(InputIssue::UnsafeEntry)?;
    // Reserve the walk through the recorded relative path and the scripts lookup.
    budget.charge_entries(path.split('/').count() + 1)?;
    open_verified_package(parent, path, identity)
}

pub(super) fn open_verified_package(
    parent: &Directory,
    path: &str,
    identity: Identity,
) -> Result<Directory, InputIssue> {
    let child = open_relative(parent, path)?;
    if child.identity()? != identity {
        return Err(InputIssue::UnsafeEntry);
    }
    Ok(child)
}

fn inspect_scripts<Entry>(
    package: &Directory,
    budget: &mut ReadBudget,
    unverified: impl Fn(Script) -> Entry,
    mut read: impl FnMut(&Directory, &OsStr, String, Language, &mut ReadBudget) -> Entry,
) -> PackageFiles<Entry> {
    let directory = match package.child(OsStr::new("scripts")) {
        Ok(directory) => directory,
        Err(InputIssue::Missing) => return PackageFiles::Absent,
        Err(issue) => return PackageFiles::Skipped(issue),
    };
    let entries = match directory.entries(budget) {
        Ok(entries) => entries,
        Err(issue) => return PackageFiles::Skipped(issue),
    };
    PackageFiles::Listed(
        entries
            .into_iter()
            .map(|name| {
                let Some(label) = safe_segment(&name) else {
                    return unverified(Script::unavailable_name());
                };
                let path = format!("scripts/{label}");
                let outcome = match directory.kind(&name) {
                    Ok(Kind::Directory) => ScriptOutcome::Nested,
                    Err(issue) => ScriptOutcome::Skipped(Problem::Input(issue)),
                    Ok(Kind::File) => match Language::from_filename(label) {
                        Some(language) => return read(&directory, &name, path, language, budget),
                        None => ScriptOutcome::without_analyzer(label),
                    },
                };
                unverified(Script { path, outcome })
            })
            .collect(),
    )
}

impl ScriptScanner {
    pub(super) fn inspect(&mut self, package: &Directory, budget: &mut ReadBudget) -> PackageFiles {
        inspect_scripts(
            package,
            budget,
            std::convert::identity,
            |dir, name, path, language, budget| Script {
                path,
                outcome: self.read(dir, name, language, budget),
            },
        )
    }

    fn read(
        &mut self,
        directory: &Directory,
        name: &OsStr,
        language: Language,
        budget: &mut ReadBudget,
    ) -> ScriptOutcome {
        let file = match directory.file(name) {
            Ok(file) => file,
            Err(issue) => return ScriptOutcome::Skipped(Problem::Input(issue)),
        };
        self.inspected
            .entry((file.identity, language))
            .or_insert_with(|| {
                match file
                    .read(budget)
                    .map_err(Problem::Input)
                    .and_then(|bytes| inspect(language, &bytes))
                {
                    Ok(report) => ScriptOutcome::Inspected(report),
                    Err(problem) => ScriptOutcome::Skipped(problem),
                }
            })
            .clone()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use zorki_core::inventory::{Scope, SourceKind};

    use super::*;

    #[test]
    fn package_reopen_uses_the_nested_identity_without_following_links() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("zorki-nested-package-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(root.join("bundle/installed/review")).unwrap();
        fs::create_dir(root.join("review")).unwrap();
        let parent = Directory::open(&root).unwrap();
        let recorded = open_relative(&parent, "bundle/installed/review")
            .unwrap()
            .identity()
            .unwrap();
        let id = SkillId {
            source: SourceId::anchored(
                Scope::User,
                SourceKind::CodexHome,
                "plugins/cache/synthetic/skills".parse().unwrap(),
            ),
            relative_path: "bundle/installed/review/SKILL.md".parse().unwrap(),
        };

        let short_budget = reopen(&parent, &id, recorded, &mut ReadBudget::new(3, 0));
        let exact_budget = reopen(&parent, &id, recorded, &mut ReadBudget::new(4, 0));
        fs::rename(root.join("bundle"), root.join("original")).unwrap();
        fs::create_dir_all(root.join("bundle/installed/review")).unwrap();
        let replaced = open_verified_package(&parent, "bundle/installed/review", recorded);
        fs::remove_dir_all(root.join("bundle")).unwrap();
        symlink("original", root.join("bundle")).unwrap();
        let linked = reopen(&parent, &id, recorded, &mut ReadBudget::new(4, 0));
        fs::remove_dir_all(&root).unwrap();

        assert!(matches!(short_budget, Err(InputIssue::EntryLimit)));
        assert!(exact_budget.unwrap().identity().unwrap() == recorded);
        assert!(matches!(replaced, Err(InputIssue::UnsafeEntry)));
        assert!(matches!(linked, Err(InputIssue::Link)));
    }
}
