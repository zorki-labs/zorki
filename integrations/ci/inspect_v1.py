"""Validate the original Zorki inspect v1 evidence stream."""

import json

from jsonschema import Draft202012Validator
from referencing import Registry


def load_validator(schema_path):
    schema = json.loads(schema_path.read_bytes())
    Draft202012Validator.check_schema(schema)
    return Draft202012Validator(schema, registry=Registry())


class InvalidReport(ValueError):
    """The child process did not produce usable inspect evidence."""


def unique_object(items):
    result = dict(items)
    if len(result) != len(items):
        raise InvalidReport("The document has duplicate keys.")
    return result


def invalid_constant(_):
    raise InvalidReport("The stream contains a non-JSON number.")


def validate_stdout(raw, exit_status, *, validator):
    if exit_status not in (0, 1):
        raise InvalidReport("The process status does not represent an inspection.")
    if not raw.startswith(b"{") or not raw.endswith(b"}\n") or raw.count(b"\n") != 1:
        raise InvalidReport("Expected one compact UTF-8 object followed by LF.")
    report = json.loads(
        raw.decode("utf-8"), object_pairs_hook=unique_object, parse_constant=invalid_constant
    )
    validator.validate(report)
    check_semantics(report, exit_status)
    return report


def check_semantics(report, exit_status):
    summary = report["summary"]
    coverage = report["coverage"]
    findings = report["findings"]
    capabilities = report["capabilities"]
    gaps = coverage["gaps"]
    script_gaps = [gap for gap in gaps if gap["scope"] == "script"]
    directory_gaps = sum(gap["scope"] == "scripts_directory" for gap in gaps)
    manifest_reasons = {gap["reason"] for gap in gaps if gap["scope"] == "manifest"}
    code_coverage = coverage["code"]
    body_reviewed = coverage["body"] == "reviewed"
    inspected = summary["scripts_inspected"]
    directory_outcomes = sum(
        summary[field] for field in ("absent_directories", "empty_directories", "unavailable_inputs")
    )
    listed_entries = any(
        summary[field]
        for field in ("scripts_inspected", "scripts_skipped", "unsupported_entries", "nested_directories")
    )
    checks = [
        (coverage["status"] == "complete") == (exit_status == 0),
        coverage["body"] != "empty",
        summary["bodies_reviewed"] == int(body_reviewed),
        coverage["body"] != "unavailable" or bool(manifest_reasons),
        summary["findings"] == len(findings),
        body_reviewed or not findings,
        summary["observed_capabilities"] == len(capabilities),
        len({item["id"] for item in capabilities}) == len(capabilities),
        summary["scripts_incomplete"] <= inspected,
        summary["scripts_incomplete"] == sum(gap["state"] == "incomplete" for gap in script_gaps),
        summary["scripts_skipped"] == sum(gap["state"] == "skipped" for gap in script_gaps),
        summary["unavailable_inputs"] == directory_gaps,
        directory_outcomes <= 1,
        not directory_outcomes or not listed_entries,
        (code_coverage == "partial") == bool(script_gaps or directory_gaps),
        code_coverage != "complete" or inspected > 0,
        code_coverage != "no_supported_scripts" or inspected == 0,
    ]
    for item in capabilities:
        text = item["text"]
        code = item["code"]
        checks.extend((
            body_reviewed or text["state"] in ("unknown", "absent"),
            (text["state"] == "unknown") == bool(manifest_reasons),
            text["state"] != "unknown" or text["reason"] in manifest_reasons,
            text["state"] not in ("unknown", "absent") or code["state"] == "observed",
            code["state"] != "observed" or (
                inspected > 0 and len(code["locations"]) <= inspected
            ),
            code["state"] != "absent" or code_coverage == "complete",
            code["state"] != "unknown" or code_coverage == "partial",
            code["state"] != "no_supported_scripts" or code_coverage == "no_supported_scripts",
        ))
    if not all(checks):
        raise InvalidReport("The document is inconsistent with its coverage or process status.")
