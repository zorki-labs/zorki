#!/usr/bin/env python3
"""Export and verify the tracked source for a release commit."""

import argparse
import gzip
import io
from itertools import chain
from pathlib import Path
import re
import subprocess
import tarfile
import tomllib
import zlib

from archive import MAX_BYTES, ROOT, check_project_license, read_regular
from assets import STABLE_VERSION, source_name


BUILD_INPUTS = {
    "Cargo.toml", "Cargo.lock", "LICENSE",
    "crates/zorki/Cargo.toml", "crates/zorki/src/main.rs",
    "crates/zorki-core/Cargo.toml", "crates/zorki-core/src/lib.rs",
    "examples/codex/before.toml", "examples/codex/after.toml",
    "crates/zorki/tests/fixtures/packages/report-format.md",
    "crates/zorki/tests/fixtures/packages/network.txt",
    "tools/distribution/archive.py", "tools/distribution/notices.py",
    "tools/distribution/pilot-readme.md",
}
LOCAL_ROOTS = {".agents", "AGENTS.md", "skills-lock.json", "target", "zorki-internal"}


def git(repository, *arguments, data=None):
    return subprocess.check_output(["git", "-C", repository, *arguments], input=data)


def commit_timestamp(repository, version, commit):
    if not STABLE_VERSION.fullmatch(version):
        raise ValueError("Use a stable Cargo version such as 0.1.0.")
    if not re.fullmatch(r"[0-9a-f]{40}", commit) or git(repository, "cat-file", "-t", commit) != b"commit\n":
        raise ValueError("Expected the full SHA of a source commit.")
    return int(git(repository, "show", "-s", "--format=%ct", commit))


def source_tree(repository, commit):
    tree = {}
    listing = git(repository, "ls-tree", "-r", "-t", "-z", "--full-tree", commit)
    for record in listing.split(b"\0")[:-1]:
        metadata, name = record.split(b"\t", 1)
        mode, kind, digest = metadata.split()
        name = name.decode("utf-8")
        if kind not in (b"blob", b"tree") or mode not in (b"040000", b"100644", b"100755"):
            raise ValueError("Release source must contain only regular tracked files and directories.")
        if name.split("/", 1)[0] in LOCAL_ROOTS:
            raise ValueError("Release source contains tracked local workspace files.")
        tree[name] = (0o40755 if kind == b"tree" else int(mode, 8), digest)
    if missing := sorted(BUILD_INPUTS - tree.keys()):
        raise ValueError(f"Release source lacks a required build input: {missing[0]}.")
    return tree


def check_version(contents, version):
    try:
        workspace = tomllib.loads(contents["Cargo.toml"].decode("utf-8"))["workspace"]
        if workspace["package"]["version"] != version:
            raise ValueError("The source workspace version does not match the release version.")
        locked = tomllib.loads(contents["Cargo.lock"].decode("utf-8"))["package"]
        for name in ("zorki", "zorki-core"):
            package = tomllib.loads(contents[f"crates/{name}/Cargo.toml"].decode("utf-8"))["package"]
            if package["name"] != name or package["version"] not in (version, {"workspace": True}):
                raise ValueError("The source crate does not match the release version.")
            if [entry["version"] for entry in locked if entry["name"] == name] != [version]:
                raise ValueError("The source lockfile does not match the release version.")
    except (KeyError, TypeError) as error:
        raise ValueError("Expected workspace, crate and lockfile version metadata.") from error


def check_tar(data, repository, version, commit, timestamp):
    tree = source_tree(repository, commit)
    root = f"zorki-{version}"
    contents = {}
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as archive:
        members = iter(archive)
        first = next(members, None)
        if first is None or first.name != root or not first.isdir() or archive.pax_headers.get("comment") != commit:
            raise ValueError("Source archive root or source commit does not match the candidate.")
        tree[""] = (0o40755, None)
        for member in chain((first,), members):
            name = "" if member is first else member.name.removeprefix(f"{root}/")
            expected = tree.pop(name, None)
            if expected is None or (member is not first and not member.name.startswith(f"{root}/")):
                raise ValueError("Source archive contains an unexpected or duplicate entry.")
            mode, digest = expected
            valid_kind = member.isdir() if mode == 0o40755 else member.isfile()
            if not valid_kind or member.mode != (mode & 0o777) or member.uid or member.gid or member.mtime != timestamp:
                raise ValueError("Source archive contains unexpected entry metadata.")
            if member.isfile():
                body = archive.extractfile(member).read()
                if git(repository, "hash-object", "--stdin", data=body).strip() != digest:
                    raise ValueError("Source archive contains bytes outside the candidate tree.")
                if name in BUILD_INPUTS:
                    contents[name] = body
        if tree:
            raise ValueError("Source archive is missing tracked entries from the candidate tree.")
    check_project_license(contents["LICENSE"])
    check_version(contents, version)


def export_source(repository, version, commit):
    timestamp = commit_timestamp(repository, version, commit)
    data = git(repository, "-c", "tar.umask=0022", "archive", "--format=tar", f"--prefix=zorki-{version}/", commit)
    if len(data) > MAX_BYTES:
        raise ValueError("Release source exceeds its size limit.")
    check_tar(data, repository, version, commit, timestamp)
    output = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=output, mtime=0) as compressed:
        compressed.write(data)
    return output.getvalue()


def verify_source(path, repository, version, commit):
    timestamp = commit_timestamp(repository, version, commit)
    if path.name != source_name(version):
        raise ValueError("Source archive filename does not match the release version.")
    compressed = read_regular(path)
    if compressed[:8] != b"\x1f\x8b\x08\x00\x00\x00\x00\x00":
        raise ValueError("Expected a source gzip stream with fixed metadata.")
    with gzip.GzipFile(fileobj=io.BytesIO(compressed)) as stream:
        data = stream.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise ValueError("Release source exceeds its size limit.")
    check_tar(data, repository, version, commit, timestamp)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True)
    parser.add_argument("--source-commit", required=True)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    try:
        verify_source(args.archive, ROOT, args.version, args.source_commit)
    except (OSError, EOFError, ValueError, subprocess.SubprocessError, tarfile.TarError, zlib.error) as error:
        parser.exit(1, f"zorki source: {error}\n")
    print(f"Verified {args.archive.name} against source commit {args.source_commit}.")
