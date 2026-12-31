"""Describe the target-specific Cargo dependency inventory in CycloneDX."""

import argparse
import hashlib
import json
from pathlib import Path
import tempfile
from urllib.parse import quote
from urllib.request import urlopen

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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Cache the pinned CycloneDX 1.6 schemas.")
    parser.add_argument("--fetch-schemas", type=Path, required=True)
    args = parser.parse_args()
    try:
        fetch_schemas(args.fetch_schemas)
    except (OSError, ValueError) as error:
        parser.exit(1, f"zorki SBOM: {error}\n")
