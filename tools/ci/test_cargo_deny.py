"""Exercise the pinned tool installer with synthetic archives."""

import hashlib
import io
from pathlib import Path
import stat
import tarfile
import tempfile
import unittest
from unittest import mock

import cargo_deny


def archive_bytes(entry_type):
    data = b"synthetic executable"
    output = io.BytesIO()
    with tarfile.open(fileobj=output, mode="w:gz") as archive:
        member = tarfile.TarInfo(f"{cargo_deny.RELEASE}/cargo-deny")
        member.type = entry_type
        if member.isfile():
            member.size = len(data)
            archive.addfile(member, io.BytesIO(data))
        else:
            member.linkname = "untrusted file"
            archive.addfile(member)
    return output.getvalue(), data


class InstallerTests(unittest.TestCase):
    def test_installs_only_the_verified_executable(self):
        body, expected = archive_bytes(tarfile.REGTYPE)
        with (
            tempfile.TemporaryDirectory() as work,
            mock.patch.object(cargo_deny, "urlopen", return_value=io.BytesIO(body)),
            mock.patch.object(cargo_deny, "SHA256", hashlib.sha256(body).hexdigest()),
        ):
            destination = Path(work) / "cargo-deny"
            cargo_deny.install(destination)
            self.assertEqual(destination.read_bytes(), expected)
            self.assertEqual(stat.S_IMODE(destination.stat().st_mode), 0o755)

    def test_rejects_bad_hashes_and_link_members_before_writing(self):
        body, _ = archive_bytes(tarfile.SYMTYPE)
        for digest, message in (("0" * 64, "checksum"), (hashlib.sha256(body).hexdigest(), "invalid executable")):
            with (
                self.subTest(message=message),
                tempfile.TemporaryDirectory() as work,
                mock.patch.object(cargo_deny, "urlopen", return_value=io.BytesIO(body)),
                mock.patch.object(cargo_deny, "SHA256", digest),
            ):
                destination = Path(work) / "cargo-deny"
                with self.assertRaisesRegex(ValueError, message):
                    cargo_deny.install(destination)
                self.assertFalse(destination.exists())
