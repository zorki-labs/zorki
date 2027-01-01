"""Verify that native packaging checks and stages the same build generation."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.dont_write_bytecode = True
from archive import ArchivePaths
import native


class NativeTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def test_release_stages_the_smoke_tested_generation(self):
        generation = self.root / "first"
        generation.mkdir()
        current = self.root / "current"
        current.symlink_to(generation, target_is_directory=True)
        paths = ArchivePaths(generation / "cli.tar.gz", generation / "cli.tar.gz.sha256", generation / "cli.cdx.json")
        for path in paths.files():
            path.write_text(path.name)
        stage = self.root / "assets"
        extract = self.root / "extracted"
        target = "aarch64-unknown-linux-gnu"

        def move_current(archive):
            self.assertEqual(archive, paths.archive)
            self.assertFalse(stage.exists())
            current.unlink()
            current.symlink_to(self.root / "new", target_is_directory=True)

        with (
            mock.patch.object(native, "native_target", return_value=target),
            mock.patch("native.subprocess.check_output", return_value=f"host: {target}\n"),
            mock.patch.object(native, "build", return_value=paths) as build,
            mock.patch.object(native, "smoke", side_effect=move_current),
            mock.patch.object(native, "verify", return_value=("0.1.0", "package")) as verify,
        ):
            outputs = native.package(target, stage=stage, extract=extract)
        build.assert_called_once_with(target, sbom=True)
        verify.assert_called_once_with(paths.archive, extract)
        self.assertEqual(outputs, {
            "archive": str(paths.archive), "cli": str(extract / "package/zorki"), "upload": "yes",
        })
        self.assertEqual({path.name: path.read_text() for path in stage.iterdir()},
                         {path.name: path.name for path in paths.files()})

    def test_macos_is_smoke_tested_without_public_staging(self):
        paths = ArchivePaths(self.root / "cli.tar.gz", self.root / "cli.tar.gz.sha256", None)
        target = "aarch64-apple-darwin"
        with (
            mock.patch.object(native, "native_target", return_value=target),
            mock.patch("native.subprocess.check_output", return_value=f"host: {target}\n"),
            mock.patch.object(native, "build", return_value=paths) as build,
            mock.patch.object(native, "smoke") as smoke,
        ):
            outputs = native.package(target, stage=self.root / "assets")
        build.assert_called_once_with(target, sbom=False)
        smoke.assert_called_once_with(paths.archive)
        self.assertEqual(outputs, {"archive": str(paths.archive), "upload": "no"})
        self.assertFalse((self.root / "assets").exists())

    def test_failed_or_unavailable_isolation_leaves_no_staging_or_extraction(self):
        target = "x86_64-unknown-linux-gnu"
        paths = ArchivePaths(self.root / "cli.tar.gz", self.root / "cli.tar.gz.sha256", self.root / "cli.cdx.json")
        for failure in (FileNotFoundError("unshare"), subprocess.CalledProcessError(1, ["sudo"])):
            with (
                self.subTest(failure=type(failure)),
                mock.patch.object(native, "native_target", return_value=target),
                mock.patch("native.subprocess.check_output", return_value=f"host: {target}\n"),
                mock.patch.object(native, "build", return_value=paths),
                mock.patch("native.platform.system", return_value="Linux"),
                mock.patch("native.subprocess.run", side_effect=failure) as run,
            ):
                with self.assertRaises(type(failure)):
                    native.package(target, stage=self.root / "assets", extract=self.root / "extracted")
            run.assert_called_once_with(
                ["sudo", "-n", "unshare", "--net", "--setgid", str(os.getgid()), "--setuid", str(os.getuid()),
                 "--", "/usr/bin/python3", native.ROOT / "tools/distribution/check.py", paths.archive],
                check=True,
            )
            self.assertEqual(list(self.root.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
