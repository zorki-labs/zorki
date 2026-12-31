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


def consistent_paths(gaps, capabilities, inspected):
    """Check open paths. Withheld labels cannot identify the same file twice."""
    listed = [gap["path"] for gap in gaps if gap["scope"] in ("script", "package") and gap.get("path")]
    unread = {gap["path"] for gap in gaps if gap.get("path") and gap.get("state") != "incomplete"}
    analyzed = {gap["path"] for gap in gaps if gap.get("path") and gap.get("state") == "incomplete"}
    for item in capabilities:
        locations = item["code"].get("locations", ())
        paths = [location["path"] for location in locations if location["path"]]
        if len(set(paths)) != len(paths):
            return False
        analyzed.update(paths)
    return (
        len(set(listed)) == len(listed)
        and unread.isdisjoint(analyzed)
        and len(analyzed) <= inspected
    )


def is_observed(capability):
    """Ambiguous candidates are listed without counting as observations."""
    return (
        capability["text"]["state"] not in ("unknown", "absent")
        or capability["code"]["state"] == "observed"
    )


def check_semantics(report, exit_status):
    summary = report["summary"]
    coverage = report["coverage"]
    findings = report["findings"]
    capabilities = report["capabilities"]
    gaps = coverage["gaps"]
    unread_code = [gap for gap in gaps if gap.get("state") == "out_of_scope"]
    package_gaps = [gap for gap in gaps if gap["scope"] == "package"]
    unfinished_listings = sum(gap["state"] == "incomplete" for gap in package_gaps)
    script_gaps = [
        gap for gap in gaps if gap["scope"] == "script" and gap["state"] != "out_of_scope"
    ]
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
        for field in (
            "scripts_inspected", "scripts_skipped", "unsupported_entries",
            "unanalyzed_code", "nested_directories",
        )
    )
    checks = [
        (coverage["status"] == "partial") == (exit_status == 1),
        (coverage["status"] == "partial") == (len(gaps) > len(unread_code)),
        (coverage["status"] == "complete") == (not gaps),
        coverage["body"] != "empty",
        summary["bodies_reviewed"] == int(body_reviewed),
        coverage["body"] != "unavailable" or bool(manifest_reasons),
        summary["findings"] == len(findings),
        body_reviewed or not findings,
        summary["observed_capabilities"] == sum(map(is_observed, capabilities)),
        len({item["id"] for item in capabilities}) == len(capabilities),
        summary["scripts_incomplete"] <= inspected,
        summary["scripts_incomplete"] == sum(gap["state"] == "incomplete" for gap in script_gaps),
        summary["scripts_skipped"] == sum(gap["state"] == "skipped" for gap in script_gaps),
        summary["unavailable_inputs"] == directory_gaps,
        summary["unanalyzed_code"] == sum(gap["reason"] == "no_analyzer" for gap in unread_code),
        summary["nested_directories"] == sum(
            gap["reason"] == "nested_directory" for gap in unread_code
        ),
        summary["code_outside_scripts"] == len(package_gaps) - unfinished_listings,
        unfinished_listings <= 1,
        consistent_paths(gaps, capabilities, inspected),
        directory_outcomes <= 1,
        not directory_outcomes or not listed_entries,
        (code_coverage == "partial") == bool(
            script_gaps or directory_gaps or unfinished_listings
        ),
        (code_coverage == "limited") == bool(
            unread_code and not script_gaps and not directory_gaps and not unfinished_listings
        ),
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
            is_observed(item) or code["state"] == "ambiguous",
            code["state"] not in ("observed", "ambiguous") or (
                inspected > 0 and len(code["locations"]) <= inspected
            ),
            code["state"] != "absent" or code_coverage == "complete",
            code["state"] != "unknown" or code_coverage in ("limited", "partial"),
            code["state"] != "no_supported_scripts" or code_coverage == "no_supported_scripts",
        ))
    if not all(checks):
        raise InvalidReport("The document is inconsistent with its coverage or process status.")
