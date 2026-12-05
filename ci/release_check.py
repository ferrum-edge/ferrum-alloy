#!/usr/bin/env python3
"""Release validation and SBOM helpers for .github/workflows/release.yml.

Standard-library only (Python 3.11+ via `tomllib`). Subcommands:

* `tag --tag vX.Y.Z [--root PATH]` verifies that `--tag` is a strict `vX.Y.Z`
  tag matching `[workspace.package].version` in `Cargo.toml`, that internal
  workspace dependencies and `crates/*` manifests stay in lockstep, and that
  `Cargo.lock` records the same version for every workspace crate. Prints the
  validated `X.Y.Z` version to stdout.
* `normalize-sbom --input FILE --tag vX.Y.Z --version X.Y.Z --commit SHA
  --repo OWNER/REPO [--cargo-toml FILE]` validates Trivy's CycloneDX output
  and sets the root `ferrum-alloy` component metadata (version, purl, license,
  VCS URL, and source properties) atomically in place.
* `verify-sums --dir DIR --tag vX.Y.Z` verifies that `DIR` contains only
  `ferrum-alloy-<tag>.cdx.json` and `SHA256SUMS` as regular non-symlink files,
  and that `SHA256SUMS` matches the SBOM's SHA-256 digest.
* `release-assets --sbom FILE --sums FILE --downloaded DIR` verifies that an
  already-published GitHub Release carries the exact SBOM and `SHA256SUMS`
  assets produced by this run, byte for byte (SHA-256).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

_NUM = r"(?:0|[1-9][0-9]*)"
VERSION_RE = re.compile(rf"^{_NUM}\.{_NUM}\.{_NUM}$")
TAG_RE = re.compile(rf"^v{_NUM}\.{_NUM}\.{_NUM}$")
COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
SHA256_LINE_RE = re.compile(r"^([0-9a-f]{64})  ([^\s/]+)$")


class ReleaseError(Exception):
    """A release precondition or artifact check failed."""


def sbom_filename(tag: str) -> str:
    if not TAG_RE.fullmatch(tag):
        raise ReleaseError(f"tag {tag!r} is not a strict vX.Y.Z tag")
    return f"ferrum-alloy-{tag}.cdx.json"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _load_toml(path: Path, label: str) -> dict:
    try:
        return tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as exc:
        raise ReleaseError(f"cannot read {label}: {exc}") from None


def _require_regular_file(path: Path, label: str) -> None:
    if path.is_symlink():
        raise ReleaseError(f"{label} must be a regular file, not a symlink")
    if not path.is_file():
        raise ReleaseError(f"{label} does not exist or is not a regular file")


def validate_tag(tag: str, root: Path = ROOT) -> str:
    """Validate `tag` against Cargo.toml, workspace crates, and Cargo.lock."""
    if not TAG_RE.fullmatch(tag):
        raise ReleaseError(f"tag {tag!r} is not a strict vX.Y.Z release tag")

    cargo_toml = root / "Cargo.toml"
    _require_regular_file(cargo_toml, "Cargo.toml")
    manifest = _load_toml(cargo_toml, "Cargo.toml")

    workspace = manifest.get("workspace")
    if not isinstance(workspace, dict):
        raise ReleaseError("Cargo.toml: missing [workspace] table")
    pkg = workspace.get("package")
    if not isinstance(pkg, dict):
        raise ReleaseError("Cargo.toml: missing [workspace.package] table")

    version = pkg.get("version")
    if not isinstance(version, str) or not VERSION_RE.fullmatch(version):
        raise ReleaseError(
            f"Cargo.toml: [workspace.package].version {version!r} is not a strict X.Y.Z version"
        )
    if tag != f"v{version}":
        raise ReleaseError(
            f"tag {tag!r} does not match Cargo.toml workspace.package.version {version!r} "
            f"(expected 'v{version}')"
        )

    deps = workspace.get("dependencies")
    if isinstance(deps, dict):
        for dep_name, dep_spec in deps.items():
            if not isinstance(dep_spec, dict):
                continue
            dep_path = dep_spec.get("path")
            if isinstance(dep_path, str) and dep_path.startswith("crates/"):
                dep_version = dep_spec.get("version")
                if dep_version != version:
                    raise ReleaseError(
                        f"Cargo.toml: [workspace.dependencies].{dep_name} version {dep_version!r} "
                        f"does not match workspace.package.version {version!r}"
                    )

    members = workspace.get("members")
    if not isinstance(members, list) or not all(isinstance(m, str) for m in members):
        raise ReleaseError("Cargo.toml: [workspace].members must be a list of strings")
    crate_members = [m for m in members if m.startswith("crates/")]
    if not crate_members:
        raise ReleaseError("Cargo.toml: no crates/* members found in [workspace].members")

    crate_names: list[str] = []
    for member in crate_members:
        member_manifest_path = root / member / "Cargo.toml"
        label = f"{member}/Cargo.toml"
        _require_regular_file(member_manifest_path, label)
        member_manifest = _load_toml(member_manifest_path, label)
        member_pkg = member_manifest.get("package")
        if not isinstance(member_pkg, dict):
            raise ReleaseError(f"{label}: missing [package] table")
        member_name = member_pkg.get("name")
        if not isinstance(member_name, str) or not member_name:
            raise ReleaseError(f"{label}: missing [package].name")
        member_version = member_pkg.get("version")
        if member_version != {"workspace": True}:
            raise ReleaseError(
                f"{label}: [package].version must inherit workspace version (`version.workspace = true`), "
                f"got {member_version!r}"
            )
        crate_names.append(member_name)

    cargo_lock = root / "Cargo.lock"
    _require_regular_file(cargo_lock, "Cargo.lock")
    lock = _load_toml(cargo_lock, "Cargo.lock")
    packages = lock.get("package")
    if not isinstance(packages, list):
        raise ReleaseError("Cargo.lock: missing [[package]] entries")

    local_versions: dict[str, list[str]] = {name: [] for name in crate_names}
    for entry in packages:
        if not isinstance(entry, dict) or "source" in entry:
            continue
        name = entry.get("name")
        if name in local_versions:
            entry_version = entry.get("version")
            local_versions[name].append(str(entry_version))

    for name in sorted(local_versions):
        versions = local_versions[name]
        if versions != [version]:
            raise ReleaseError(
                f"Cargo.lock: local package {name!r} has version(s) {versions!r}, expected [{version!r}]"
            )

    return version


def normalize_sbom(
    sbom_path: Path,
    *,
    tag: str,
    version: str,
    commit: str,
    repo: str,
    cargo_toml: Path = ROOT / "Cargo.toml",
) -> int:
    """Validate and enrich Trivy's CycloneDX JSON in place; return component count."""
    if not TAG_RE.fullmatch(tag):
        raise ReleaseError(f"tag {tag!r} is not a strict vX.Y.Z tag")
    if not VERSION_RE.fullmatch(version):
        raise ReleaseError(f"version {version!r} is not a strict X.Y.Z version")
    if tag != f"v{version}":
        raise ReleaseError(f"tag {tag!r} does not match version {version!r}")
    if not COMMIT_RE.fullmatch(commit):
        raise ReleaseError(f"commit {commit!r} is not a 40-char lowercase hex SHA")
    if not REPO_RE.fullmatch(repo):
        raise ReleaseError(f"repo {repo!r} is not a valid owner/name repository slug")

    _require_regular_file(cargo_toml, str(cargo_toml))
    manifest = _load_toml(cargo_toml, str(cargo_toml))
    workspace_license = ((manifest.get("workspace") or {}).get("package") or {}).get("license")
    if not isinstance(workspace_license, str) or not workspace_license.strip():
        raise ReleaseError(f"{cargo_toml}: missing [workspace.package].license")

    _require_regular_file(sbom_path, str(sbom_path))
    try:
        doc = json.loads(sbom_path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise ReleaseError(f"cannot parse SBOM {sbom_path}: {exc}") from None

    if not isinstance(doc, dict):
        raise ReleaseError("SBOM top-level document must be a JSON object")
    if doc.get("bomFormat") != "CycloneDX":
        raise ReleaseError(f"SBOM bomFormat is {doc.get('bomFormat')!r}, expected 'CycloneDX'")
    spec_version = doc.get("specVersion")
    if not isinstance(spec_version, str) or not spec_version.strip():
        raise ReleaseError("SBOM is missing specVersion")
    components = doc.get("components")
    if not isinstance(components, list) or not components or not all(isinstance(c, dict) for c in components):
        raise ReleaseError("SBOM must contain a non-empty list of component objects")
    metadata = doc.get("metadata")
    if not isinstance(metadata, dict):
        raise ReleaseError("SBOM is missing metadata object")
    component = metadata.get("component")
    if not isinstance(component, dict):
        raise ReleaseError("SBOM is missing metadata.component object")

    component["type"] = component.get("type") or "application"
    component["name"] = "ferrum-alloy"
    component["version"] = version
    component["purl"] = f"pkg:github/{repo}@{tag}"
    component["licenses"] = [{"license": {"id": workspace_license}}]
    component["externalReferences"] = [
        {
            "type": "vcs",
            "url": f"https://github.com/{repo}/tree/{commit}",
        }
    ]
    component["properties"] = [
        {"name": "source:file", "value": "Cargo.lock"},
        {"name": "source:commit", "value": commit},
        {"name": "source:tag", "value": tag},
    ]

    rendered = json.dumps(doc, indent=2) + "\n"
    fd, tmp_name = tempfile.mkstemp(prefix=".sbom-", suffix=".tmp", dir=str(sbom_path.parent))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            handle.write(rendered)
        os.replace(tmp_name, sbom_path)
    except Exception:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise

    return len(components)


def verify_sums(directory: Path, tag: str) -> str:
    """Verify `directory` contains only the expected SBOM and matching SHA256SUMS."""
    expected_sbom = sbom_filename(tag)
    if not directory.is_dir():
        raise ReleaseError(f"{directory}: not a directory")

    entries = list(directory.iterdir())
    names = []
    for entry in entries:
        if entry.is_symlink() or not entry.is_file():
            raise ReleaseError(f"{directory}: unexpected non-regular entry {entry.name!r}")
        names.append(entry.name)

    expected_names = sorted([expected_sbom, "SHA256SUMS"])
    if sorted(names) != expected_names:
        raise ReleaseError(
            f"{directory}: expected exactly {expected_names}, found {sorted(names)}"
        )

    sums_path = directory / "SHA256SUMS"
    raw_lines = sums_path.read_text(encoding="utf-8").splitlines()
    if len(raw_lines) != 1:
        raise ReleaseError(f"SHA256SUMS must contain exactly 1 line, found {len(raw_lines)}")
    match = SHA256_LINE_RE.fullmatch(raw_lines[0])
    if match is None:
        raise ReleaseError(f"SHA256SUMS line is malformed: {raw_lines[0]!r}")
    recorded_digest, recorded_name = match.group(1), match.group(2)
    if recorded_name != expected_sbom:
        raise ReleaseError(
            f"SHA256SUMS names {recorded_name!r}, expected {expected_sbom!r}"
        )
    actual_digest = sha256_file(directory / expected_sbom)
    if recorded_digest != actual_digest:
        raise ReleaseError(
            f"SHA256SUMS digest {recorded_digest} does not match {expected_sbom} ({actual_digest})"
        )
    return actual_digest


def check_release_assets(sbom: Path, sums: Path, downloaded: Path) -> list[str]:
    """Require an existing GitHub Release's assets to equal `sbom` and `sums` byte for byte."""
    _require_regular_file(sbom, str(sbom))
    _require_regular_file(sums, str(sums))
    if sums.name != "SHA256SUMS":
        raise ReleaseError(f"checksum file must be named 'SHA256SUMS', got {sums.name!r}")
    if sbom.name == sums.name:
        raise ReleaseError("SBOM filename must not equal 'SHA256SUMS'")
    if not downloaded.is_dir():
        raise ReleaseError(f"{downloaded}: not a directory")

    expected = {sbom.name: sbom, sums.name: sums}
    actual: dict[str, Path] = {}
    for entry in downloaded.iterdir():
        if entry.is_symlink() or not entry.is_file():
            raise ReleaseError(f"downloaded release assets contain non-regular entry {entry.name!r}")
        actual[entry.name] = entry

    if set(actual) != set(expected):
        raise ReleaseError(
            f"existing release assets {sorted(actual)} do not match expected {sorted(expected)}"
        )

    for name in sorted(expected):
        want = sha256_file(expected[name])
        got = sha256_file(actual[name])
        if want != got:
            raise ReleaseError(
                f"existing release asset {name} has SHA-256 {got}, but this run produced {want}"
            )
    return sorted(expected)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    tag_cmd = sub.add_parser("tag", help="verify tag matches Cargo.toml, workspace crates, and Cargo.lock")
    tag_cmd.add_argument("--tag", required=True)
    tag_cmd.add_argument("--root", type=Path, default=ROOT)

    norm_cmd = sub.add_parser("normalize-sbom", help="validate and enrich CycloneDX SBOM metadata")
    norm_cmd.add_argument("--input", type=Path, required=True)
    norm_cmd.add_argument("--tag", required=True)
    norm_cmd.add_argument("--version", required=True)
    norm_cmd.add_argument("--commit", required=True)
    norm_cmd.add_argument("--repo", required=True)
    norm_cmd.add_argument("--cargo-toml", type=Path, default=ROOT / "Cargo.toml")

    sums_cmd = sub.add_parser("verify-sums", help="verify release-sbom directory contents and SHA256SUMS")
    sums_cmd.add_argument("--dir", type=Path, required=True)
    sums_cmd.add_argument("--tag", required=True)

    assets_cmd = sub.add_parser("release-assets", help="compare existing release assets with this run's files")
    assets_cmd.add_argument("--sbom", type=Path, required=True)
    assets_cmd.add_argument("--sums", type=Path, required=True)
    assets_cmd.add_argument("--downloaded", type=Path, required=True)

    args = parser.parse_args(argv)

    try:
        if args.command == "tag":
            print(validate_tag(args.tag, args.root))
        elif args.command == "normalize-sbom":
            count = normalize_sbom(
                args.input,
                tag=args.tag,
                version=args.version,
                commit=args.commit,
                repo=args.repo,
                cargo_toml=args.cargo_toml,
            )
            print(f"ok: CycloneDX SBOM normalized ({count} components)")
        elif args.command == "verify-sums":
            digest = verify_sums(args.dir, args.tag)
            print(f"ok: {sbom_filename(args.tag)} sha256={digest}")
        elif args.command == "release-assets":
            matched = check_release_assets(args.sbom, args.sums, args.downloaded)
            print(f"ok: existing release assets match ({', '.join(matched)})")
    except ReleaseError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
