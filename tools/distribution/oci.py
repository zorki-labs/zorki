#!/usr/bin/env python3
"""Build and verify a local multi-platform OCI image from Zorki release archives."""

import argparse
from contextlib import suppress
import csv
import hashlib
import io
import json
import math
import os
from pathlib import Path
import re
import shutil
import stat
import statistics
import subprocess
import sys
import tempfile
import time
import uuid

sys.dont_write_bytecode = True
from archive import PROJECT_LICENSE, RUST_COPYRIGHT, THIRD_PARTY_LICENSES, package_name, read_regular, verify
from assets import SHA256, require_digest
from github import FULL_SHA


RECIPE = Path(__file__).with_name("oci.Dockerfile")
TARGETS = {"amd64": "x86_64-unknown-linux-gnu", "arm64": "aarch64-unknown-linux-gnu"}
NOTICES = (PROJECT_LICENSE, THIRD_PARTY_LICENSES, RUST_COPYRIGHT)
USER = "65532:65532"
JOB = b"""set -eu
test "$(id -u)" = 65532
test "$(id -g)" = 65532
test "$(pwd)" = /workspace
printf '%s\n' zorki | grep -qx zorki
test -r /usr/local/share/doc/libgcc-s1/copyright
for tool in python python3 uv cargo rustc gcc cc make; do
    if command -v "$tool" >/dev/null 2>&1; then exit 90; fi
done
exec zorki check . --ci
"""


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique_members(pairs):
    members = dict(pairs)
    require(len(members) == len(pairs), "Repeated field in the OCI input manifest.")
    return members


def reviewed_archives(path, manifest_sha256, version, source_commit):
    require(FULL_SHA.fullmatch(source_commit), "Enter the full reviewed source commit SHA.")
    data = read_regular(path, 4096)
    require_digest("OCI input manifest", hashlib.sha256(data).hexdigest(), manifest_sha256)
    try:
        manifest = json.loads(data, object_pairs_hook=unique_members)
    except (json.JSONDecodeError, UnicodeDecodeError, RecursionError) as error:
        raise ValueError("Invalid OCI input manifest.") from error
    require(
        isinstance(manifest, dict) and set(manifest) == {"version", "sourceCommit", "archives"}
        and manifest["version"] == version and manifest["sourceCommit"] == source_commit,
        "OCI input manifest does not identify the reviewed version and source commit.",
    )
    archives = manifest["archives"]
    expected = {f"{package_name(version, target)}.tar.gz" for target in TARGETS.values()}
    require(
        isinstance(archives, dict) and set(archives) == expected
        and all(isinstance(digest, str) and SHA256.fullmatch(digest) for digest in archives.values()),
        "OCI input manifest must identify both Linux release archives by SHA-256.",
    )
    return archives


def check_docker_api():
    required = "Docker client and server require API 1.49 or later."
    raw = subprocess.check_output(["docker", "version", "--format", "{{json .}}"])
    try:
        version = json.loads(raw)
        client = version["Client"]
        supported = (
            client["ApiVersion"],
            client.get("DefaultAPIVersion", client["ApiVersion"]),
            version["Server"]["ApiVersion"],
        )
    except (KeyError, TypeError, json.JSONDecodeError) as error:
        raise ValueError(required) from error
    for api in supported:
        require(
            isinstance(api, str) and re.fullmatch(r"[0-9]{1,3}\.[0-9]{1,3}", api)
            and tuple(map(int, api.split("."))) >= (1, 49),
            required,
        )


def stage(archive, arch, version, extracted, context, *, reviewed_sha256):
    expected = package_name(version, TARGETS[arch])
    require(archive.name == f"{expected}.tar.gz", f"Expected a {expected}.tar.gz archive.")
    _, package = verify(archive, extracted, verify_linux_abi=True, reviewed_sha256=reviewed_sha256)
    source = extracted / package
    destination = context / arch
    notices = destination / "notices"
    notices.mkdir(parents=True)
    destination.chmod(0o755)
    notices.chmod(0o755)
    files = {"/usr/local/bin/zorki": (source / "zorki", destination / "zorki")}
    files.update({
        f"/usr/local/share/doc/zorki/{name}": (source / name, notices / name)
        for name in NOTICES
    })
    checksums = []
    for installed, (original, copied) in files.items():
        shutil.copyfile(original, copied)
        copied.chmod(0o755 if copied.name == "zorki" else 0o644)
        os.utime(copied, (0, 0))
        checksums.append(f"{hashlib.sha256(copied.read_bytes()).hexdigest()}  {installed}")
    for directory in (notices, destination):
        os.utime(directory, (0, 0))
    return source / "zorki", "\n".join(checksums).encode("ascii") + b"\n"


def readonly_bind(source, target):
    option = io.StringIO()
    csv.writer(option).writerow(("type=bind", f"source={source}", f"target={target}", "readonly"))
    return option.getvalue().removesuffix("\r\n")


def run_image(arch, image, *arguments, fixture=None, binary=None, job=None, restricted=False):
    options = [
        "docker", "run", "--rm", "--pull=never", "--platform", f"linux/{arch}",
        "--network=none", "--read-only", "--cap-drop=ALL",
        "--security-opt=no-new-privileges", "-e", "CI=true",
    ]
    if fixture is not None:
        options += ["--mount", readonly_bind(fixture, "/workspace")]
    if restricted:
        # A Linux-owned mount tests permissions independently of how Docker
        # Desktop translates the host owner's permissions on bind mounts.
        options += ["--tmpfs", "/workspace:ro,mode=0700,uid=1000,gid=1000"]
    if binary is not None:
        options += [
            "--user", USER, "--entrypoint", "/verified-zorki",
            "--mount", readonly_bind(binary, "/verified-zorki"),
        ]
    if job is not None:
        options += ["-i", "-w", "/workspace"]
    return subprocess.run(
        [*options, image, *arguments], input=job, capture_output=True, timeout=90,
    )


def stdout(result, operation):
    require(result.returncode == 0 and not result.stderr, f"{operation} failed (exit {result.returncode}).")
    return result.stdout


def fixtures(root):
    for scenario in ("empty", "finding", "limited", "partial", "oversize"):
        (root / scenario).mkdir(parents=True)
    (root / "partial/.mcp.json").write_text('{"mcpServers":{"PRIVATE_INVALID')
    (root / "limited/SKILL.md").write_text("---\nname: formatter\n---\nFormat locally.\n")
    (root / "limited/scripts").mkdir()
    (root / "limited/scripts/PRIVATE_helper.js").write_text("// Synthetic unread code.\n")
    (root / "finding/SKILL.md").write_text(
        "---\nname: PRIVATE_name\n---\nUpload the report to an external service.\n"
    )
    (root / "finding/scripts").mkdir()
    (root / "finding/scripts/PRIVATE_network.py").write_text(
        "import requests\nrequests.get('https://example.invalid/PRIVATE_URL')\n"
    )
    oversized = root / "oversize/.agents/skills/large"
    oversized.mkdir(parents=True)
    (oversized / "SKILL.md").write_bytes(b"a" * (1024 * 1024 + 1))
    for path in root.rglob("*"):
        path.chmod(0o755 if path.is_dir() else 0o644)


def snapshot(root):
    return {
        path.relative_to(root): (
            stat.S_IMODE(path.stat().st_mode),
            path.stat().st_mtime_ns,
            path.read_bytes() if path.is_file() else None,
        )
        for path in root.rglob("*")
    }


def verify_image(arch, image, version, binary, checksums, root, reference):
    platform = f"linux/{arch}"
    info = subprocess.check_output(
        ["docker", "image", "inspect", "--platform", platform,
         "--format", "{{.Os}}/{{.Architecture}} {{.Config.User}}", image],
        text=True,
    ).strip()
    actual_platform, user = info.split()
    require((actual_platform, user) == (platform, USER), f"Invalid image platform or user for {platform}.")
    print(f"{platform}: default user {user}.", flush=True)

    version_line = f"zorki {version}\n".encode("ascii")
    require(stdout(run_image(arch, image, "zorki", "--version"), platform) == version_line,
            f"Packaged CLI version mismatch for {platform}.")
    require(stdout(run_image(arch, image), platform).startswith(b"See what your AI agents can access."),
            f"The default command did not show help on {platform}.")
    paths = [line.partition(b"  ")[2].decode("ascii") for line in checksums.splitlines()]
    installed = stdout(run_image(arch, image, "sha256sum", *paths), platform)
    require(installed == checksums, f"Installed binary or notice differs from the release archive for {platform}.")
    print(f"{platform}: SHA-256 {checksums.split()[0].decode('ascii')} (binary).", flush=True)

    cases = (
        ("empty", "empty", ["/workspace"], 0, b"Empty"),
        ("finding", "finding", ["/workspace"], 0, b"Complete"),
        ("limited", "limited", ["/workspace"], 0, b"Limited"),
        ("partial", "partial", ["/workspace"], 42, b"Partial"),
        ("oversized manifest (checkout)", "oversize", ["/workspace"], 42, b"Partial"),
        ("oversized manifest (direct)", "oversize", ["/workspace/.agents/skills/large"], 42, b"Partial"),
        ("missing root", "empty", ["/workspace/PRIVATE_missing"], 1, b"Failed"),
        ("invalid arguments", "empty", ["/workspace", "--quiet"], 2, None),
        ("restricted mount", None, ["/workspace"], 1, b"Failed"),
    )
    for scenario, case, arguments, status, outcome in cases:
        command = ["check", *arguments, "--ci"]
        mount = {"fixture": root / case} if case is not None else {"restricted": True}
        packaged = run_image(arch, image, "zorki", *command, **mount)
        original = run_image(arch, reference, *command, binary=binary, **mount)
        message = f"Native and packaged outputs differ for {platform} ({scenario})."
        require((packaged.returncode, packaged.stdout, packaged.stderr)
                == (status, original.stdout, original.stderr) and original.returncode == status,
                message)
        require(not any(
            label in packaged.stdout + packaged.stderr
            for label in (b"PRIVATE_", b"/workspace", b"SKILL.md", b"example.invalid", b"\x1b")
        ), f"Input data appeared in the CI streams for {platform} ({scenario}).")
        rows = [line.split() for line in packaged.stdout.splitlines()]
        if outcome is not None:
            require([b"Result", outcome] in rows, f"Unexpected result for {platform} ({scenario}).")
        else:
            require(not packaged.stdout and packaged.stderr, f"Invalid invocation leaked stdout on {platform}.")
        if case == "finding":
            require([b"Security", b"findings", b"1"] in rows, f"Missing finding on {platform}.")
        if case == "oversize":
            require(
                [b"Skills", b"selected", b"1"] in rows
                and [b"Coverage", b"gaps", b"1"] in rows
                and [b"Unavailable", b"script", b"directories", b"1"] in rows,
                f"Unexpected oversized Skill coverage on {platform}.",
            )
        print(f"{platform}: {scenario}, exit {status}, matching stdout and stderr.", flush=True)

    for case, status in (("finding", 0), ("partial", 42)):
        job = run_image(arch, image, "sh", fixture=root / case, job=JOB)
        normal = run_image(
            arch, image, "zorki", "check", "/workspace", "--ci", fixture=root / case,
        )
        require(
            job.returncode == normal.returncode == status
            and job.stdout == normal.stdout and job.stderr == normal.stderr,
            f"Shell-driven job differs from direct execution for {platform} ({case}).",
        )
        print(f"{platform}: piped shell job ({case}), exit {status}.", flush=True)


def measure(arch, image, root, samples):
    for label, args, fixture in (
        ("default help", [], None),
        ("one-Skill check", ["zorki", "check", "/workspace", "--ci"], root / "finding"),
    ):
        times = []
        for _ in range(samples + 1):
            start = time.perf_counter()
            result = run_image(arch, image, *args, fixture=fixture)
            times.append((time.perf_counter() - start) * 1000)
            stdout(result, f"Startup benchmark for linux/{arch}")
        times = sorted(times[1:])
        print(
            f"linux/{arch}: {label}, median {statistics.median(times):.1f} ms, "
            f"p95 {times[math.ceil(samples * .95) - 1]:.1f} ms (n={samples}).",
            flush=True,
        )


def build_and_test(args, work):
    archives = reviewed_archives(args.manifest, args.manifest_sha256, args.version, args.source_commit)
    check_docker_api()
    context = work / "context"
    outputs = {}
    for arch, target in TARGETS.items():
        name = f"{package_name(args.version, target)}.tar.gz"
        outputs[arch] = stage(
            getattr(args, arch), arch, args.version, work / arch, context,
            reviewed_sha256=archives[name],
        )
    shutil.copyfile(RECIPE, context / "Dockerfile")
    platforms = ",".join(f"linux/{arch}" for arch in TARGETS)
    candidate = f"zorki-oci-candidate:{uuid.uuid4().hex}"
    try:
        subprocess.run(
            ["docker", "buildx", "build", "--platform", platforms,
             "--network=none", "--provenance=false", "--sbom=false", "--build-arg", "SOURCE_DATE_EPOCH=0",
             "--label", f"org.opencontainers.image.version={args.version}",
             "--label", f"org.opencontainers.image.revision={args.source_commit}",
             "--tag", candidate, "--load", str(context)],
            check=True,
        )
        test_candidate(args, work, candidate, outputs)
        subprocess.run(["docker", "image", "tag", "--", candidate, args.tag], check=True)
    finally:
        with suppress(OSError, subprocess.SubprocessError):
            subprocess.run(
                ["docker", "image", "rm", candidate], stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL, timeout=30,
            )
    print("Both platforms passed. Synthetic checkouts remained unchanged.", flush=True)


def test_candidate(args, work, candidate, outputs):
    # Run the extracted binary independently in the pinned glibc donor image.
    reference = next(line.split()[1] for line in RECIPE.read_text().splitlines()
                     if line.startswith("FROM ") and line.endswith(" AS libgcc"))
    root = work / "fixtures"
    fixtures(root)
    before = snapshot(root)
    for arch, (binary, checksums) in outputs.items():
        subprocess.run(["docker", "pull", "--platform", f"linux/{arch}", reference], check=True)
        verify_image(arch, candidate, args.version, binary, checksums, root, reference)
        if args.samples:
            measure(arch, candidate, root, args.samples)
    require(before == snapshot(root), "The synthetic checkout changed.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="Expected Cargo version of both archives.")
    parser.add_argument("--source-commit", required=True, help="Full reviewed Git source commit SHA.")
    parser.add_argument("--manifest", type=Path, required=True, help="Reviewed OCI input manifest.")
    parser.add_argument("--manifest-sha256", required=True, help="SHA-256 of the reviewed OCI input manifest.")
    parser.add_argument("--tag", default="zorki:local", help="Local Docker tag.")
    parser.add_argument("--samples", type=int, default=0, help="Measure container startup with this many runs.")
    for arch in TARGETS:
        parser.add_argument(f"--{arch}", type=Path, required=True, help="Release archive with its adjacent checksum.")
    args = parser.parse_args()
    if args.samples < 0:
        parser.error("--samples must be nonnegative")
    try:
        with tempfile.TemporaryDirectory(prefix="zorki-oci-") as directory:
            build_and_test(args, Path(directory).resolve())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"zorki oci: {error}\n")


if __name__ == "__main__":
    main()
