"""Collect license and attribution texts from the locked release inputs."""

from pathlib import Path


NOTICE_PREFIXES = ("license", "licence", "copyright", "copying", "notice", "unlicense")
NOTICE_DIRECTORIES = {"license", "licenses", "licence", "licences", "notice", "notices"}


def release_dependencies(metadata, application, *, include_workspace=False):
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    excluded = {application} if include_workspace else set(metadata["workspace_members"])
    pending = [application]
    visited = set()
    while pending:
        identity = pending.pop()
        if identity in visited:
            continue
        visited.add(identity)
        pending.extend(
            dependency["pkg"]
            for dependency in nodes[identity]["deps"]
            if any(edge["kind"] is None for edge in dependency["dep_kinds"])
        )
    return sorted(
        (packages[identity] for identity in visited - excluded),
        key=lambda package: (package["name"], package["version"], package["id"]),
    )


def notice_paths(package):
    root = Path(package["manifest_path"]).parent.resolve(strict=True)
    declared = package["license_file"]
    paths = {root / declared} if declared else set()
    has_license = bool(declared)
    for path in root.iterdir():
        name = path.name.lower().lstrip(".")
        if not name.startswith(NOTICE_PREFIXES):
            continue
        if path.is_symlink():
            raise ValueError(f"{package['name']} contains a linked license or notice.")
        if path.is_file():
            paths.add(path)
            has_license |= name.startswith(("license", "licence", "copying", "unlicense"))
        elif path.is_dir() and name in NOTICE_DIRECTORIES:
            for child in path.rglob("*"):
                if child.is_symlink():
                    raise ValueError(f"{package['name']} contains a linked license or notice.")
                if not child.is_dir():
                    paths.add(child)
                    has_license = True
    if not has_license or not (package["license"] or declared):
        raise ValueError(f"{package['name']} has no cached license text or declaration.")
    for path in sorted(paths):
        if not path.is_relative_to(root) or path.resolve(strict=True) != path:
            raise ValueError(f"{package['name']} has a license path outside its cached source.")
        yield path.relative_to(root).as_posix(), path


def render_notices(metadata, application, rust_docs, read_file):
    packages = release_dependencies(metadata, application)
    parts = [f"Cargo dependency packages: {len(packages)}\n\n".encode()]
    for package in packages:
        label = f"{package['name']} {package['version']}"
        license = package["license"] or "See the package's declared license file."
        parts.append(f"## {label}\nLicense declaration: {license}\n\n".encode())
        for name, path in notice_paths(package):
            append_notice(parts, name, path, read_file)

    parts.append(
        b"## Rust Standard Library\n"
        b"Copyright and attribution notices are in RUST-STANDARD-LIBRARY-COPYRIGHT.html.\n\n"
    )
    for filename in ("Apache-2.0.txt", "MIT.txt"):
        append_notice(parts, filename, rust_docs / "licenses" / filename, read_file)
    return b"".join(parts)


def append_notice(parts, name, path, read_file):
    text = read_file(path)
    if not text.strip():
        raise ValueError(f"License or notice text is empty: {name}.")
    parts.extend((f"--- {name} ---\n".encode(), text, b"\n\n"))
