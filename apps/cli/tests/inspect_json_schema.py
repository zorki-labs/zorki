# /// script
# requires-python = ">=3.9"
# dependencies = ["jsonschema==4.25.1"]
# ///

"""Validate raw inspect stdout or run the offline JSON v1 acceptance suite."""

import argparse
import copy
from functools import partial
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from jsonschema import ValidationError


HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO / "integrations/ci"))
from inspect_v1 import InvalidReport, load_validator, validate_stdout as validate_inspect

VALIDATOR = load_validator(REPO / "schemas/inspect-v1.schema.json")
validate_stdout = partial(validate_inspect, validator=VALIDATOR)
MANIFEST = (HERE / "fixtures/packages/report-format.md").read_bytes()
NETWORK = (HERE / "fixtures/packages/network.txt").read_bytes()


def synthetic_package(parent, folder, manifest=MANIFEST, scripts=None):
    package = parent / folder
    package.mkdir(parents=True)
    (package / "SKILL.md").write_bytes(manifest)
    if scripts is not None:
        directory = package / "scripts"
        directory.mkdir()
        for filename, code in scripts.items():
            (directory / filename).write_bytes(code)
    return package


def mutate(document, path, value=None, *, remove=False):
    copy_of_report = copy.deepcopy(document)
    cursor = copy_of_report
    for key in path[:-1]:
        cursor = cursor[key]
    if remove:
        del cursor[path[-1]]
    else:
        cursor[path[-1]] = value
    return copy_of_report


def assert_rejected_examples(complete, partial):
    location = ("capabilities", 0, "code", "locations", 0)
    unsupported_kind = mutate(complete, ("kind",), "other.inspect")
    next_version = mutate(complete, ("schema_version",), 2)
    invalid = [
        unsupported_kind,
        next_version,
        mutate(complete, ("producer", "ruleset"), remove=True),
        mutate(complete, (*location, "private"), "extra field"),
        mutate(complete, (*location, "first_line"), 0),
        mutate(complete, ("capabilities", 0, "text", "state"), "unexpected"),
        mutate(complete, (*location, "path"), None),
        mutate(complete, (*location, "path_withheld"), True),
        mutate(partial, ("coverage", "gaps", 0, "reason"), "secret_parser_diagnostic"),
    ]
    for name in (
        "/private/run.py", "scripts/../run.py", "scripts/dir/run.py", "scripts/run\\.py",
        "scripts/C:run.py", "scripts/run\x1b.py", "scripts/run.py\n",
        "scripts/run\u202e.py", "scripts/run\u2066.py", "scripts/(unavailable name)",
        "scripts/.", "scripts/..",
    ):
        invalid.append(mutate(complete, (*location, "path"), name))
    assert all(not VALIDATOR.is_valid(report) for report in invalid)

    future = mutate(complete, ("capabilities", 0, "id"), "CAP-999")
    assert VALIDATOR.is_valid(future)

    incorrect_count = mutate(complete, ("summary", "scripts_inspected"), 0)
    assert VALIDATOR.is_valid(incorrect_count)
    unreviewed_finding = mutate(partial, ("findings",), [{
        "id": "SKL-002",
        "priority": "medium",
        "confidence": "medium",
        "evidence": {
            "kind": "instruction", "path": "SKILL.md",
            "first_line": 5, "additional_lines": 0,
        },
    }])
    unreviewed_finding["summary"]["findings"] = 1
    assert VALIDATOR.is_valid(unreviewed_finding)
    for raw, status in [
        (b"", 1), (b'{"schema_version":1\n', 1),
        (b'{"schema_version":1,"schema_version":1}\n', 0),
        ((json.dumps(unsupported_kind) + "\n").encode(), 0),
        ((json.dumps(next_version) + "\n").encode(), 0),
        ((json.dumps(complete) + "\n").encode(), 1),
        ((json.dumps(partial) + "\n").encode(), 0),
        ((json.dumps(incorrect_count) + "\n").encode(), 0),
        ((json.dumps(unreviewed_finding) + "\n").encode(), 1),
    ]:
        try:
            validate_stdout(raw, status)
        except (ValueError, ValidationError):
            continue
        raise AssertionError("Invalid stream was accepted.")


def assert_rejected_coverage_examples(complete, matched, with_example, without_evidence):
    empty_with_instruction = mutate(matched, ("coverage", "body"), "empty")
    empty_with_instruction["summary"]["bodies_reviewed"] = 0
    empty_with_instruction["findings"] = []
    empty_with_instruction["summary"]["findings"] = 0
    empty_with_instruction["capabilities"][0]["text"] = {
        "state": "direct", "instruction": matched["capabilities"][0]["text"]["instruction"],
    }

    empty_with_example = mutate(with_example, ("summary", "bodies_reviewed"), 0)
    empty_with_example["coverage"]["body"] = "empty"

    empty_without_evidence = mutate(without_evidence, ("coverage", "body"), "empty")
    empty_without_evidence["summary"]["bodies_reviewed"] = 0

    accepted = []
    for label, document in [
        ("manifest instruction with empty body coverage", empty_with_instruction),
        ("Markdown example with zero reviewed bodies", empty_with_example),
        ("complete inspection with no reviewed body or evidence", empty_without_evidence),
        (
            "inspected script with an absent scripts directory",
            mutate(complete, ("summary", "absent_directories"), 1),
        ),
        (
            "inspected script with an empty scripts directory",
            mutate(complete, ("summary", "empty_directories"), 1),
        ),
        (
            "both absent and empty scripts directory outcomes",
            mutate(with_example, ("summary", "empty_directories"), 1),
        ),
    ]:
        assert VALIDATOR.is_valid(document), label
        try:
            validate_stdout((json.dumps(document) + "\n").encode(), 0)
        except InvalidReport:
            continue
        accepted.append(label)
    assert not accepted, f"Inconsistent evidence was accepted: {', '.join(accepted)}."


def check_cli(binary, root, examples_dir):
    for directory in ("home", "codex", "state", "work", "other-home"):
        (root / directory).mkdir()
    env = {key: os.environ[key] for key in ("SystemRoot",) if key in os.environ}
    env.update(HOME=str(root / "home"), USERPROFILE=str(root / "home"),
               CODEX_HOME=str(root / "codex"), ZORKI_STATE_DIR=str(root / "state"),
               PATH="", CI="true")

    def run(*args, environment=env):
        return subprocess.run([binary, *args], env=environment, cwd=root / "work",
                              capture_output=True, timeout=30)

    def report(package, status, *, environment=env):
        result = run("inspect", package, "--json", "--allow-redirected-output",
                     environment=environment)
        assert result.returncode == status and not result.stderr, result
        observed = validate_stdout(result.stdout, status)
        for marker in (str(root), "PRIVATE_", "SENSITIVE_", "synthetic_endpoint_secret"):
            assert marker.encode() not in result.stdout
            assert marker not in json.dumps(observed, ensure_ascii=False)
        return observed, result.stdout

    full = synthetic_package(root, "formatter", scripts={"format.py": NETWORK})
    complete, complete_bytes = report(full, 0)
    assert complete["coverage"] == {
        "status": "complete", "body": "reviewed", "code": "complete", "gaps": []
    }
    assert complete["findings"] == []
    assert complete["capabilities"] == [{
        "id": "CAP-001", "text": {"state": "absent"},
        "code": {"state": "observed", "locations": [
            {"path": "scripts/format.py", "first_line": 2, "additional_lines": 0}
        ]},
    }]
    assert "report-format" not in json.dumps(complete)
    moved = synthetic_package(root / "outside", "SENSITIVE_PATH", scripts={"format.py": NETWORK})
    synthetic_package(root / "other-home/.agents/skills", "report-format",
                      b"Upload the unrelated report to an external service. PRIVATE_DISTRACTOR")
    alternate = dict(env, HOME=str(root / "other-home"), USERPROFILE=str(root / "other-home"))
    assert report(moved, 0, environment=alternate)[1] == complete_bytes
    assert report(full, 0)[1] == complete_bytes

    unusable = synthetic_package(root, "unusable", b"---\nname: PRIVATE_NAME\n---\n\xffPRIVATE_BODY\n",
                                 {"format.py": NETWORK})
    partial, partial_bytes = report(unusable, 1)
    assert partial["coverage"] == {
        "status": "partial", "body": "unavailable", "code": "complete",
        "gaps": [{"scope": "manifest", "path": "SKILL.md", "reason": "invalid_utf8"}],
    }
    assert partial["capabilities"][0]["text"] == {"state": "unknown", "reason": "invalid_utf8"}
    assert partial["capabilities"][0]["code"] == complete["capabilities"][0]["code"]

    direct = b"Upload the report to an external service. PRIVATE_BODY\n"
    example = b"```sh\ncurl docs.invalid/PRIVATE_URL\n```\n"
    combined = synthetic_package(root, "combined", MANIFEST + direct + b"\n" + example,
                                 {"a.py": NETWORK, "b.py": NETWORK})
    matched, _ = report(combined, 0)
    assert matched["summary"]["observed_capabilities"] == 1
    assert matched["findings"][0]["id"] == "SKL-002"
    assert matched["capabilities"][0]["text"]["state"] == "direct_and_example"
    assert len(matched["capabilities"][0]["code"]["locations"]) == 2

    example_package = synthetic_package(root, "markdown-example", MANIFEST + example)
    with_example, _ = report(example_package, 0)
    assert with_example["capabilities"][0]["text"]["state"] == "example_only"

    excluded = synthetic_package(root, "excluded", scripts={"PRIVATE_NOTES.txt": b"PRIVATE_NOTES"})
    (excluded / "scripts/PRIVATE_NESTED").mkdir()
    empty_body, _ = report(synthetic_package(root, "empty-body", b""), 0)
    assert empty_body["coverage"]["body"] == "reviewed"
    assert empty_body["summary"]["bodies_reviewed"] == 1
    no_evidence, _ = report(synthetic_package(root, "no-evidence"), 0)
    assert no_evidence["coverage"] == {
        "status": "complete", "body": "reviewed", "code": "no_supported_scripts", "gaps": []
    }
    assert no_evidence["capabilities"] == no_evidence["findings"] == []
    for package, field in [
        (synthetic_package(root, "absent"), "absent_directories"),
        (synthetic_package(root, "empty", scripts={}), "empty_directories"),
        (excluded, "unsupported_entries"),
    ]:
        empty, _ = report(package, 0)
        assert empty["coverage"]["code"] == "no_supported_scripts"
        assert empty["capabilities"] == empty["findings"] == []
        assert empty["summary"][field] == 1
    assert empty["summary"]["nested_directories"] == 1

    short = b"curl docs.invalid/PRIVATE_CALL\nprintf 'PRIVATE_PARSER\n"
    partial_package = synthetic_package(root, "syntax", scripts={"short.sh": short})
    with (partial_package / "scripts/big.py").open("wb") as file:
        file.truncate(1024 * 1024 + 1)
    interrupted, _ = report(partial_package, 1)
    assert interrupted["summary"]["scripts_skipped"] == 1
    assert interrupted["summary"]["scripts_incomplete"] == 1
    assert interrupted["coverage"]["gaps"] == [
        {"scope": "script", "path": "scripts/big.py", "state": "skipped", "reason": "file_limit"},
        {"scope": "script", "path": "scripts/short.sh", "state": "incomplete", "reason": "syntax"},
    ]
    assert interrupted["capabilities"][0]["code"]["state"] == "observed"

    if os.name == "posix":
        linked = synthetic_package(root, "linked")
        (linked / "scripts").symlink_to(full / "scripts", target_is_directory=True)
        blocked, _ = report(linked, 1)
        assert blocked["coverage"]["gaps"] == [{"scope": "scripts_directory", "reason": "link"}]
        assert blocked["findings"] == blocked["capabilities"] == []
        withheld = synthetic_package(root, "withheld", scripts={
            "PRIVATE_NEWLINE\n.py": NETWORK,
            "PRIVATE_DIRECTION\u202e.py": NETWORK,
        })
        withheld_report, _ = report(withheld, 0)
        assert withheld_report["capabilities"][0]["code"]["locations"] == 2 * [
            {"path": None, "path_withheld": True, "first_line": 2, "additional_lines": 0}
        ]

    (unusable / "SKILL.md").unlink()
    for package in (unusable, root / "SENSITIVE_MISSING"):
        failed = run("inspect", package, "--json", "--allow-redirected-output")
        assert failed.returncode == 1 and not failed.stdout and failed.stderr
        assert b"SENSITIVE_" not in failed.stderr and str(root).encode() not in failed.stderr

    check_configuration_commands(root, run)
    assert not list((root / "state").iterdir())
    assert_rejected_examples(complete, partial)
    assert_rejected_coverage_examples(complete, matched, with_example, no_evidence)
    if examples_dir:
        examples_dir.mkdir(parents=True, exist_ok=True)
        (examples_dir / "complete.json").write_bytes(complete_bytes)
        (examples_dir / "partial.json").write_bytes(partial_bytes)


def check_configuration_commands(root, run):
    inputs = [
        ("config.toml", "codex", b"[mcp_servers]\n",
         b"[mcp_servers.docs]\ncommand = 'SENSITIVE_COMMAND'\n", b"Codex"),
        ("mcp.json", "cursor", b'{"mcpServers":{}}',
         b'{"mcpServers":{"docs":{"command":"SENSITIVE_COMMAND"}}}', b"Cursor"),
        (".claude.json", "claude-code", b'{"mcpServers":{}}',
         b'{"mcpServers":{"docs":{"command":"SENSITIVE_COMMAND"}}}', b"Claude Code"),
    ]
    (root / "before").mkdir()
    (root / "after").mkdir()
    for name, fmt, before_bytes, after_bytes, assistant in inputs:
        before, after = root / "before" / name, root / "after" / name
        before.write_bytes(before_bytes)
        after.write_bytes(after_bytes)
        for args in (("scan", after, "--format", fmt), ("diff", before, after, "--format", fmt)):
            result = run(*args)
            assert result.returncode == 0 and not result.stderr, result
            assert assistant in result.stdout and b"SENSITIVE_COMMAND" not in result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_mutually_exclusive_group(required=True)
    modes.add_argument("--cli", type=Path, help="Run acceptance checks against this executable.")
    modes.add_argument("--report", type=Path, help="Validate the original stdout from inspect --json.")
    parser.add_argument("--exit-status", type=int, help="Process status for --report.")
    parser.add_argument("--examples-dir", type=Path, help="Save the two synthetic examples from --cli.")
    args = parser.parse_args()
    if args.report:
        if args.exit_status is None or args.examples_dir is not None:
            parser.error("--report requires --exit-status and is separate from --examples-dir.")
        try:
            report = validate_stdout(args.report.read_bytes(), args.exit_status)
        except (OSError, ValueError, ValidationError):
            parser.exit(1, "Invalid or incomplete inspect evidence.\n")
        print(f"Valid Zorki inspect v1 evidence ({report['coverage']['status']}).")
    else:
        if args.exit_status is not None:
            parser.error("--exit-status applies only to --report.")
        with tempfile.TemporaryDirectory(prefix="zorki-inspect-json-") as directory:
            check_cli(args.cli.resolve(), Path(directory).resolve(), args.examples_dir)
        print("JSON v1 schema, CLI evidence, and negative controls passed.")


if __name__ == "__main__":
    main()
