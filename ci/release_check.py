#!/usr/bin/env python3
"""Release validation, reproducible SBOM normalization, and idempotent GitHub
Release publishing for .github/workflows/release.yml.

Standard-library only (Python 3.11+ via `tomllib`). Subcommands:

* `tag --tag vX.Y.Z [--root PATH]` verifies that `--tag` is a strict `vX.Y.Z`
  tag matching `[workspace.package].version` in `Cargo.toml`, that internal
  workspace dependencies (resolved by path, including `./crates/...`) and all
  resolved `crates/*` workspace members (explicit members, globs, literal
  `exclude` path prefixes with literal-member prefix precedence, and implicit
  in-tree path dependencies actually declared or inherited by members) inherit
  the workspace version with a strict boolean `version.workspace = true`, and
  that `Cargo.lock` records the same version for every workspace crate. Prints
  the validated `X.Y.Z` version.
* `normalize-sbom --input FILE --tag vX.Y.Z --version X.Y.Z --commit SHA
  --repo OWNER/REPO --timestamp ISO8601 [--root PATH]` validates Trivy's
  CycloneDX output, rejects ambiguous `(name, version)` lockfile collisions,
  unsupported nested/service BOM structures, dangling input refs, and unknown
  dependency keys, makes the output byte-for-byte reproducible (deterministic
  serialNumber, commit timestamp, unique deterministic `bom-ref`s, sorted
  components and dependency graph preserving `provides` edges), sets root
  `ferrum-alloy` metadata (single SPDX ID vs expression for compound or
  `LicenseRef-*` values), and rewrites unpublished workspace crates and
  non-crates.io sources to accurate PURLs (lowercase `pkg:github/<repo>@<tag>#...`).
* `verify-sums --dir DIR --tag vX.Y.Z` verifies that `DIR` contains only
  `ferrum-alloy-<tag>.cdx.json` and `SHA256SUMS` as regular non-symlink files,
  and that `SHA256SUMS` matches the SBOM's SHA-256 digest.
* `release-assets --sbom FILE --sums FILE --downloaded DIR` verifies that an
  already-published GitHub Release carries the exact SBOM and `SHA256SUMS`
  assets produced by this run, byte for byte (SHA-256).
* `publish --repo OWNER/REPO --tag vX.Y.Z --sha SHA --sbom FILE --sums FILE
  --notes FILE` idempotently publishes the GitHub Release via `gh api`:
  verifies exact tag resolution (arbitrary annotated-tag depth, cycle-safe),
  refreshes draft ownership and exact asset state immediately before `PATCH`,
  sets `make_latest` accurately so backfilling older versions never hijacks
  Latest, accepts an already-published release only when its assets match
  byte-for-byte, refuses maintainer-owned drafts, and verifies the final
  published release asset set.
"""

from __future__ import annotations

import argparse
import datetime as dt
import fnmatch
import hashlib
import json
import os
import posixpath
import re
import subprocess
import sys
import tempfile
import tomllib
import urllib.parse
import uuid
from collections import deque
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent

_NUM = r"(?:0|[1-9][0-9]*)"
VERSION_RE = re.compile(rf"^{_NUM}\.{_NUM}\.{_NUM}$")
TAG_RE = re.compile(rf"^v({_NUM})\.({_NUM})\.({_NUM})$")
SEMVER_STABLE_TAG_RE = re.compile(rf"^v({_NUM})\.({_NUM})\.({_NUM})(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$")
COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")
REPO_RE = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$")
SHA256_LINE_RE = re.compile(r"^([0-9a-f]{64})  ([^\s/]+)$")
SPDX_SINGLE_ID_RE = re.compile(r"^[A-Za-z0-9.-]+$")
UUID_RE = re.compile(
    r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
    re.IGNORECASE,
)

CRATES_IO_SOURCES = frozenset(
    {
        "registry+https://github.com/rust-lang/crates.io-index",
        "sparse+https://index.crates.io/",
    }
)
ALLOWED_TOP_LEVEL_BOM_KEYS = frozenset(
    {
        "$schema",
        "bomFormat",
        "specVersion",
        "serialNumber",
        "version",
        "metadata",
        "components",
        "dependencies",
    }
)
ALLOWED_DEPENDENCY_KEYS = frozenset({"ref", "dependsOn", "provides"})


def workflow_draft_marker(tag: str, sha: str) -> str:
    """Hidden marker binding a workflow-owned draft strictly to `(tag, sha)`."""
    return f"<!-- ferrum-alloy-release-workflow:draft tag={tag} sha={sha} -->"


class ReleaseError(Exception):
    """A release precondition, SBOM check, or GitHub API operation failed."""


def parse_semver_tag(tag: str, *, allow_build_metadata: bool = False) -> tuple[int, int, int] | None:
    pattern = SEMVER_STABLE_TAG_RE if allow_build_metadata else TAG_RE
    match = pattern.fullmatch(tag)
    if match is None:
        return None
    return (int(match.group(1)), int(match.group(2)), int(match.group(3)))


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


def _load_toml(path: Path, label: str) -> dict[str, Any]:
    try:
        return tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, tomllib.TOMLDecodeError) as exc:
        raise ReleaseError(f"cannot read {label}: {exc}") from None


def _require_regular_file(path: Path, label: str) -> None:
    if path.is_symlink():
        raise ReleaseError(f"{label} must be a regular file, not a symlink")
    if not path.is_file():
        raise ReleaseError(f"{label} does not exist or is not a regular file")


def _has_glob_magic(pattern: str) -> bool:
    return any(ch in pattern for ch in ("*", "?", "["))


def _is_strict_workspace_true(value: Any) -> bool:
    return (
        isinstance(value, dict)
        and set(value.keys()) == {"workspace"}
        and type(value["workspace"]) is bool
        and value["workspace"] is True
    )


def _lexical_norm(base: Path, rel: str | Path) -> Path:
    """Normalize `base / rel` lexically (collapsing `.` and `..`) without resolving symlinks."""
    return Path(os.path.normpath(str(base / rel)))


def _iter_package_path_deps(
    pkg_manifest: dict[str, Any],
    pkg_dir: Path,
    workspace_deps: dict[str, Any],
    root_norm: Path,
) -> list[Path]:
    """Return lexically normalized path-dependency directories referenced by a package.

    Follows both direct `path = "..."` dependencies and `workspace = true`
    dependencies whose `[workspace.dependencies]` definition carries a `path`.
    Unused `[workspace.dependencies]` entries are NOT followed.
    """
    paths: list[Path] = []

    def _collect(table: Any) -> None:
        if not isinstance(table, dict):
            return
        for dep_key, spec in table.items():
            if not isinstance(spec, dict):
                continue
            if type(spec.get("workspace")) is bool and spec["workspace"] is True:
                # Cargo resolves `workspace = true` by the dependency key and
                # ignores member-side `package`/`path` keys.
                ws_spec = workspace_deps.get(dep_key)
                if isinstance(ws_spec, dict) and isinstance(ws_spec.get("path"), str):
                    paths.append(_lexical_norm(root_norm, ws_spec["path"]))
            elif isinstance(spec.get("path"), str):
                paths.append(_lexical_norm(pkg_dir, spec["path"]))

    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        _collect(pkg_manifest.get(section))

    targets = pkg_manifest.get("target")
    if isinstance(targets, dict):
        for cfg_table in targets.values():
            if isinstance(cfg_table, dict):
                for section in ("dependencies", "dev-dependencies", "build-dependencies"):
                    _collect(cfg_table.get(section))

    return paths


def _dir_identity(path: Path) -> tuple[int, int] | None:
    try:
        st = os.stat(path)
    except OSError:
        return None
    return (st.st_dev, st.st_ino)


def _glob_following_symlinks(root: Path, pattern: str) -> list[Path]:
    """Expand a relative glob pattern identically across Python 3.11+, following
    symlinks during `**` traversal with cycle protection while preserving lexical paths.
    """
    parts = [p for p in Path(pattern).parts if p != "."]
    if not parts:
        return [root]
    root_id = _dir_identity(root)
    init_ancestors: frozenset[tuple[int, int]] = (
        frozenset({root_id}) if root_id is not None else frozenset()
    )
    matches: set[Path] = set()

    def _walk(cur: Path, idx: int, ancestors: frozenset[tuple[int, int]]) -> None:
        if idx == len(parts):
            matches.add(cur)
            return
        seg = parts[idx]
        if seg == "**":
            _walk(cur, idx + 1, ancestors)
            try:
                entries = sorted(os.scandir(cur), key=lambda e: e.name)
            except OSError:
                return
            for entry in entries:
                try:
                    if not entry.is_dir(follow_symlinks=True):
                        continue
                except OSError:
                    continue
                child = cur / entry.name
                cid = _dir_identity(child)
                if cid is None or cid in ancestors:
                    continue
                _walk(child, idx, ancestors | {cid})
            return

        is_last = idx == len(parts) - 1
        if not _has_glob_magic(seg):
            child = cur / seg
            try:
                exists = child.exists() if is_last else child.is_dir()
            except OSError:
                exists = False
            if not exists:
                return
            if is_last:
                matches.add(child)
                return
            cid = _dir_identity(child)
            next_anc = ancestors | {cid} if cid is not None else ancestors
            _walk(child, idx + 1, next_anc)
            return

        try:
            entries = sorted(os.scandir(cur), key=lambda e: e.name)
        except OSError:
            return
        for entry in entries:
            if not fnmatch.fnmatchcase(entry.name, seg):
                continue
            child = cur / entry.name
            if is_last:
                matches.add(child)
                continue
            try:
                if not entry.is_dir(follow_symlinks=True):
                    continue
            except OSError:
                continue
            cid = _dir_identity(child)
            next_anc = ancestors | {cid} if cid is not None else ancestors
            _walk(child, idx + 1, next_anc)

    _walk(root, 0, init_ancestors)
    return sorted(matches)


def _load_cargo_metadata(path: Path) -> dict[str, Any]:
    _require_regular_file(path, str(path))
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise ReleaseError(f"cannot parse cargo metadata {path}: {exc}") from None
    if not isinstance(data, dict):
        raise ReleaseError(f"cargo metadata {path}: top-level document must be a JSON object")
    return data


def _members_from_cargo_metadata(root: Path, cargo_metadata: dict[str, Any]) -> list[tuple[str, Path]]:
    """Extract authoritative workspace members from `cargo metadata --locked --format-version 1`."""
    root_norm = root.resolve()
    raw_ws_root = cargo_metadata.get("workspace_root")
    if not isinstance(raw_ws_root, str) or not raw_ws_root.strip():
        raise ReleaseError("cargo metadata: missing workspace_root")
    ws_root_raw = Path(os.path.normpath(raw_ws_root))
    try:
        ws_root_resolved = ws_root_raw.resolve()
    except OSError as exc:
        raise ReleaseError(f"cargo metadata: invalid workspace_root {raw_ws_root!r}: {exc}") from None
    if ws_root_resolved != root_norm:
        raise ReleaseError(
            f"cargo metadata: workspace_root {raw_ws_root!r} does not match repository root {root_norm}"
        )

    ws_members = cargo_metadata.get("workspace_members")
    if not isinstance(ws_members, list) or not ws_members or not all(isinstance(m, str) for m in ws_members):
        raise ReleaseError("cargo metadata: workspace_members must be a non-empty list of package IDs")
    packages = cargo_metadata.get("packages")
    if not isinstance(packages, list) or not all(isinstance(p, dict) for p in packages):
        raise ReleaseError("cargo metadata: packages must be a list of package objects")

    packages_by_id: dict[str, dict[str, Any]] = {}
    for pkg in packages:
        pkg_id = pkg.get("id")
        if isinstance(pkg_id, str):
            packages_by_id[pkg_id] = pkg

    discovered: dict[Path, str] = {}
    for member_id in ws_members:
        pkg = packages_by_id.get(member_id)
        if pkg is None:
            raise ReleaseError(f"cargo metadata: workspace member {member_id!r} missing from packages")
        raw_manifest = pkg.get("manifest_path")
        if not isinstance(raw_manifest, str) or not raw_manifest.strip():
            raise ReleaseError(f"cargo metadata: workspace member {member_id!r} missing manifest_path")
        manifest_path = Path(os.path.normpath(raw_manifest))
        if manifest_path.name != "Cargo.toml":
            raise ReleaseError(
                f"cargo metadata: workspace member {member_id!r} has unexpected manifest_path {raw_manifest!r}"
            )
        pkg_dir = manifest_path.parent
        if pkg_dir.is_relative_to(root_norm):
            lex_dir = pkg_dir
        elif pkg_dir.is_relative_to(ws_root_raw):
            lex_dir = root_norm / pkg_dir.relative_to(ws_root_raw)
        else:
            raise ReleaseError(
                f"cargo metadata: workspace member {member_id!r} ({raw_manifest!r}) escapes workspace root"
            )
        rel = lex_dir.relative_to(root_norm).as_posix()
        label = "Cargo.toml" if rel == "." else f"{rel}/Cargo.toml"
        _require_regular_file(lex_dir / "Cargo.toml", label)
        discovered[lex_dir] = rel

    result = [(rel, path) for path, rel in discovered.items()]
    result.sort(key=lambda item: item[0])
    return result


def resolve_workspace_members(
    root: Path,
    manifest: dict[str, Any],
    *,
    cargo_metadata: dict[str, Any] | None = None,
) -> list[tuple[str, Path]]:
    """Expand Cargo workspace members using Cargo's authoritative metadata when provided,
    falling back to Cargo-compatible discovery & exclusion rules for standalone Python runs.

    * When `cargo_metadata` (from `cargo metadata --locked --format-version 1`) is supplied,
      `workspace_members` is used directly and every member's `Cargo.toml` is verified as a
      non-symlink regular file inside the repository root.
    * Without `cargo_metadata`, paths are normalized lexically (matching
      `cargo_util::paths::normalize_path`) without dereferencing in-tree symlinks,
      `[workspace].exclude` entries are literal path prefixes evaluated against normalized
      manifest paths (`<dir>/Cargo.toml`), and implicit in-tree path dependencies are
      discovered with consistent rejection of symlinked `Cargo.toml` manifests.
    """
    if cargo_metadata is not None:
        return _members_from_cargo_metadata(root, cargo_metadata)
    workspace = manifest.get("workspace")
    if not isinstance(workspace, dict):
        raise ReleaseError("Cargo.toml: missing [workspace] table")
    raw_members = workspace.get("members")
    if raw_members is None:
        if isinstance(manifest.get("package"), dict):
            raw_members = []
        else:
            raise ReleaseError("Cargo.toml: virtual workspace is missing [workspace].members")
    if not isinstance(raw_members, list) or not all(isinstance(m, str) for m in raw_members):
        raise ReleaseError("Cargo.toml: [workspace].members must be a list of strings")

    root_norm = root.resolve()
    excluded_prefixes: list[Path] = []
    raw_exclude = workspace.get("exclude")
    if raw_exclude is not None:
        if not isinstance(raw_exclude, list) or not all(isinstance(e, str) for e in raw_exclude):
            raise ReleaseError("Cargo.toml: [workspace].exclude must be a list of strings")
        for raw in raw_exclude:
            if not raw.strip() or Path(raw).is_absolute():
                raise ReleaseError(f"Cargo.toml: invalid [workspace].exclude entry {raw!r}")
            excluded_prefixes.append(root_norm / Path(raw))

    literal_member_dirs: list[Path] = []
    glob_patterns: list[str] = []
    raw_member_prefixes: list[Path] = []
    for raw in raw_members:
        if not raw.strip():
            raise ReleaseError(f"Cargo.toml: invalid [workspace].members entry {raw!r}")
        if Path(raw).is_absolute():
            raise ReleaseError(f"Cargo.toml: [workspace].members entry {raw!r} must be relative")
        norm = os.path.normpath(raw)
        lex_candidate = _lexical_norm(root_norm, raw)
        if not lex_candidate.is_relative_to(root_norm):
            raise ReleaseError(f"Cargo.toml: workspace member {raw!r} escapes workspace root")
        raw_member_prefixes.append(root_norm / Path(raw))
        if _has_glob_magic(norm):
            glob_patterns.append(norm)
        else:
            literal_member_dirs.append(lex_candidate)

    def _is_effectively_excluded(path: Path) -> bool:
        manifest_path = _lexical_norm(path, "Cargo.toml")
        if any(manifest_path.is_relative_to(pref) for pref in raw_member_prefixes):
            return False
        return any(manifest_path.is_relative_to(excl) for excl in excluded_prefixes)

    glob_candidates: list[Path] = []
    for norm in glob_patterns:
        raw_matches = _glob_following_symlinks(root_norm, norm)
        if raw_matches:
            for p in raw_matches:
                if not p.is_dir():
                    continue
                lex_p = _lexical_norm(root_norm, p.relative_to(root_norm))
                if _is_effectively_excluded(lex_p):
                    continue
                if not (lex_p / "Cargo.toml").exists():
                    rel_missing = lex_p.relative_to(root_norm).as_posix()
                    raise ReleaseError(
                        f"Cargo.toml: [workspace].members pattern {norm!r} matched directory "
                        f"{rel_missing!r} without Cargo.toml"
                    )
                glob_candidates.append(lex_p)
        else:
            literal_fallback = _lexical_norm(root_norm, norm)
            if _is_effectively_excluded(literal_fallback):
                continue
            if not literal_fallback.is_dir():
                raise ReleaseError(
                    f"Cargo.toml: [workspace].members pattern {norm!r} matched no directories"
                )
            literal_member_dirs.append(literal_fallback)

    discovered: dict[Path, str] = {}
    queue: deque[Path] = deque()

    def _add_member(candidate: Path, *, require_exists: bool = False) -> None:
        lex_dir = Path(os.path.normpath(str(candidate)))
        if not lex_dir.is_relative_to(root_norm):
            raise ReleaseError(f"Cargo.toml: workspace member {candidate} escapes workspace root")
        if _is_effectively_excluded(lex_dir):
            return
        if require_exists and not lex_dir.is_dir():
            rel_bad = lex_dir.relative_to(root_norm).as_posix()
            raise ReleaseError(f"Cargo.toml: [workspace].members path {rel_bad!r} does not exist")
        if lex_dir not in discovered:
            discovered[lex_dir] = lex_dir.relative_to(root_norm).as_posix()
            queue.append(lex_dir)

    for lit in literal_member_dirs:
        _add_member(lit, require_exists=True)
    for candidate in glob_candidates:
        _add_member(candidate)

    workspace_deps = workspace.get("dependencies")
    ws_deps_dict = workspace_deps if isinstance(workspace_deps, dict) else {}

    def _maybe_add_implicit(dep_dir: Path) -> None:
        lex_dep = Path(os.path.normpath(str(dep_dir)))
        if lex_dep == root_norm or not lex_dep.is_relative_to(root_norm):
            return
        if lex_dep in discovered or _is_effectively_excluded(lex_dep):
            return
        dep_manifest_path = lex_dep / "Cargo.toml"
        label = f"{lex_dep.relative_to(root_norm).as_posix()}/Cargo.toml"
        if dep_manifest_path.is_symlink():
            raise ReleaseError(f"{label} must be a regular file, not a symlink")
        if not dep_manifest_path.is_file():
            return
        dep_manifest = _load_toml(dep_manifest_path, label)
        if isinstance(dep_manifest.get("workspace"), dict):
            return
        if isinstance(dep_manifest.get("package"), dict):
            _add_member(lex_dep)

    if isinstance(manifest.get("package"), dict):
        discovered[root_norm] = "."
        for dep_dir in _iter_package_path_deps(manifest, root_norm, ws_deps_dict, root_norm):
            _maybe_add_implicit(dep_dir)

    while queue:
        member_dir = queue.popleft()
        member_toml = member_dir / "Cargo.toml"
        rel_member = member_dir.relative_to(root_norm).as_posix()
        label = "Cargo.toml" if rel_member == "." else f"{rel_member}/Cargo.toml"
        _require_regular_file(member_toml, label)
        member_manifest = _load_toml(member_toml, label)
        for dep_dir in _iter_package_path_deps(member_manifest, member_dir, ws_deps_dict, root_norm):
            _maybe_add_implicit(dep_dir)

    result = [(rel, path) for path, rel in discovered.items()]
    result.sort(key=lambda item: item[0])
    return result


def _is_under_crates(path: Path, root: Path) -> bool:
    root_norm = root.resolve()
    crates_dir = root_norm / "crates"
    lex = Path(os.path.normpath(str(path)))
    return lex.is_relative_to(crates_dir) and lex != crates_dir


def validate_tag(
    tag: str,
    root: Path = ROOT,
    *,
    cargo_metadata: dict[str, Any] | None = None,
) -> str:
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

    members = resolve_workspace_members(root, manifest, cargo_metadata=cargo_metadata)
    crate_members = [(rel, path) for rel, path in members if _is_under_crates(path, root)]
    if not crate_members:
        raise ReleaseError("Cargo.toml: no crates/* members found in [workspace].members")
    crate_member_dirs = {path for _, path in crate_members}

    root_norm = root.resolve()
    deps = workspace.get("dependencies")
    if isinstance(deps, dict):
        for dep_name, dep_spec in deps.items():
            if not isinstance(dep_spec, dict):
                continue
            dep_path = dep_spec.get("path")
            if isinstance(dep_path, str):
                lex_dep = _lexical_norm(root_norm, dep_path)
                # Enforce workspace version lockstep only for actual workspace crate members
                # (not excluded path dependencies under crates/).
                if lex_dep in crate_member_dirs:
                    dep_version = dep_spec.get("version")
                    if dep_version != version:
                        raise ReleaseError(
                            f"Cargo.toml: [workspace.dependencies].{dep_name} version {dep_version!r} "
                            f"does not match workspace.package.version {version!r}"
                        )

    crate_names: list[str] = []
    for rel, member_dir in crate_members:
        member_manifest_path = member_dir / "Cargo.toml"
        label = f"{rel}/Cargo.toml"
        _require_regular_file(member_manifest_path, label)
        member_manifest = _load_toml(member_manifest_path, label)
        member_pkg = member_manifest.get("package")
        if not isinstance(member_pkg, dict):
            raise ReleaseError(f"{label}: missing [package] table")
        member_name = member_pkg.get("name")
        if not isinstance(member_name, str) or not member_name:
            raise ReleaseError(f"{label}: missing [package].name")
        member_version = member_pkg.get("version")
        if not _is_strict_workspace_true(member_version):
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
        # Require the workspace crate's exact version to appear once as a local
        # package in Cargo.lock (while tolerating an excluded same-name path dep
        # at a different version).
        if versions.count(version) != 1:
            raise ReleaseError(
                f"Cargo.lock: local package {name!r} has version(s) {versions!r}, expected {version!r}"
            )

    return version


def _parse_utc_timestamp(raw: str) -> str:
    try:
        parsed = dt.datetime.fromisoformat(raw.strip())
    except ValueError as exc:
        raise ReleaseError(f"invalid ISO-8601 timestamp {raw!r}: {exc}") from None
    if parsed.tzinfo is None:
        raise ReleaseError(f"timestamp {raw!r} must include a timezone offset")
    return parsed.astimezone(dt.timezone.utc).isoformat(timespec="seconds")


def _encode_path_segments(rel_posix: str) -> str:
    return "/".join(urllib.parse.quote(seg, safe="") for seg in rel_posix.split("/"))


def _cyclonedx_licenses(spdx: str) -> list[dict[str, Any]]:
    """Use CycloneDX `license.id` for enumerated SPDX IDs; `expression` for compound/LicenseRef."""
    stripped = spdx.strip()
    if (
        SPDX_SINGLE_ID_RE.fullmatch(stripped)
        and not stripped.startswith(("LicenseRef-", "DocumentRef-"))
    ):
        return [{"license": {"id": stripped}}]
    return [{"expression": stripped}]


def _workspace_member_map(
    root: Path,
    manifest: dict[str, Any],
    *,
    cargo_metadata: dict[str, Any] | None = None,
) -> dict[tuple[str, str], str]:
    """Map every workspace member's `(name, version)` to its normalized POSIX path."""
    if cargo_metadata is not None:
        members = _members_from_cargo_metadata(root, cargo_metadata)
        root_norm = root.resolve()
        ws_root_raw = Path(os.path.normpath(str(cargo_metadata["workspace_root"])))
        ws_member_ids = set(cargo_metadata["workspace_members"])
        rel_by_dir = {path: rel for rel, path in members}
        mapping: dict[tuple[str, str], str] = {}
        for pkg in cargo_metadata["packages"]:
            pkg_id = pkg.get("id")
            if pkg_id not in ws_member_ids:
                continue
            pkg_dir = Path(os.path.normpath(str(pkg["manifest_path"]))).parent
            lex_dir = (
                pkg_dir
                if pkg_dir.is_relative_to(root_norm)
                else root_norm / pkg_dir.relative_to(ws_root_raw)
            )
            name = pkg.get("name")
            ver = pkg.get("version")
            if not isinstance(name, str) or not name or not isinstance(ver, str) or not ver:
                raise ReleaseError(
                    f"cargo metadata: workspace member {pkg_id!r} missing name or version"
                )
            mapping[(name, ver)] = rel_by_dir[lex_dir]
        return mapping

    ws_version = ((manifest.get("workspace") or {}).get("package") or {}).get("version")
    mapping = {}
    for rel, member_dir in resolve_workspace_members(root, manifest):
        member_toml = member_dir / "Cargo.toml"
        label = "Cargo.toml" if rel == "." else f"{rel}/Cargo.toml"
        _require_regular_file(member_toml, label)
        data = _load_toml(member_toml, label)
        pkg = data.get("package")
        if not isinstance(pkg, dict):
            continue
        name = pkg.get("name")
        raw_ver = pkg.get("version")
        if _is_strict_workspace_true(raw_ver):
            ver = ws_version
        elif raw_ver is None:
            # Cargo defaults an omitted [package].version to "0.0.0".
            ver = "0.0.0"
        elif isinstance(raw_ver, str):
            ver = raw_ver
        else:
            ver = None
        if isinstance(name, str) and name and isinstance(ver, str) and ver:
            mapping[(name, ver)] = rel
    return mapping


def _assert_no_forbidden_nested_keys(obj: Any, path: str, *, forbidden: frozenset[str]) -> None:
    """Recursively reject forbidden keys anywhere inside a JSON subtree."""
    if isinstance(obj, dict):
        for key, value in obj.items():
            if key in forbidden:
                raise ReleaseError(f"SBOM {path} must not contain {key!r}")
            _assert_no_forbidden_nested_keys(value, f"{path}.{key}", forbidden=forbidden)
    elif isinstance(obj, list):
        for idx, item in enumerate(obj):
            _assert_no_forbidden_nested_keys(item, f"{path}[{idx}]", forbidden=forbidden)


def _inspect_lockfile_identities(
    root: Path,
) -> tuple[dict[tuple[str, str], str | None], dict[tuple[str, str], set[tuple[str, str]]]]:
    """Return `(sources, dep_edges)` from Cargo.lock and refuse ambiguous identities.

    Refuses duplicate `(name, version)` entries because Trivy's Cargo parser keys
    package IDs by `(name, version)` without source.
    """
    cargo_lock = root / "Cargo.lock"
    _require_regular_file(cargo_lock, "Cargo.lock")
    lock = _load_toml(cargo_lock, "Cargo.lock")
    packages = lock.get("package")
    if not isinstance(packages, list):
        raise ReleaseError("Cargo.lock: missing [[package]] entries")

    sources: dict[tuple[str, str], str | None] = {}
    versions_by_name: dict[str, list[str]] = {}
    raw_deps: dict[tuple[str, str], list[str]] = {}
    for entry in packages:
        if not isinstance(entry, dict):
            continue
        name = entry.get("name")
        ver = entry.get("version")
        if not isinstance(name, str) or not isinstance(ver, str):
            continue
        key = (name, ver)
        source = entry.get("source")
        if key in sources:
            raise ReleaseError(
                f"Cargo.lock has ambiguous duplicate (name, version) identity {name}@{ver} "
                f"(sources {sources[key]!r} and {source!r}); refusing to normalize SBOM"
            )
        sources[key] = source if isinstance(source, str) else None
        versions_by_name.setdefault(name, []).append(ver)
        deps = entry.get("dependencies")
        raw_deps[key] = [d for d in deps if isinstance(d, str)] if isinstance(deps, list) else []

    dep_edges: dict[tuple[str, str], set[tuple[str, str]]] = {}
    for src_key, dep_list in raw_deps.items():
        targets: set[tuple[str, str]] = set()
        for dep_spec in dep_list:
            parts = dep_spec.split()
            if not parts:
                continue
            dep_name = parts[0]
            if len(parts) >= 2:
                dep_ver = parts[1]
            else:
                matches = versions_by_name.get(dep_name, [])
                if len(matches) != 1:
                    raise ReleaseError(
                        f"Cargo.lock dependency {dep_spec!r} on {src_key[0]}@{src_key[1]} "
                        f"resolved to {len(matches)} package versions"
                    )
                dep_ver = matches[0]
            dst_key = (dep_name, dep_ver)
            if dst_key not in sources:
                raise ReleaseError(
                    f"Cargo.lock dependency {dep_name}@{dep_ver} on {src_key[0]}@{src_key[1]} "
                    "is missing from [[package]]"
                )
            targets.add(dst_key)
        dep_edges[src_key] = targets
    return sources, dep_edges


def normalize_sbom(
    sbom_path: Path,
    *,
    tag: str,
    version: str,
    commit: str,
    repo: str,
    timestamp: str,
    root: Path = ROOT,
    cargo_metadata: dict[str, Any] | None = None,
) -> int:
    """Validate and deterministically normalize Trivy's CycloneDX JSON in place."""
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
    utc_timestamp = _parse_utc_timestamp(timestamp)

    cargo_toml = root / "Cargo.toml"
    _require_regular_file(cargo_toml, str(cargo_toml))
    manifest = _load_toml(cargo_toml, str(cargo_toml))
    workspace_license = ((manifest.get("workspace") or {}).get("package") or {}).get("license")
    if not isinstance(workspace_license, str) or not workspace_license.strip():
        raise ReleaseError(f"{cargo_toml}: missing [workspace.package].license")

    member_paths = _workspace_member_map(root, manifest, cargo_metadata=cargo_metadata)
    lock_sources, lock_dep_edges = _inspect_lockfile_identities(root)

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
    root_component = metadata.get("component")
    if not isinstance(root_component, dict):
        raise ReleaseError("SBOM is missing metadata.component object")

    # Enforce a strict flat Cargo BOM top-level shape so no ref-bearing sections
    # (such as annotations, services, compositions, non-empty vulnerabilities,
    # etc.) or pedigree/nested component trees can retain stale or duplicate refs.
    unsupported_top = sorted(
        k
        for k in doc.keys()
        if k not in ALLOWED_TOP_LEVEL_BOM_KEYS
        and not (k == "vulnerabilities" and doc[k] == [])
    )
    if unsupported_top:
        raise ReleaseError(
            f"SBOM contains unsupported top-level section(s) {unsupported_top} outside flat Cargo SBOM shape"
        )
    # Recursively reject forbidden ref-bearing / nested structures everywhere
    # outside top-level metadata.component.bom-ref and components[i].bom-ref.
    nested_forbidden = frozenset({"bom-ref", "components", "pedigree", "services"})
    for key, value in metadata.items():
        if key == "component":
            continue
        if key in nested_forbidden:
            raise ReleaseError(f"SBOM metadata must not contain {key!r}")
        if key == "tools" and isinstance(value, dict) and set(value.keys()) <= {"components"}:
            # Allow CycloneDX 1.5+ metadata.tools.components list of flat tool objects,
            # while forbidding null/non-list components and nested forbidden keys.
            if "components" in value:
                tool_comps = value["components"]
                if not isinstance(tool_comps, list) or not all(isinstance(t, dict) for t in tool_comps):
                    raise ReleaseError("SBOM metadata.tools.components must be a list of objects")
                for tidx, tool_comp in enumerate(tool_comps):
                    _assert_no_forbidden_nested_keys(
                        tool_comp,
                        f"metadata.tools.components[{tidx}]",
                        forbidden=nested_forbidden,
                    )
            continue
        _assert_no_forbidden_nested_keys(value, f"metadata.{key}", forbidden=nested_forbidden)

    for key, value in root_component.items():
        if key == "bom-ref":
            continue
        if key in nested_forbidden:
            raise ReleaseError(f"SBOM metadata.component must not contain {key!r}")
        _assert_no_forbidden_nested_keys(value, f"metadata.component.{key}", forbidden=nested_forbidden)

    for idx, comp in enumerate(components):
        for key, value in comp.items():
            if key == "bom-ref":
                continue
            if key in nested_forbidden:
                raise ReleaseError(f"SBOM components[{idx}] must not contain {key!r}")
            _assert_no_forbidden_nested_keys(value, f"components[{idx}].{key}", forbidden=nested_forbidden)

    # Record input bom-ref namespace before rewriting so dangling input refs
    # cannot accidentally match a newly generated output bom-ref.
    input_refs: set[str] = set()
    ref_map: dict[str, str] = {}
    assigned_refs: set[str] = set()

    def _assign_ref(old_ref: Any, new_ref: str, label: str) -> str:
        if not isinstance(old_ref, str) or not old_ref:
            raise ReleaseError(f"SBOM component {label} is missing input bom-ref")
        if old_ref in input_refs:
            raise ReleaseError(f"SBOM input contains duplicate bom-ref {old_ref!r} on {label}")
        input_refs.add(old_ref)
        if not isinstance(new_ref, str) or not new_ref:
            raise ReleaseError(f"SBOM component {label} produced empty bom-ref")
        if new_ref in assigned_refs:
            raise ReleaseError(
                f"SBOM normalization produced duplicate bom-ref {new_ref!r} for {label}"
            )
        assigned_refs.add(new_ref)
        ref_map[old_ref] = new_ref
        return new_ref

    # GitHub PURL spec requires lowercase namespace and name.
    repo_purl = repo.lower()

    # Deterministic document-level serialNumber and commit timestamp.
    doc["serialNumber"] = (
        f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, f'https://github.com/{repo}/releases/tag/{tag}#{commit}/sbom')}"
    )
    metadata["timestamp"] = utc_timestamp

    # Deterministic root component bom-ref and metadata.
    new_root_ref = str(uuid.uuid5(uuid.NAMESPACE_URL, f"https://github.com/{repo}/tree/{commit}"))
    root_component["bom-ref"] = _assign_ref(
        root_component.get("bom-ref"), new_root_ref, "metadata.component"
    )
    root_component["type"] = root_component.get("type") or "application"
    root_component["name"] = "ferrum-alloy"
    root_component["version"] = version
    root_component["purl"] = f"pkg:github/{repo_purl}@{tag}"
    root_component["licenses"] = _cyclonedx_licenses(workspace_license)
    root_component["externalReferences"] = [
        {
            "type": "vcs",
            "url": f"https://github.com/{repo}/tree/{commit}",
        }
    ]
    root_component["properties"] = [
        {"name": "source:file", "value": "Cargo.lock"},
        {"name": "source:commit", "value": commit},
        {"name": "source:tag", "value": tag},
    ]

    # Deterministically rewrite lockfile application bom-ref, unpublished local
    # workspace crate PURLs, non-crates.io remote Cargo sources, and UUID bom-refs,
    # while verifying exact 1:1 Cargo.lock inventory parity.
    encoded_repo = urllib.parse.quote(repo, safe="/")
    lockfile_app_ref: str | None = None
    seen_lock_packages: set[tuple[str, str]] = set()
    pkg_bom_refs: dict[tuple[str, str], str] = {}
    for comp in components:
        props = comp.get("properties")
        if isinstance(props, list) and all(isinstance(p, dict) for p in props):
            comp["properties"] = sorted(
                props,
                key=lambda p: (str(p.get("name", "")), str(p.get("value", ""))),
            )

        old_ref = comp.get("bom-ref")
        comp_type = comp.get("type")
        comp_name = comp.get("name")
        comp_ver = comp.get("version")
        label = f"{comp_name!r}@{comp_ver!r}"

        if comp_type == "application" and comp_name == "Cargo.lock":
            if lockfile_app_ref is not None:
                raise ReleaseError("SBOM contains more than one Cargo.lock application component")
            new_ref = str(
                uuid.uuid5(uuid.NAMESPACE_URL, f"https://github.com/{repo}/blob/{commit}/Cargo.lock")
            )
            comp["bom-ref"] = _assign_ref(old_ref, new_ref, label)
            lockfile_app_ref = new_ref
            continue

        if comp_type != "library":
            raise ReleaseError(
                f"SBOM Cargo package component {label} has unsupported type {comp_type!r}, expected 'library'"
            )
        if not isinstance(comp_name, str) or not isinstance(comp_ver, str):
            raise ReleaseError(f"SBOM component {label} is missing string name/version")
        key = (comp_name, comp_ver)
        if key not in lock_sources:
            raise ReleaseError(
                f"SBOM component {comp_name}@{comp_ver} is not present in Cargo.lock"
            )
        if key in seen_lock_packages:
            raise ReleaseError(
                f"SBOM contains duplicate component entry for {comp_name}@{comp_ver}"
            )
        seen_lock_packages.add(key)

        source = lock_sources[key]
        if source is None:
            # Unpublished local workspace / path crate.
            member_rel = member_paths.get(key)
            if member_rel == ".":
                new_purl = f"pkg:github/{repo_purl}@{tag}"
                vcs_url = f"https://github.com/{repo}/tree/{commit}"
            elif member_rel is not None:
                encoded_subpath = _encode_path_segments(member_rel)
                new_purl = f"pkg:github/{repo_purl}@{tag}#{encoded_subpath}"
                vcs_url = f"https://github.com/{repo}/tree/{commit}/{encoded_subpath}"
            else:
                vcs_url = f"https://github.com/{repo}/tree/{commit}"
                new_purl = (
                    f"pkg:generic/{urllib.parse.quote(comp_name, safe='')}@{urllib.parse.quote(comp_ver, safe='')}"
                    f"?vcs_url={urllib.parse.quote(f'https://github.com/{encoded_repo}/tree/{commit}', safe='')}"
                )
            comp["purl"] = new_purl
            comp["externalReferences"] = [{"type": "vcs", "url": vcs_url}]
            assigned = _assign_ref(old_ref, new_purl, label)
            comp["bom-ref"] = assigned
            pkg_bom_refs[key] = assigned
            continue

        if source not in CRATES_IO_SOURCES:
            # Preserve non-crates.io source identity (git+... or alternate registry+...).
            encoded_name = urllib.parse.quote(comp_name, safe="")
            encoded_ver = urllib.parse.quote(comp_ver, safe="")
            if source.startswith("git+"):
                vcs_url = source.removeprefix("git+")
                new_purl = (
                    f"pkg:cargo/{encoded_name}@{encoded_ver}"
                    f"?vcs_url={urllib.parse.quote(source, safe='')}"
                )
                comp["externalReferences"] = [{"type": "vcs", "url": vcs_url}]
            else:
                reg_url = source.removeprefix("registry+").removeprefix("sparse+")
                new_purl = (
                    f"pkg:cargo/{encoded_name}@{encoded_ver}"
                    f"?repository_url={urllib.parse.quote(reg_url, safe='')}"
                )
            comp["purl"] = new_purl
            assigned = _assign_ref(old_ref, new_purl, label)
            comp["bom-ref"] = assigned
            pkg_bom_refs[key] = assigned
            continue

        # Crates.io package: require canonical pkg:cargo/<name>@<version> PURL.
        expected_cargo_purl = (
            f"pkg:cargo/{urllib.parse.quote(comp_name, safe='')}@{urllib.parse.quote(comp_ver, safe='')}"
        )
        if comp.get("purl") != expected_cargo_purl:
            raise ReleaseError(
                f"SBOM component {comp_name}@{comp_ver} has PURL {comp.get('purl')!r}, "
                f"expected {expected_cargo_purl!r}"
            )
        assigned = _assign_ref(old_ref, expected_cargo_purl, label)
        comp["bom-ref"] = assigned
        pkg_bom_refs[key] = assigned

    if lockfile_app_ref is None:
        raise ReleaseError("SBOM is missing the Cargo.lock application component")
    missing_from_sbom = sorted(set(lock_sources.keys()) - seen_lock_packages)
    if missing_from_sbom:
        sample = ", ".join(f"{n}@{v}" for n, v in missing_from_sbom[:5])
        raise ReleaseError(
            f"SBOM is missing {len(missing_from_sbom)} Cargo.lock package(s) (e.g. {sample})"
        )

    # Sort components deterministically (application entry first, then by name/version/bom-ref).
    components.sort(
        key=lambda c: (
            0 if c.get("type") == "application" else 1,
            str(c.get("name", "")),
            str(c.get("version", "")),
            str(c.get("bom-ref", "")),
        )
    )

    # Require a non-empty dependency graph covering root and Cargo.lock, validate
    # refs strictly in the input namespace BEFORE remapping, reject unknown keys,
    # preserve `provides`, and sort.
    dependencies = doc.get("dependencies")
    if not isinstance(dependencies, list) or not dependencies:
        raise ReleaseError("SBOM must contain a non-empty dependencies graph")
    normalized_deps: list[dict[str, Any]] = []
    seen_dep_refs: set[str] = set()
    for idx, dep in enumerate(dependencies):
        if not isinstance(dep, dict):
            raise ReleaseError(f"SBOM dependencies[{idx}] must be an object")
        unknown_keys = sorted(set(dep.keys()) - ALLOWED_DEPENDENCY_KEYS)
        if unknown_keys:
            raise ReleaseError(
                f"SBOM dependencies[{idx}] contains unsupported key(s): {unknown_keys}"
            )
        raw_ref = dep.get("ref")
        if not isinstance(raw_ref, str) or raw_ref not in input_refs:
            raise ReleaseError(
                f"SBOM dependencies[{idx}].ref {raw_ref!r} does not match any input component bom-ref"
            )
        mapped_ref = ref_map[raw_ref]
        if mapped_ref in seen_dep_refs:
            raise ReleaseError(f"SBOM dependencies contains duplicate ref {mapped_ref!r}")
        seen_dep_refs.add(mapped_ref)

        entry: dict[str, Any] = {"ref": mapped_ref}
        for edge_field in ("dependsOn", "provides"):
            if edge_field not in dep:
                continue
            edge_list = dep[edge_field]
            if not isinstance(edge_list, list) or not all(isinstance(item, str) for item in edge_list):
                raise ReleaseError(
                    f"SBOM dependencies[{idx}].{edge_field} must be a list of strings"
                )
            mapped_edges: list[str] = []
            for item in edge_list:
                if item not in input_refs:
                    raise ReleaseError(
                        f"SBOM dependencies[{idx}].{edge_field} references unknown input bom-ref {item!r}"
                    )
                mapped_edges.append(ref_map[item])
            entry[edge_field] = sorted(set(mapped_edges))
        normalized_deps.append(entry)
    if seen_dep_refs != assigned_refs:
        missing_rows = sorted(assigned_refs - seen_dep_refs)
        raise ReleaseError(
            f"SBOM dependencies graph is missing explicit row(s) for {len(missing_rows)} component(s) "
            f"(e.g. {missing_rows[0]!r})"
        )
    deps_by_ref = {entry["ref"]: set(entry.get("dependsOn") or []) for entry in normalized_deps}
    if deps_by_ref.get(new_root_ref, set()) != {lockfile_app_ref}:
        raise ReleaseError(
            "SBOM dependencies graph metadata.component must depend exclusively on Cargo.lock"
        )
    all_pkg_refs = set(pkg_bom_refs.values())
    lock_roots = deps_by_ref.get(lockfile_app_ref, set())
    if not lock_roots or not lock_roots.issubset(all_pkg_refs):
        raise ReleaseError(
            "SBOM dependencies graph Cargo.lock entry must depend on one or more Cargo packages only"
        )
    for src_key, src_ref in pkg_bom_refs.items():
        expected_targets = {pkg_bom_refs[dst_key] for dst_key in lock_dep_edges.get(src_key, set())}
        actual_targets = deps_by_ref.get(src_ref, set())
        if actual_targets != expected_targets:
            missing = sorted(expected_targets - actual_targets)
            extra = sorted(actual_targets - expected_targets)
            raise ReleaseError(
                f"SBOM dependencies graph mismatch for {src_key[0]}@{src_key[1]}: "
                f"missing={missing}, extra={extra}"
            )
    # Verify every locked package is reachable from Cargo.lock through the dependency graph.
    reachable: set[str] = set()
    walk: deque[str] = deque(lock_roots)
    while walk:
        node = walk.popleft()
        if node in reachable:
            continue
        reachable.add(node)
        for nxt in deps_by_ref.get(node, set()):
            if nxt not in reachable:
                walk.append(nxt)
    unreachable = sorted(all_pkg_refs - reachable)
    if unreachable:
        raise ReleaseError(
            f"SBOM dependencies graph has {len(unreachable)} package(s) unreachable from Cargo.lock "
            f"(e.g. {unreachable[0]!r})"
        )
    normalized_deps.sort(key=lambda d: str(d["ref"]))
    doc["dependencies"] = normalized_deps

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


class GhApiClient:
    """Thin GitHub REST wrapper backed by `gh api` and `gh release download`."""

    def request(
        self,
        method: str,
        endpoint: str,
        *,
        body: dict[str, Any] | None = None,
        paginate_slurp: bool = False,
        allow_404: bool = False,
    ) -> Any:
        cmd = ["gh", "api", "-X", method]
        if paginate_slurp:
            cmd.extend(["--paginate", "--slurp"])
        cmd.append(endpoint)
        stdin_text: str | None = None
        if body is not None:
            cmd.extend(["-H", "Content-Type: application/json", "--input", "-"])
            stdin_text = json.dumps(body)
        proc = subprocess.run(cmd, input=stdin_text, text=True, capture_output=True, check=False)
        if proc.returncode != 0:
            if allow_404 and "HTTP 404" in proc.stderr:
                return None
            detail = proc.stderr.strip() or proc.stdout.strip()
            raise ReleaseError(f"gh api {method} {endpoint} failed: {detail}")
        if not proc.stdout.strip():
            return None
        try:
            data = json.loads(proc.stdout)
        except json.JSONDecodeError as exc:
            raise ReleaseError(f"gh api {method} {endpoint} returned invalid JSON: {exc}") from None
        if paginate_slurp:
            flat: list[Any] = []
            if isinstance(data, list):
                for page in data:
                    if isinstance(page, list):
                        flat.extend(page)
            return flat
        return data

    def upload_asset(self, upload_url: str, path: Path) -> dict[str, Any]:
        base_url = upload_url.split("{", 1)[0]
        target = f"{base_url}?name={urllib.parse.quote(path.name, safe='')}"
        content_type = "application/json" if path.suffix == ".json" else "text/plain; charset=utf-8"
        cmd = [
            "gh",
            "api",
            "-X",
            "POST",
            "-H",
            f"Content-Type: {content_type}",
            "--input",
            str(path),
            target,
        ]
        proc = subprocess.run(cmd, text=True, capture_output=True, check=False)
        if proc.returncode != 0:
            detail = proc.stderr.strip() or proc.stdout.strip()
            raise ReleaseError(f"failed to upload release asset {path.name}: {detail}")
        try:
            data = json.loads(proc.stdout)
        except json.JSONDecodeError as exc:
            raise ReleaseError(f"asset upload for {path.name} returned invalid JSON: {exc}") from None
        if not isinstance(data, dict):
            raise ReleaseError(f"asset upload for {path.name} returned non-object response")
        return data

    def download_release_assets(self, repo: str, tag: str, dest: Path) -> None:
        proc = subprocess.run(
            ["gh", "release", "download", tag, "--repo", repo, "--dir", str(dest)],
            text=True,
            capture_output=True,
            check=False,
        )
        if proc.returncode != 0:
            detail = proc.stderr.strip() or proc.stdout.strip()
            raise ReleaseError(f"gh release download {tag} failed: {detail}")


def resolve_tag_commit(api: Any, repo: str, tag: str) -> str:
    """Resolve `refs/tags/<tag>` on GitHub, peeling annotated tags of any depth."""
    ref_obj = api.request("GET", f"repos/{repo}/git/ref/tags/{tag}")
    if not isinstance(ref_obj, dict) or ref_obj.get("ref") != f"refs/tags/{tag}":
        raise ReleaseError(f"exact remote tag ref refs/tags/{tag} not found")
    obj = ref_obj.get("object")
    if not isinstance(obj, dict):
        raise ReleaseError(f"malformed ref response for refs/tags/{tag}")
    obj_type = obj.get("type")
    obj_sha = obj.get("sha")
    seen: set[str] = set()
    while obj_type == "tag":
        if not isinstance(obj_sha, str) or not COMMIT_RE.fullmatch(obj_sha):
            raise ReleaseError(f"malformed annotated tag SHA {obj_sha!r} for {tag}")
        if obj_sha in seen:
            raise ReleaseError(f"cyclic annotated tag object detected at {obj_sha} for {tag}")
        seen.add(obj_sha)
        tag_obj = api.request("GET", f"repos/{repo}/git/tags/{obj_sha}")
        if not isinstance(tag_obj, dict) or not isinstance(tag_obj.get("object"), dict):
            raise ReleaseError(f"malformed git tag object response for {obj_sha}")
        obj_type = tag_obj["object"].get("type")
        obj_sha = tag_obj["object"].get("sha")
    if obj_type != "commit" or not isinstance(obj_sha, str) or not COMMIT_RE.fullmatch(obj_sha):
        raise ReleaseError(f"tag {tag} resolves to {obj_type!r} {obj_sha!r}, not a commit SHA")
    return obj_sha


def _verify_tag_commit(api: Any, repo: str, tag: str, expected_sha: str) -> None:
    actual = resolve_tag_commit(api, repo, tag)
    if actual != expected_sha:
        raise ReleaseError(
            f"remote tag {tag} resolves to {actual}, not {expected_sha}; refusing to publish release"
        )


NOTES_LINK_RE = re.compile(r"\]\((?![A-Za-z][A-Za-z0-9+.-]*:|#)([^)\s]+)\)")


def absolute_note_links(content: str, repo: str, tag: str, directory: str) -> str:
    """Point relative links at the files of the tag.

    The notes are a file in ``directory``, where relative links work. A release
    page has no directory, so GitHub resolves them against the wrong path.
    """

    def absolute(match: re.Match[str]) -> str:
        path, hash_mark, fragment = match.group(1).partition("#")
        target = posixpath.normpath(posixpath.join(directory, path))
        if target.startswith(("..", "/")):
            raise ReleaseError(f"release notes link leaves the repository: {match.group(1)}")
        return f"](https://github.com/{repo}/blob/{tag}/{target}{hash_mark}{fragment})"

    return NOTES_LINK_RE.sub(absolute, content)


def _resolve_release_notes(
    api: Any,
    repo: str,
    tag: str,
    expected_sha: str,
    notes_path: Path,
) -> str:
    if notes_path.is_symlink():
        raise ReleaseError(f"{notes_path} must be a regular file, not a symlink")
    if notes_path.exists():
        if not notes_path.is_file():
            raise ReleaseError(f"{notes_path} exists but is not a regular file")
        content = notes_path.read_text(encoding="utf-8")
        if not content.strip():
            raise ReleaseError(f"{notes_path} exists but is empty")
        return absolute_note_links(content, repo, tag, "docs/releases")
    generated = api.request(
        "POST",
        f"repos/{repo}/releases/generate-notes",
        body={"tag_name": tag, "target_commitish": expected_sha},
    )
    if not isinstance(generated, dict) or not isinstance(generated.get("body"), str):
        raise ReleaseError(f"GitHub generate-notes returned an unexpected response for {tag}")
    return generated["body"]


def _require_workflow_draft(
    api: Any,
    repo: str,
    draft_id: Any,
    tag: str,
    expected_sha: str,
) -> dict[str, Any]:
    """Re-fetch a draft by ID and confirm it is still owned by this `(tag, sha)` workflow."""
    fresh = api.request("GET", f"repos/{repo}/releases/{draft_id}")
    if not isinstance(fresh, dict):
        raise ReleaseError(f"draft release {draft_id} could not be reloaded")
    if fresh.get("draft") is not True:
        raise ReleaseError(
            f"release {draft_id} for {tag} is no longer a draft; refusing to mutate a published release"
        )
    if fresh.get("prerelease") is True:
        raise ReleaseError(
            f"draft release {draft_id} for {tag} is marked prerelease; refusing to publish stable tag {tag}"
        )
    if fresh.get("tag_name") != tag:
        raise ReleaseError(
            f"draft release {draft_id} targets {fresh.get('tag_name')!r}, not {tag!r}"
        )
    expected_marker = workflow_draft_marker(tag, expected_sha)
    body = fresh.get("body") or ""
    if not isinstance(body, str) or not body.startswith(expected_marker):
        raise ReleaseError(
            f"draft release {draft_id} for {tag} is not owned by this workflow run ({tag}@{expected_sha}); "
            "refusing to mutate it"
        )
    return fresh


def _verify_draft_assets_exact(draft: dict[str, Any], artifacts: list[Path]) -> None:
    """Require the refreshed draft's assets to be exactly `artifacts` with matching SHA-256."""
    expected_digests = {path.name: f"sha256:{sha256_file(path)}" for path in artifacts}
    raw_assets = draft.get("assets") or []
    if not isinstance(raw_assets, list):
        raise ReleaseError("draft release has malformed assets field")

    seen: dict[str, dict[str, Any]] = {}
    for asset in raw_assets:
        if not isinstance(asset, dict):
            raise ReleaseError("draft release contains malformed asset entry")
        name = asset.get("name")
        if not isinstance(name, str) or name in seen:
            raise ReleaseError(f"draft release contains duplicate or unnamed asset {name!r}")
        seen[name] = asset

    if set(seen) != set(expected_digests):
        raise ReleaseError(
            f"draft release assets {sorted(seen)} do not match expected {sorted(expected_digests)}; "
            "refusing to publish"
        )

    for name, expected_digest in expected_digests.items():
        asset = seen[name]
        if asset.get("state") != "uploaded":
            raise ReleaseError(
                f"draft release asset {name} is in state {asset.get('state')!r}, expected 'uploaded'"
            )
        if asset.get("digest") != expected_digest:
            raise ReleaseError(
                f"draft release asset {name} digest {asset.get('digest')!r} does not match {expected_digest!r}"
            )


def _reconcile_draft_assets(
    api: Any,
    repo: str,
    draft_id: Any,
    tag: str,
    expected_sha: str,
    artifacts: list[Path],
) -> None:
    expected_digests = {path.name: f"sha256:{sha256_file(path)}" for path in artifacts}
    verified_names: set[str] = set()

    fresh_draft = _require_workflow_draft(api, repo, draft_id, tag, expected_sha)
    for asset in fresh_draft.get("assets") or []:
        if not isinstance(asset, dict):
            continue
        name = asset.get("name")
        asset_id = asset.get("id")
        state = asset.get("state")
        digest = asset.get("digest")
        if (
            isinstance(name, str)
            and name in expected_digests
            and name not in verified_names
            and state == "uploaded"
            and digest == expected_digests[name]
        ):
            verified_names.add(name)
            continue
        if asset_id is None:
            raise ReleaseError(f"draft asset {name!r} is missing an id for cleanup")
        _require_workflow_draft(api, repo, draft_id, tag, expected_sha)
        api.request("DELETE", f"repos/{repo}/releases/assets/{asset_id}")

    for path in artifacts:
        if path.name in verified_names:
            continue
        fresh_draft = _require_workflow_draft(api, repo, draft_id, tag, expected_sha)
        upload_url = fresh_draft.get("upload_url")
        if not isinstance(upload_url, str) or not upload_url:
            raise ReleaseError("draft release is missing upload_url")
        uploaded = api.upload_asset(upload_url, path)
        if uploaded.get("state") != "uploaded":
            raise ReleaseError(
                f"uploaded draft asset {path.name} is in unexpected state {uploaded.get('state')!r}"
            )
        digest = uploaded.get("digest")
        if digest is not None and digest != expected_digests[path.name]:
            raise ReleaseError(
                f"uploaded draft asset {path.name} digest {digest!r} != {expected_digests[path.name]!r}"
            )


def _should_make_latest(tag: str, all_releases: list[Any]) -> str:
    """Return 'false' if a higher published stable SemVer release exists, else 'true'."""
    current = parse_semver_tag(tag)
    if current is None:
        return "false"
    for rel in all_releases:
        if not isinstance(rel, dict) or rel.get("draft") is True or rel.get("prerelease") is True:
            continue
        other_tag = rel.get("tag_name")
        if not isinstance(other_tag, str):
            continue
        other = parse_semver_tag(other_tag, allow_build_metadata=True)
        if other is not None and other > current:
            return "false"
    return "true"


def _verify_published_release_assets(
    api: Any,
    repo: str,
    tag: str,
    sbom_path: Path,
    sums_path: Path,
) -> None:
    published = api.request("GET", f"repos/{repo}/releases/tags/{tag}")
    if not isinstance(published, dict) or published.get("draft") is True:
        raise ReleaseError(f"published release for {tag} could not be verified after publication")
    if published.get("prerelease") is True:
        raise ReleaseError(f"published release for stable tag {tag} is marked prerelease")
    with tempfile.TemporaryDirectory(prefix="verify-release-") as tmp_dir:
        dest = Path(tmp_dir)
        if published.get("assets"):
            api.download_release_assets(repo, tag, dest)
        check_release_assets(sbom_path, sums_path, dest)


def _finalize_workflow_draft(
    client: Any,
    *,
    repo: str,
    draft_id: Any,
    tag: str,
    expected_sha: str,
    final_body: str,
    sbom_path: Path,
    sums_path: Path,
) -> None:
    """Reconcile assets, verify tag, refresh `make_latest`, verify draft + assets before PATCH.

    Workflow runs are serialized repository-wide via the `release-publish`
    concurrency group. GitHub's Releases REST API does not support
    compare-and-swap preconditions across GET, DELETE, and PATCH, so concurrent
    out-of-band external/manual publishers between the final reads and PATCH
    cannot be made atomic; this narrows the window as far as the REST API allows
    and verifies the published tag, prerelease flag, and assets immediately
    afterward.
    """
    artifacts = [sbom_path, sums_path]
    _reconcile_draft_assets(client, repo, draft_id, tag, expected_sha, artifacts)
    # Resolve the tag first, then refresh the published release list so
    # `make_latest` reflects any higher release published before/during tag
    # resolution, then verify draft ownership and exact assets immediately
    # prior to publishing.
    _verify_tag_commit(client, repo, tag, expected_sha)
    fresh_releases = client.request("GET", f"repos/{repo}/releases", paginate_slurp=True) or []
    make_latest = _should_make_latest(tag, fresh_releases)
    final_draft = _require_workflow_draft(client, repo, draft_id, tag, expected_sha)
    _verify_draft_assets_exact(final_draft, artifacts)
    client.request(
        "PATCH",
        f"repos/{repo}/releases/{draft_id}",
        body={
            "draft": False,
            "prerelease": False,
            "tag_name": tag,
            "name": tag,
            "body": final_body,
            "make_latest": make_latest,
        },
    )
    _verify_tag_commit(client, repo, tag, expected_sha)
    _verify_published_release_assets(client, repo, tag, sbom_path, sums_path)


def _verify_existing_published(
    client: Any,
    repo: str,
    tag: str,
    expected_sha: str,
    sbom_path: Path,
    sums_path: Path,
    published: dict[str, Any],
) -> None:
    if published.get("draft") is True:
        raise ReleaseError(f"expected published release for {tag}, got draft")
    if published.get("prerelease") is True:
        raise ReleaseError(f"existing release for stable tag {tag} is marked prerelease")
    _verify_tag_commit(client, repo, tag, expected_sha)
    with tempfile.TemporaryDirectory(prefix="existing-release-") as tmp_dir:
        dest = Path(tmp_dir)
        if published.get("assets"):
            client.download_release_assets(repo, tag, dest)
        check_release_assets(sbom_path, sums_path, dest)


def publish_release(
    *,
    repo: str,
    tag: str,
    expected_sha: str,
    sbom_path: Path,
    sums_path: Path,
    notes_path: Path,
    api: Any | None = None,
) -> str:
    """Idempotently publish a GitHub Release with SBOM and SHA256SUMS."""
    if not REPO_RE.fullmatch(repo):
        raise ReleaseError(f"repo {repo!r} is not a valid owner/name repository slug")
    if not TAG_RE.fullmatch(tag):
        raise ReleaseError(f"tag {tag!r} is not a strict vX.Y.Z tag")
    if not COMMIT_RE.fullmatch(expected_sha):
        raise ReleaseError(f"sha {expected_sha!r} is not a 40-char lowercase hex SHA")
    if sbom_path.name != sbom_filename(tag):
        raise ReleaseError(f"SBOM file must be named {sbom_filename(tag)!r}, got {sbom_path.name!r}")
    if sums_path.name != "SHA256SUMS":
        raise ReleaseError(f"checksum file must be named 'SHA256SUMS', got {sums_path.name!r}")
    if sbom_path.parent.resolve() != sums_path.parent.resolve():
        raise ReleaseError("SBOM and SHA256SUMS must live in the same verified artifact directory")
    verify_sums(sbom_path.parent, tag)

    client = GhApiClient() if api is None else api

    # 1. Check whether a published release already exists for this tag.
    published = client.request("GET", f"repos/{repo}/releases/tags/{tag}", allow_404=True)
    if published is not None:
        _verify_existing_published(client, repo, tag, expected_sha, sbom_path, sums_path, published)
        return "verified-existing"

    # 2. Prepare notes (fail early on empty/symlink notes before creating a draft).
    final_body = _resolve_release_notes(client, repo, tag, expected_sha, notes_path)

    # 3. Inspect all releases for an already-published release or existing drafts targeting this tag.
    all_releases = client.request("GET", f"repos/{repo}/releases", paginate_slurp=True) or []
    existing_published = [
        rel
        for rel in all_releases
        if isinstance(rel, dict) and rel.get("draft") is not True and rel.get("tag_name") == tag
    ]
    if existing_published:
        _verify_existing_published(
            client, repo, tag, expected_sha, sbom_path, sums_path, existing_published[0]
        )
        return "verified-existing"

    drafts = [
        rel
        for rel in all_releases
        if isinstance(rel, dict) and rel.get("draft") is True and rel.get("tag_name") == tag
    ]
    if len(drafts) > 1:
        raise ReleaseError(f"multiple draft releases already target {tag}; clean them up before re-running")

    if len(drafts) == 1:
        draft_id = drafts[0].get("id")
        if draft_id is None:
            raise ReleaseError(f"draft release for {tag} is missing an id")
        _require_workflow_draft(client, repo, draft_id, tag, expected_sha)
        _verify_tag_commit(client, repo, tag, expected_sha)
        _finalize_workflow_draft(
            client,
            repo=repo,
            draft_id=draft_id,
            tag=tag,
            expected_sha=expected_sha,
            final_body=final_body,
            sbom_path=sbom_path,
            sums_path=sums_path,
        )
        return "resumed-draft"

    # 4. Create a workflow-owned draft, reconcile assets, and publish.
    _verify_tag_commit(client, repo, tag, expected_sha)
    try:
        draft = client.request(
            "POST",
            f"repos/{repo}/releases",
            body={
                "tag_name": tag,
                "name": tag,
                "body": f"{workflow_draft_marker(tag, expected_sha)}\n{final_body}",
                "draft": True,
            },
        )
    except ReleaseError as post_exc:
        winner = client.request("GET", f"repos/{repo}/releases/tags/{tag}", allow_404=True)
        if isinstance(winner, dict):
            _verify_existing_published(client, repo, tag, expected_sha, sbom_path, sums_path, winner)
            return "verified-existing"
        raise post_exc
    if not isinstance(draft, dict) or draft.get("id") is None:
        raise ReleaseError(f"failed to create workflow draft release for {tag}")
    _finalize_workflow_draft(
        client,
        repo=repo,
        draft_id=draft["id"],
        tag=tag,
        expected_sha=expected_sha,
        final_body=final_body,
        sbom_path=sbom_path,
        sums_path=sums_path,
    )
    return "created"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    tag_cmd = sub.add_parser("tag", help="verify tag matches Cargo.toml, workspace crates, and Cargo.lock")
    tag_cmd.add_argument("--tag", required=True)
    tag_cmd.add_argument("--root", type=Path, default=ROOT)
    tag_cmd.add_argument("--metadata", type=Path, default=None)

    norm_cmd = sub.add_parser("normalize-sbom", help="validate and deterministically normalize CycloneDX SBOM")
    norm_cmd.add_argument("--input", type=Path, required=True)
    norm_cmd.add_argument("--tag", required=True)
    norm_cmd.add_argument("--version", required=True)
    norm_cmd.add_argument("--commit", required=True)
    norm_cmd.add_argument("--repo", required=True)
    norm_cmd.add_argument("--timestamp", required=True)
    norm_cmd.add_argument("--root", type=Path, default=ROOT)
    norm_cmd.add_argument("--metadata", type=Path, default=None)

    sums_cmd = sub.add_parser("verify-sums", help="verify release-sbom directory contents and SHA256SUMS")
    sums_cmd.add_argument("--dir", type=Path, required=True)
    sums_cmd.add_argument("--tag", required=True)

    assets_cmd = sub.add_parser("release-assets", help="compare existing release assets with this run's files")
    assets_cmd.add_argument("--sbom", type=Path, required=True)
    assets_cmd.add_argument("--sums", type=Path, required=True)
    assets_cmd.add_argument("--downloaded", type=Path, required=True)

    pub_cmd = sub.add_parser("publish", help="idempotently publish the GitHub Release for a validated tag")
    pub_cmd.add_argument("--repo", required=True)
    pub_cmd.add_argument("--tag", required=True)
    pub_cmd.add_argument("--sha", required=True)
    pub_cmd.add_argument("--sbom", type=Path, required=True)
    pub_cmd.add_argument("--sums", type=Path, required=True)
    pub_cmd.add_argument("--notes", type=Path, required=True)

    args = parser.parse_args(argv)

    try:
        if args.command == "tag":
            meta = _load_cargo_metadata(args.metadata) if args.metadata is not None else None
            print(validate_tag(args.tag, args.root, cargo_metadata=meta))
        elif args.command == "normalize-sbom":
            meta = _load_cargo_metadata(args.metadata) if args.metadata is not None else None
            count = normalize_sbom(
                args.input,
                tag=args.tag,
                version=args.version,
                commit=args.commit,
                repo=args.repo,
                timestamp=args.timestamp,
                root=args.root,
                cargo_metadata=meta,
            )
            print(f"ok: CycloneDX SBOM normalized ({count} components)")
        elif args.command == "verify-sums":
            digest = verify_sums(args.dir, args.tag)
            print(f"ok: {sbom_filename(args.tag)} sha256={digest}")
        elif args.command == "release-assets":
            matched = check_release_assets(args.sbom, args.sums, args.downloaded)
            print(f"ok: existing release assets match ({', '.join(matched)})")
        elif args.command == "publish":
            outcome = publish_release(
                repo=args.repo,
                tag=args.tag,
                expected_sha=args.sha,
                sbom_path=args.sbom,
                sums_path=args.sums,
                notes_path=args.notes,
            )
            print(f"ok: GitHub Release {args.tag} ({outcome})")
    except ReleaseError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
