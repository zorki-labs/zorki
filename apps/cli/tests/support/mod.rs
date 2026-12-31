use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use super::TempDir;

pub(super) struct Environment {
    pub(super) temp: TempDir,
    pub(super) home: PathBuf,
    pub(super) project: PathBuf,
    pub(super) codex: PathBuf,
    pub(super) state: PathBuf,
}

impl Environment {
    pub(super) fn new(project: &str) -> Self {
        let temp = TempDir::new();
        let home = temp.0.join("home");
        let project = temp.0.join(project);
        let codex = temp.0.join("codex");
        for directory in [&home, &project, &codex] {
            fs::create_dir(directory).unwrap();
        }
        let state = temp.0.join("state");
        Self {
            temp,
            home,
            project,
            codex,
            state,
        }
    }

    pub(super) fn command(&self) -> Command {
        let mut command = self.temp.zorki();
        command
            .current_dir(&self.project)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CODEX_HOME", &self.codex)
            .env("ZORKI_STATE_DIR", &self.state)
            .env_remove("CI");
        command
    }

    pub(super) fn run(&self, arguments: &[&str]) -> Output {
        self.command()
            .args(arguments)
            .arg("--allow-redirected-output")
            .output()
            .unwrap()
    }

    pub(super) fn run_ci(&self, arguments: &[&str]) -> Output {
        self.command()
            .env("CI", "true")
            .args(arguments)
            .output()
            .unwrap()
    }

    pub(super) fn write(&self, path: &str, data: &[u8]) -> PathBuf {
        self.temp.write(path, data)
    }

    pub(super) fn script(&self, skill: &str, file: &str, data: &[u8]) -> PathBuf {
        self.write(&format!("{skill}/scripts/{file}"), data)
    }

    pub(super) fn manifest(&self, skill: &str, data: &[u8]) -> PathBuf {
        self.write(&format!("{skill}/SKILL.md"), data)
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(super) fn baselines(&self) -> Vec<PathBuf> {
        let mut paths: Vec<_> = fs::read_dir(&self.state)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect();
        paths.sort_unstable();
        paths
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(super) fn baseline(&self) -> PathBuf {
        let paths = self.baselines();
        assert_eq!(paths.len(), 1);
        paths.into_iter().next().unwrap()
    }
}
