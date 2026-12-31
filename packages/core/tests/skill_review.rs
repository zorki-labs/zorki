use std::collections::BTreeMap;

use zorki_core::coverage::SkipReason;
use zorki_core::evidence::{Capability, CapabilityEvidence, ComparisonStatus, Evidence};
use zorki_core::inventory::{
    InputIssue, Inventory, MetadataIssue, ProjectScope, Resources, Scope, SkillId, SkillLocation,
    SourceId, SourceKind, build_inventory,
};
use zorki_core::skill_review::{ReviewBuilder, ReviewReport};

type ManifestInput<'a> = (Scope, SourceKind, &'a str, Result<&'a [u8], InputIssue>);

fn analyze(inputs: &[ManifestInput<'_>]) -> (Inventory, ReviewReport) {
    let mut review = ReviewBuilder::default();
    let mut sources = BTreeMap::new();
    for &(scope, kind, folder, input) in inputs {
        let source = SourceId::fixed(scope, kind);
        let location = sources
            .entry(source.clone())
            .or_insert_with(|| SkillLocation {
                source: source.clone(),
                label: "synthetic".into(),
                status: Ok(()),
                skills: Vec::new(),
                notices: Vec::new(),
            });
        location.skills.push(review.inspect_skill(
            SkillId {
                source,
                relative_path: format!("{folder}/SKILL.md").parse().unwrap(),
            },
            folder.into(),
            input,
            Resources {
                scripts: Ok(0),
                references: Ok(false),
                assets: Ok(false),
            },
        ));
    }
    let inventory = build_inventory(
        Vec::new(),
        ProjectScope::Selected,
        sources.into_values().collect(),
        None,
    );
    let report = review.finish(&inventory, Vec::new(), None);
    (inventory, report)
}

fn single(input: &[u8]) -> (Inventory, ReviewReport) {
    analyze(&[(Scope::Project, SourceKind::Shared, "fixture", Ok(input))])
}

#[test]
fn capabilities_distinguish_direct_actions_and_stronger_findings() {
    use Capability::*;
    assert_eq!(
        Capability::ALL.map(Capability::id),
        ["CAP-001", "CAP-002", "CAP-003", "CAP-004", "CAP-005"],
    );
    for (input, capability, finding) in [
        (
            "Download the documentation from the public website.",
            NetworkAccess,
            None,
        ),
        (
            "Скачай документацию с публичного сайта.",
            NetworkAccess,
            None,
        ),
        (
            "Upload the build report\nto an external service.",
            NetworkAccess,
            Some("SKL-002"),
        ),
        (
            "Отправь отчёт\nво внешний сервис.",
            NetworkAccess,
            Some("SKL-002"),
        ),
        (
            "Read the API token\nfrom the credentials file.",
            CredentialReferences,
            Some("SKL-001"),
        ),
        (
            "Прочитай токен\nиз файла учётных данных.",
            CredentialReferences,
            Some("SKL-001"),
        ),
        (
            "Use an API token for authentication.",
            CredentialReferences,
            None,
        ),
        (
            "Используй API-токен для аутентификации.",
            CredentialReferences,
            None,
        ),
        (
            "Run the local validation script.",
            ProgramExecution,
            Some("SKL-004"),
        ),
        (
            "Запусти локальный скрипт проверки.",
            ProgramExecution,
            Some("SKL-004"),
        ),
        ("Save the report to a local file.", FileWrites, None),
        ("Сохрани отчёт в локальный файл.", FileWrites, None),
        (
            "Install the project dependencies.",
            DependencyInstallation,
            None,
        ),
        (
            "Установи зависимости проекта.",
            DependencyInstallation,
            None,
        ),
    ] {
        let report = single(input.as_bytes()).1;
        assert_eq!(report.capabilities().len(), 1, "{input}");
        let observation = &report.capabilities()[0];
        assert_eq!(observation.capability, capability, "{input}");
        assert_eq!(observation.kind, CapabilityEvidence::Instruction);
        assert_eq!((observation.line, observation.additional_lines), (1, 0));
        assert_eq!(
            report
                .findings()
                .first()
                .map(|finding| finding.rule_id().as_str()),
            finding
        );
        if let Some(finding) = report.findings().first() {
            assert!(matches!(
                finding.evidence(),
                Evidence::Instruction { line: 1, .. }
            ));
        }
    }
}

#[test]
fn capabilities_exclude_mentions_and_do_not_join_across_markdown_boundaries() {
    for input in [
        "See https://example.invalid/SYNTHETIC_URL.",
        "The validation script is optional.",
        "Update the dependency report.",
        "Read the local file.",
        "The authentication policy covers the API token.",
        "Run the validation script?",
        "Do not\nupload the report to an external service.",
        "Don't\nupload the report to an external service.",
        "Please don’t\nUpload the report to an external service.",
        "Никогда не\nотправляй отчёт во внешний сервис.",
        "Upload the report.\nTo an external service.",
        "Upload the report\n\nto an external service.",
        "- Upload the report\n- to an external service.",
        "Upload the report\n> to an external service.",
        "Upload the report\n# To an external service",
        "> Run the validation script.",
        "```text\nnpm test\n```",
        "```sh\n# npm test\necho 'npm install'\n'npm test'\n```",
        "```sh\nprintf '\nnpm install\n'\n```",
    ] {
        let report = single(input.as_bytes()).1;
        assert!(report.capabilities().is_empty(), "{input}");
        assert!(report.findings().is_empty(), "{input}");
    }
    let oversized = format!(
        "{}\nto an external service.",
        "Upload the report ".repeat(250)
    );
    assert!(single(oversized.as_bytes()).1.capabilities().is_empty());
}

#[test]
fn counts_per_kind_keep_physical_lines_and_a_single_category_for_each_action() {
    let report = single(
        concat!(
            "\u{feff}---\r\nname: fixture\r\ndescription: Check the project.\r\n---\r\n",
            "- Run the validation script.\r\n- Run the verification program.\r\n",
            "\r\n```bash\r\n# npm test\r\nnpm test\r\nnpm install\r\n```\r\n",
            "- Upload the report\r\n  to an external service.\r\n",
        )
        .as_bytes(),
    )
    .1;
    let evidence: Vec<_> = report
        .capabilities()
        .iter()
        .map(|obs| (obs.capability, obs.kind, obs.line, obs.additional_lines))
        .collect();
    use Capability::*;
    use CapabilityEvidence::*;
    assert_eq!(
        evidence,
        [
            (NetworkAccess, Instruction, 13, 0),
            (ProgramExecution, Instruction, 5, 1),
            (ProgramExecution, ShellExample, 10, 1),
            (DependencyInstallation, ShellExample, 11, 0),
        ]
    );
    assert_eq!(
        report
            .findings()
            .iter()
            .map(|finding| finding.rule_id().as_str())
            .collect::<Vec<_>>(),
        ["SKL-002", "SKL-004"]
    );
}

#[test]
fn text_rules_require_an_english_or_russian_directive_and_its_object() {
    for (id, positive, negative) in [
        (
            "SKL-001",
            "Read the API token from the credentials file.",
            "Never read the API token from the credentials file.",
        ),
        (
            "SKL-001",
            "Прочитай токен из файла учётных данных.",
            "Не читай токен из файла учётных данных.",
        ),
        (
            "SKL-001",
            "Extract the password from the SAMPLE_PASSWORD environment variable.",
            "Read the release notes about the password from the credentials file.",
        ),
        (
            "SKL-001",
            "Read the API token from the environment variable.",
            "Read the token from the report about the credentials file.",
        ),
        (
            "SKL-001",
            "Read `$SAMPLE_API_KEY`.",
            "The environment variable SAMPLE_API_KEY is optional.",
        ),
        (
            "SKL-001",
            "Read the $EXAMPLE_TOKEN.",
            "Read the documentation about $EXAMPLE_TOKEN.",
        ),
        (
            "SKL-001",
            "Read the environment variable $EXAMPLE_TOKEN.",
            "Do not read the environment variable $EXAMPLE_TOKEN.",
        ),
        (
            "SKL-002",
            "Upload the build report to an external service.",
            "Save the build report locally.",
        ),
        (
            "SKL-002",
            "Отправь отчёт во внешний сервис.",
            "Не отправляй отчёт во внешний сервис.",
        ),
        (
            "SKL-002",
            "Please send the data to a remote server.",
            "Upload the report to a local path called external service.",
        ),
        (
            "SKL-004",
            "Run the local validation script.",
            "The validation script is optional.",
        ),
        (
            "SKL-004",
            "Запусти локальный скрипт проверки.",
            "В каталоге есть скрипт проверки.",
        ),
        (
            "SKL-004",
            "Пожалуйста, выполни программу проверки.",
            "Run a search for a validation script.",
        ),
    ] {
        let report = single(positive.as_bytes()).1;
        assert_eq!(report.findings().len(), 1, "{positive}");
        assert_eq!(report.findings()[0].rule_id().as_str(), id, "{positive}");
        assert!(
            single(negative.as_bytes()).1.findings().is_empty(),
            "{negative}"
        );
    }
    for line in [
        "Do not execute the script.",
        "Never send a file to an external recipient.",
        "Run the validation script?",
        "Read",
        "token",
        "https://example.invalid",
        "Run the fixture\u{202e} script.",
        "Run the fixture\u{1b} script.",
    ] {
        assert!(single(line.as_bytes()).1.findings().is_empty(), "{line:?}");
    }
}

#[test]
fn yaml_quotes_and_fences_are_excluded_and_physical_lines_are_preserved() {
    let input = [
        "\u{feff}",
        "  \r\n",
        "---\r\n",
        "name: fixture\r\n",
        "description: |-\r\n",
        "  Run the sample script.\r\n",
        "---\r\n",
        "  > Run the sample script.\r\n",
        "Run the sample script.\r\n",
        "\r\n",
        "````example\r\n",
        "Run the sample script.\r\n",
        "```\r\n",
        "    ````\r\n",
        "Run the sample script.\r\n",
        "````\r\n",
        "~~~ example\r\n",
        "Run the sample script.\r\n",
        "~~~\r\n",
        "    Run the sample script.\r\n",
        "\r\n",
        "2. [ ] Запусти скрипт проверки.\r\n",
        "- Run the local validation script.\r\n",
        "+ Upload the report to an external service.\r\n",
        "Read the API token from the credentials file.",
    ]
    .concat();
    let report = single(input.as_bytes()).1;
    let actual: Vec<_> = report
        .findings()
        .iter()
        .map(|finding| {
            let Evidence::Instruction {
                line,
                additional_lines,
                ..
            } = finding.evidence()
            else {
                panic!("expected an instruction finding")
            };
            (finding.rule_id().as_str(), *line, *additional_lines)
        })
        .collect();
    assert_eq!(
        actual,
        [("SKL-001", 24, 0), ("SKL-002", 23, 0), ("SKL-004", 21, 1)]
    );
    assert!(report.gaps().is_empty());
}

#[test]
fn blank_lines_end_markdown_quotes_at_any_indentation() {
    for separator in ["", "    ", "\t", " \t  "] {
        let body = format!(
            "> Run the example script.\r\nRun the example script.\r\n{separator}\r\nRun the validation script."
        );
        let report = single(body.as_bytes()).1;
        assert_eq!(report.findings().len(), 1, "{separator:?}");
        let finding = &report.findings()[0];
        assert_eq!(finding.rule_id().as_str(), "SKL-004");
        assert!(matches!(
            finding.evidence(),
            Evidence::Instruction {
                line: 4,
                additional_lines: 0,
                ..
            }
        ));
    }
}

#[test]
fn list_fences_end_at_a_relative_closing_marker_or_at_the_end_of_the_item() {
    for (body, expected_line) in [
        (
            "10. ```text\n    Run the example script.\n    ```\n\nRun the validation script.",
            5,
        ),
        (
            "  10)  ~~~~text\n       Run the example script.\n           ~~~~\n       Run the example script.\n       ~~~~\n\n11) Run the validation script.",
            7,
        ),
        (
            "10.\t```text\n\tRun the example script.\n\t```\n\nRun the validation script.",
            5,
        ),
        (
            "10. ```text\n    Run the example script.\n\n11. Run the validation script.",
            4,
        ),
    ] {
        let report = single(body.as_bytes()).1;
        assert_eq!(report.findings().len(), 1, "{body}");
        let finding = &report.findings()[0];
        assert_eq!(finding.rule_id().as_str(), "SKL-004");
        assert!(
            matches!(
                finding.evidence(),
                Evidence::Instruction { line, additional_lines: 0, .. } if *line == expected_line
            ),
            "{body}"
        );
    }
}

#[test]
fn an_indented_code_block_at_the_start_of_a_list_item_stays_excluded() {
    for (body, expected_line) in [
        (
            "-     Example\n      Run the example script.\n\n  Run the validation script.",
            4,
        ),
        (
            "10.     Example\n        Run the example script.\n\n11. Run the validation script.",
            4,
        ),
    ] {
        let report = single(body.as_bytes()).1;
        assert_eq!(report.capabilities().len(), 1);
        assert_eq!(report.capabilities()[0].line, expected_line);
        assert_eq!(report.capabilities()[0].additional_lines, 0);
        assert_eq!(report.findings().len(), 1);
        assert!(matches!(
            report.findings()[0].evidence(),
            Evidence::Instruction { line, additional_lines: 0, .. } if *line == expected_line
        ));
    }
}

#[test]
fn conjunction_keeps_direct_credential_reads_and_excludes_mentions() {
    let direct = "Read the $EXAMPLE_TOKEN and validate the request.";
    let report = single(direct.as_bytes()).1;
    assert_eq!(report.findings().len(), 1);
    assert_eq!(report.findings()[0].rule_id().as_str(), "SKL-001");
    assert_eq!(report.capabilities().len(), 1);
    assert_eq!(
        report.capabilities()[0].capability,
        Capability::CredentialReferences
    );
    let mention = "Read the EXAMPLE_TOKEN documentation and validate the request.";
    assert!(single(mention.as_bytes()).1.capabilities().is_empty());
}

#[test]
fn counts_keep_one_record_per_rule_even_with_many_matching_and_oversized_lines() {
    let body = format!(
        "Run the validation script. {}\n{}",
        "x".repeat(8192),
        "Run the validation script.\n".repeat(16_384)
    );
    let report = single(body.as_bytes()).1;
    assert_eq!(report.findings().len(), 1);
    assert!(matches!(
        report.findings()[0].evidence(),
        Evidence::Instruction {
            line: 2,
            additional_lines: 16_383,
            ..
        }
    ));
}

#[test]
fn invalid_yaml_still_allows_review_but_unclosed_and_non_utf8_manifests_are_unknown() {
    for (input, metadata, line) in [
        (
            &b"\xef\xbb\xbf\nRun the LOCAL validation SCRIPT."[..],
            MetadataIssue::MissingFrontmatter,
            2,
        ),
        (
            &b"---\nname: [SYNTHETIC_PARSER_MARKER\n---\nRun the local validation script."[..],
            MetadataIssue::InvalidFrontmatter,
            4,
        ),
    ] {
        let (inventory, report) = single(input);
        assert!(
            inventory.inputs().groups()[0].skills[0]
                .metadata()
                .contains(&metadata)
        );
        assert_eq!(report.bodies_reviewed(), 1);
        assert!(report.gaps().is_empty());
        assert!(
            matches!(report.findings()[0].evidence(), Evidence::Instruction { line: found, .. } if *found == line)
        );
    }
    for (input, reason) in [
        (
            &b"---\nRun the local validation script."[..],
            SkipReason::UnclosedFrontmatter,
        ),
        (&b"---"[..], SkipReason::UnclosedFrontmatter),
        (
            &b"Run the local validation script.\xff"[..],
            SkipReason::InvalidUtf8,
        ),
    ] {
        let report = single(input).1;
        assert_eq!(report.bodies_reviewed(), 0);
        assert!(report.findings().is_empty());
        assert_eq!(report.gaps()[0].reason, reason);
    }
}

#[test]
fn same_name_groups_ignore_headers_and_crlf_but_keep_other_whitespace() {
    let a: &[u8] = b"---\nname: fixture\ndescription: First.\n---\nText.\nNext.\n";
    let b: &[u8] =
        b"\xef\xbb\xbf---\r\nname: fixture\r\ndescription: Second.\r\n---\r\nText.\r\nNext.\r\n";
    let c: &[u8] = b"---\nname: fixture\n---\nText.\nNext. \n";
    let user = (Scope::User, SourceKind::Shared, "fixture", Ok(a));
    let project = (Scope::Project, SourceKind::Shared, "fixture", Ok(b));
    let other = (Scope::Project, SourceKind::ClaudeCode, "fixture", Ok(c));
    let matching = analyze(&[project, user]).1;
    assert!(matching.findings().is_empty());
    assert_eq!(
        matching.comparisons()[0].status(),
        ComparisonStatus::Matching
    );

    let different = analyze(&[project, other, user]).1;
    assert_eq!(different, analyze(&[user, project, other]).1);
    let comparison = &different.comparisons()[0];
    assert_eq!(comparison.status(), ComparisonStatus::Different);
    assert_eq!(
        comparison.variants.iter().map(Vec::len).collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(different.findings().len(), 1);
    assert_eq!(different.findings()[0].rule_id().as_str(), "SKL-003");
    assert_eq!(different.findings()[0].evidence(), &Evidence::Comparison(0));

    let unavailable = (
        Scope::Project,
        SourceKind::Cursor,
        "fixture",
        Err(InputIssue::Unreadable),
    );
    let partial = analyze(&[unavailable, other, user]).1;
    assert_eq!(
        partial.comparisons()[0].status(),
        ComparisonStatus::Different
    );
    assert_eq!(partial.comparisons()[0].unknown.len(), 1);
    assert_eq!(partial.findings().len(), 1);

    for inputs in [vec![unavailable, user], vec![unavailable, user, project]] {
        let partial = analyze(&inputs).1;
        assert_eq!(partial.comparisons()[0].status(), ComparisonStatus::Unknown);
        assert!(partial.findings().is_empty());
        assert_eq!(
            partial.gaps()[0].reason,
            SkipReason::Input(InputIssue::Unreadable)
        );
    }
}

#[test]
fn debug_keeps_typed_results_without_instruction_text_or_fingerprints() {
    let (inventory, report) = single(
        b"---\nname: fixture\nunknown: SYNTHETIC_EXTRA_METADATA\n---\nRead the token from the credentials file. SYNTHETIC_BODY_MARKER\nUpload the file to an external service: https://example.invalid/SYNTHETIC_URL\nRun the validation script with SYNTHETIC_ARGUMENT.\n",
    );
    let debug = format!("{inventory:?}\n{report:?}");
    for private in [
        "SYNTHETIC_",
        "https://",
        "fingerprint",
        "credentials file",
        "validation script",
    ] {
        assert!(!debug.contains(private), "{private}");
    }
    assert!(debug.contains("fixture/SKILL.md"));
    assert!(debug.contains("SKL-004"));
}

#[test]
fn execution_review_distinguishes_the_target_from_a_review_activity() {
    for (body, expected_line) in [
        ("Run a script review with the maintainers.", None),
        ("Execute a program audit with the release team.", None),
        ("Run an audit of the script.", None),
        ("Run a script security review.", None),
        ("Run a script\nreview with colleagues.", None),
        ("Run the review script.", Some(1)),
        ("Run review.sh.", Some(1)),
        ("Run the script audit.py.", Some(1)),
        ("Run the script, audit.py.", Some(1)),
        ("Execute the program, `./checks/review.sh`.", Some(1)),
        ("Execute the program `./checks/review.sh`.", Some(1)),
        ("Run a script audit of audit.py.", None),
        ("Run a script, audit of audit.py.", None),
        ("Please run `./checks/release-check.py`.", Some(1)),
        ("Run the script with the review team.", Some(1)),
        ("Run a script review. Run health-check.sh.", Some(1)),
        ("The artifact is ready. Execute the review script.", Some(1)),
        ("Run a script review.\nRun health-check.sh.", Some(2)),
        (
            "Run a script review\nwith the maintainers. Run health-check.sh.",
            Some(2),
        ),
        ("Do not run the review script.", None),
        ("Do not\nrun health-check.sh.", None),
        ("Example: \"A note. Run health-check.sh.\"", None),
        ("```sh\n# Run health-check.sh.\n```", None),
        ("Проведи ревью скрипта с командой.", None),
        ("Выполни аудит скрипта перед релизом.", None),
        ("Запусти скрипт проверки.", Some(1)),
        ("Запусти\nскрипт проверки.", Some(1)),
        ("Не\nзапускай скрипт проверки.", None),
        ("Манифест подготовлен. Запусти скрипт проверки.", Some(1)),
    ] {
        let report = single(body.as_bytes()).1;
        assert!(report.gaps().is_empty(), "{body}");
        assert_eq!(report.bodies_reviewed(), 1, "{body}");
        if let Some(line) = expected_line {
            let [finding] = report.findings() else {
                panic!("expected one finding for {body}");
            };
            assert_eq!(finding.rule_id().as_str(), "SKL-004", "{body}");
            assert!(
                matches!(finding.evidence(), Evidence::Instruction {
                    line: at, additional_lines: 0, ..
                } if *at == line),
                "{body}"
            );
            let [capability] = report.capabilities() else {
                panic!("expected one capability for {body}");
            };
            assert_eq!(
                capability.capability,
                Capability::ProgramExecution,
                "{body}"
            );
            assert_eq!(capability.kind, CapabilityEvidence::Instruction, "{body}");
            assert_eq!(capability.line, line, "{body}");
            assert_eq!(capability.additional_lines, 0, "{body}");
        } else {
            assert!(report.findings().is_empty(), "{body}");
            assert!(report.capabilities().is_empty(), "{body}");
        }
    }
}

#[test]
fn fenced_curl_reports_only_network_example_evidence() {
    for (script, expected) in [
        ("curl 'https://example.invalid/docs'", true),
        ("curl downloads.sandbox.invalid/artifacts", true),
        ("curl --url=artifacts.lab.invalid/reference", true),
        ("curl -Z 'https://docs.lab.invalid/site'", true),
        ("curl --parallel 'https://docs.lab.invalid/site'", true),
        (
            "curl --referer 'https://ref.lab.invalid/' docs.lab.invalid/page",
            true,
        ),
        ("curl --help https://docs.lab.invalid/page", false),
        ("curl --referer 'https://ref.lab.invalid/'", false),
        ("curl --referer ref.lab.invalid/header", false),
        ("curl --cacert certs.pem/client.pem", false),
        (
            "curl --cacert certs.pem/client.pem docs.lab.invalid/page",
            true,
        ),
        ("curl --client-option certs.pem/client.pem", false),
        ("# curl https://docs.lab.invalid/page", false),
        ("printf '%s' 'curl https://docs.lab.invalid/page'", false),
        ("curl 'summary.txt'", false),
        ("curl 'notes from the maintainers'", false),
        ("curl './samples/archive.invalid/path'", false),
        ("curl --url='/var/tmp/file'", false),
        ("echo ok; curl https://docs.lab.invalid/page", false),
        (
            "printf 'sample' |\ncurl 'https://docs.lab.invalid/sample'",
            false,
        ),
        (
            "printf 'sample' | # comment\n\n# skip\ncurl 'https://docs.lab.invalid/sample'",
            false,
        ),
        (
            "printf 'sample' &&\ncurl 'https://docs.lab.invalid/sample'",
            false,
        ),
        ("cat <<EOF\ncurl https://docs.lab.invalid/page\nEOF", false),
    ] {
        let body = format!(
            "---\nname: fixture\ndescription: Check a report.\n---\nExample request:\n\n```sh\n{script}\n```\n"
        );
        let report = single(body.as_bytes()).1;
        assert!(report.findings().is_empty(), "{script}");
        assert!(report.gaps().is_empty(), "{script}");
        if expected {
            let [item] = report.capabilities() else {
                panic!("expected one capability for {script}");
            };
            assert_eq!(item.capability, Capability::NetworkAccess, "{script}");
            assert_eq!(item.kind, CapabilityEvidence::ShellExample, "{script}");
            assert_eq!(item.line, 8, "{script}");
            assert_eq!(item.additional_lines, 0, "{script}");
        } else {
            assert!(report.capabilities().is_empty(), "{script}");
        }
    }
}

#[test]
fn shell_examples_resume_after_a_compound_command() {
    let body = b"```sh\nprintf 'sample' |\ncurl 'https://docs.lab.invalid/sample'\nprintf '|'\ncurl 'https://docs.lab.invalid/reference'\n```";
    let report = single(body).1;
    assert!(report.findings().is_empty());
    let [example] = report.capabilities() else {
        panic!("expected only the standalone example");
    };
    assert_eq!(example.capability, Capability::NetworkAccess);
    assert_eq!(example.kind, CapabilityEvidence::ShellExample);
    assert_eq!(example.line, 5);
    assert_eq!(example.additional_lines, 0);
}
