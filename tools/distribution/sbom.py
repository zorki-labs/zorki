"""Describe the target-specific Cargo dependency inventory in CycloneDX."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
from urllib.parse import quote
from urllib.request import urlopen

from archive import read_regular, release_metadata
from assets import BINARY_TARGETS
from notices import release_dependencies


SCHEMA_REVISION = "55343ba19dee1785acf1ce9191540d5fd7b590db"  # CycloneDX 1.6
SCHEMA_DIGESTS = {
    "bom-1.6.schema.json": "3e92dddbc30cf7f6a02b80f0942b1a4cfd4fb1c26f1dfc4310afa9d613cafb93",
    "jsf-0.82.schema.json": "8bae002c25e723db7ee1f26afde680ae1a2b1a8f6b4b4b0fd65dc3becb090aae",
    "spdx.schema.json": "baa9d3bd1ed57b6751b0887edead6b5063ff53ff7429cf85d476c6c94af0166e",
}
SBOM_LIMIT = 1024 * 1024


def checked_schema(name, data):
    if hashlib.sha256(data).hexdigest() != SCHEMA_DIGESTS[name]:
        raise ValueError(f"Checksum mismatch for the pinned CycloneDX schema {name}.")
    return data


def read_schema(directory, name):
    with (directory / name).open("rb") as file:
        return checked_schema(name, file.read(SBOM_LIMIT + 1))


def fetch_schemas(directory):
    if directory.exists():
        for name in SCHEMA_DIGESTS:
            read_schema(directory, name)
        return

    base = f"https://raw.githubusercontent.com/CycloneDX/specification/{SCHEMA_REVISION}/schema"
    with tempfile.TemporaryDirectory(prefix=".cyclonedx-", dir=directory.parent) as temp:
        staged = Path(temp) / "schemas"
        staged.mkdir()
        for name in SCHEMA_DIGESTS:
            with urlopen(f"{base}/{name}", timeout=20) as response:
                data = checked_schema(name, response.read(SBOM_LIMIT + 1))
            (staged / name).write_bytes(data)
        staged.rename(directory)


def load_validator(directory):
    from jsonschema import Draft7Validator
    from referencing import Registry, Resource
    from referencing.jsonschema import DRAFT7

    schemas = {name: json.loads(read_schema(directory, name)) for name in SCHEMA_DIGESTS}
    registry = Registry().with_resources(
        (schema["$id"], Resource.from_contents(schema, default_specification=DRAFT7))
        for schema in schemas.values()
    )
    return Draft7Validator(schemas["bom-1.6.schema.json"], registry=registry)


def unique_members(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("The SBOM has duplicate JSON object keys.")
    return result


def invalid_number(_):
    raise ValueError("The SBOM contains a non-JSON number.")


def decode_sbom(data):
    return json.loads(data, object_pairs_hook=unique_members, parse_constant=invalid_number)


def artifact_metadata(version, target, digest):
    return {
        "component": {
            "type": "application",
            "name": "zorki",
            "version": version,
            "licenses": [{"expression": "Apache-2.0"}],
            "hashes": [{"alg": "SHA-256", "content": digest}],
        },
        "properties": [{"name": "zorki:rust-target", "value": target}],
    }


def component(package):
    result = {"type": "library", "name": package["name"], "version": package["version"]}
    if package.get("source") == "registry+https://github.com/rust-lang/crates.io-index":
        name = quote(package["name"], safe="")
        version = quote(package["version"], safe="")
        result["purl"] = f"pkg:cargo/{name}@{version}"
    if package.get("license"):
        result["licenses"] = [{"expression": package["license"]}]
    return result


def render_sbom(metadata, application, target, digest):
    dependencies = release_dependencies(metadata, application["id"], include_workspace=True)
    document = {
        "$schema": "https://cyclonedx.org/schema/bom-1.6.schema.json",
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "version": 1,
        "metadata": artifact_metadata(application["version"], target, digest),
        "components": [component(package) for package in dependencies],
    }
    return (json.dumps(document, indent=2) + "\n").encode("utf-8")


def inventory_identity(item):
    fields = ("type", "name", "version", "purl")
    if not isinstance(item, dict) or any(
        field in item and not isinstance(item[field], str) for field in fields
    ):
        raise ValueError("The SBOM contains an invalid component identity.")
    return tuple(item.get(field) for field in fields)


def verify_inventory(document, metadata, application, target):
    if not isinstance(document, dict) or not isinstance(document.get("components"), list):
        raise ValueError("The SBOM has no Cargo component inventory.")
    expected_target = {"name": "zorki:rust-target", "value": target}
    if document.get("metadata", {}).get("properties") != [expected_target]:
        raise ValueError("The SBOM does not describe the selected Rust target.")
    dependencies = release_dependencies(metadata, application["id"], include_workspace=True)
    expected = [inventory_identity(component(package)) for package in dependencies]
    core = [identity for identity in expected if identity[1] == "zorki-core"]
    if core != [("library", "zorki-core", application["version"], None)]:
        raise ValueError("The locked graph must include exactly one matching workspace core.")
    observed = [inventory_identity(item) for item in document["components"]]
    if len(set(expected)) != len(expected) or len(set(observed)) != len(observed):
        raise ValueError("The Cargo inventory contains duplicate or indistinguishable components.")
    if set(expected) != set(observed):
        raise ValueError("The SBOM inventory does not match the locked normal Cargo dependencies.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--fetch-schemas", type=Path)
    mode.add_argument("--verify-inventory", type=Path)
    parser.add_argument("--target", choices=BINARY_TARGETS, help="Linux Rust target for locked inventory verification.")
    args = parser.parse_args()
    try:
        if args.fetch_schemas is not None:
            fetch_schemas(args.fetch_schemas)
        else:
            if args.target is None:
                parser.error("--verify-inventory requires --target")
            metadata, application = release_metadata(args.target)
            verify_inventory(decode_sbom(read_regular(args.verify_inventory, SBOM_LIMIT)),
                             metadata, application, args.target)
            print(f"Verified the locked normal Cargo inventory for {args.target}.")
    except (OSError, ValueError, AttributeError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki SBOM: {error}\n")
