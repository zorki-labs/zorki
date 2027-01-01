use super::{TempDir, failure, zorki};

#[test]
fn baseline_commands_refuse_after_consent_on_unsupported_platforms() {
    let temp = TempDir::new();
    temp.write(
        "home/.agents/skills/SYNTHETIC_SKILL/SKILL.md",
        b"SYNTHETIC_BODY",
    );
    let state = temp.0.join("SYNTHETIC_STATE");
    let project = temp.0.join("SYNTHETIC_MISSING_PROJECT");
    for action in [
        &["snapshot"][..],
        &["snapshot", "--replace"],
        &["snapshot", "--delete"],
        &["changes", "--verbose"],
    ] {
        for profile in [&[][..], &["--packages"]] {
            let mut command = zorki();
            command
                .current_dir(&temp.0)
                .env("CI", "true")
                .env("HOME", temp.0.join("home"))
                .env("USERPROFILE", temp.0.join("home"))
                .env("CODEX_HOME", temp.0.join("SYNTHETIC_CODEX_ROOT"))
                .env("ZORKI_STATE_DIR", &state)
                .args(action)
                .args(profile)
                .arg("--project")
                .arg(&project);

            let declined = command.output().unwrap();
            assert_eq!(declined.status.code(), Some(1));
            let error = failure(declined);
            assert!(error.contains("Use --allow-redirected-output"));
            assert!(!error.contains("SYNTHETIC_"));
            assert!(!state.exists());

            let unsupported = command.arg("--allow-redirected-output").output().unwrap();
            assert_eq!(unsupported.status.code(), Some(1));
            assert_eq!(
                failure(unsupported).trim_end(),
                "zorki: Local baseline storage is available on macOS and Linux."
            );
            assert!(!state.exists());
        }
    }
}
