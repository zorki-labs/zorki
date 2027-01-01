"""Verify the target-filtered normal Cargo inventory before staging."""

import json
import sys
import unittest

sys.dont_write_bytecode = True
from assets import BINARY_TARGETS
from sbom import render_sbom, verify_inventory


ARM, INTEL = BINARY_TARGETS
VERSION = "12.3.4"


def graph(target):
    def package(name, version, workspace=False):
        source = None if workspace else "registry+https://github.com/rust-lang/crates.io-index"
        return {"id": name, "name": name, "version": version, "source": source}

    def dependency(name, kind=None):
        return {"pkg": name, "dep_kinds": [{"kind": kind}]}

    app = package("zorki", VERSION, workspace=True)
    packages = [app, package("zorki-core", VERSION, workspace=True)]
    packages += [package(name, "1.2.3") for name in ("direct", "transitive", "intel", "build", "dev")]
    dependencies = {
        "zorki": [dependency("zorki-core"), dependency("direct"), dependency("build", "build"), dependency("dev", "dev")],
        "direct": [dependency("transitive")],
    }
    if target == INTEL:
        dependencies["zorki"].append(dependency("intel"))
    nodes = [{"id": package["id"], "deps": dependencies.get(package["id"], [])} for package in packages]
    return {"packages": packages, "workspace_members": ["zorki", "zorki-core"], "resolve": {"nodes": nodes}}, app


class InventoryTests(unittest.TestCase):
    def test_inventory_includes_only_target_filtered_normal_dependencies(self):
        for target in BINARY_TARGETS:
            with self.subTest(target=target):
                metadata, app = graph(target)
                document = json.loads(render_sbom(metadata, app, target, "0" * 64))
                expected = {
                    ("zorki-core", VERSION, None),
                    ("direct", "1.2.3", "pkg:cargo/direct@1.2.3"),
                    ("transitive", "1.2.3", "pkg:cargo/transitive@1.2.3"),
                }
                if target == INTEL:
                    expected.add(("intel", "1.2.3", "pkg:cargo/intel@1.2.3"))
                self.assertEqual(
                    {(component["name"], component["version"], component.get("purl"))
                     for component in document["components"]}, expected,
                )
                verify_inventory(document, metadata, app, target)

    def test_rejects_missing_extra_duplicate_and_changed_components(self):
        metadata, app = graph(ARM)
        document = json.loads(render_sbom(metadata, app, ARM, "0" * 64))
        first, *rest = document["components"]
        for components in (
            rest, [first, *rest, {"type": "library", "name": "dev", "version": "1.2.3"}],
            [first, first, *rest], [{**first, "version": "1.2.4"}, *rest],
            [{**first, "purl": "pkg:cargo/wrong@1.2.3"}, *rest],
        ):
            with self.subTest(components=components), self.assertRaisesRegex(ValueError, "inventory"):
                verify_inventory({**document, "components": components}, metadata, app, ARM)
        with self.assertRaisesRegex(ValueError, "selected Rust target"):
            verify_inventory(document, *graph(INTEL), INTEL)


if __name__ == "__main__":
    unittest.main()
