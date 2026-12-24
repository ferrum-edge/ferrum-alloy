"""Tests for ci/release_check.py and .github/workflows/release.yml contracts.

Run: python3 -I -m unittest discover -s ci/tests -p 'test_*.py' -v
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from typing import Any

REPO = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO / "ci"))

import release_check  # noqa: E402

WORKFLOW = REPO / ".github/workflows/release.yml"
PINNED_ACTION = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_./-]+)?@[0-9a-f]{40}$")


def parse_workflow_yaml(text: str) -> dict[str, Any]:
    """Parse YAML using a real spec-compliant parser (PyYAML, Ruby Psych, or yq)."""
    try:
        import yaml  # type: ignore[import-not-found]

        loaded = yaml.safe_load(text)
        if not isinstance(loaded, dict):
            raise AssertionError("workflow YAML did not parse to a mapping")
        return loaded
    except ModuleNotFoundError:
        pass

    if shutil.which("ruby"):
        proc = subprocess.run(
            [
                "ruby",
                "-ryaml",
                "-rjson",
                "-e",
                "puts JSON.generate(YAML.safe_load(STDIN.read, permitted_classes: [], aliases: true))",
            ],
            input=text,
            text=True,
            capture_output=True,
            check=False,
        )
        if proc.returncode != 0:
            raise AssertionError(f"ruby YAML parse failed: {proc.stderr}")
        loaded = json.loads(proc.stdout)
        if not isinstance(loaded, dict):
            raise AssertionError("workflow YAML did not parse to a mapping")
        return loaded

    if shutil.which("yq"):
        proc = subprocess.run(
            ["yq", "-o=json", "."],
            input=text,
            text=True,
            capture_output=True,
            check=False,
        )
        if proc.returncode != 0:
            raise AssertionError(f"yq YAML parse failed: {proc.stderr}")
        loaded = json.loads(proc.stdout)
        if not isinstance(loaded, dict):
            raise AssertionError("workflow YAML did not parse to a mapping")
        return loaded

    raise RuntimeError("No real YAML parser (PyYAML, ruby, or yq) available")


def collect_step_fields(workflow_doc: dict[str, Any], field: str) -> list[str]:
    values: list[str] = []
    for job in (workflow_doc.get("jobs") or {}).values():
        if not isinstance(job, dict):
            continue
        for step in job.get("steps") or []:
            if isinstance(step, dict) and field in step and step[field] is not None:
                values.append(str(step[field]))
    return values


def active_shell_lines(script: str) -> list[str]:
    """Return non-empty, non-comment logical commands using POSIX `\\<newline>` removal."""
    commands: list[str] = []
    current = ""
    for raw in script.splitlines():
        if not current:
            stripped = raw.strip()
            if not stripped or stripped.startswith("#"):
                continue
        trailing_backslashes = len(raw) - len(raw.rstrip("\\"))
        if trailing_backslashes % 2 == 1:
            current += raw[:-1]
        else:
            current += raw
            commands.append(" ".join(current.split()))
            current = ""
    if current:
        commands.append(" ".join(current.split()))
    return commands


def make_workspace(
    root: Path,
    *,
    version: str = "1.2.3",
    dep_path: str = "crates/ferrum-alloy",
    dep_version: str | None = None,
    extra_ws_deps: str = "",
    members: list[str] | None = None,
    exclude: list[str] | None = None,
    crate_version_line: str = "version.workspace = true",
    lock_version: str | None = None,
    license_id: str = "PolyForm-Noncommercial-1.0.0",
    create_lock: bool = True,
) -> None:
    dep_ver = version if dep_version is None else dep_version
    lock_ver = version if lock_version is None else lock_version
    member_list = members if members is not None else ["crates/ferrum-alloy", "crates/ferrum-alloy-cli", "examples/minimal"]
    exclude_toml = "" if exclude is None else f"exclude = {json.dumps(exclude)}\n"
    (root / "Cargo.toml").write_text(
        f"""
[workspace]
members = {json.dumps(member_list)}
{exclude_toml}
[workspace.package]
version = "{version}"
license = "{license_id}"

[workspace.dependencies]
ferrum-alloy = {{ path = "{dep_path}", version = "{dep_ver}" }}
{extra_ws_deps}
""".lstrip(),
        encoding="utf-8",
    )
    for crate_name in ("ferrum-alloy", "ferrum-alloy-cli"):
        crate_dir = root / "crates" / crate_name
        crate_dir.mkdir(parents=True, exist_ok=True)
        (crate_dir / "Cargo.toml").write_text(
            f'[package]\nname = "{crate_name}"\n{crate_version_line}\n',
            encoding="utf-8",
        )
    example_dir = root / "examples" / "minimal"
    example_dir.mkdir(parents=True, exist_ok=True)
    (example_dir / "Cargo.toml").write_text(
        f'[package]\nname = "example-minimal"\nversion = "{version}"\n',
        encoding="utf-8",
    )
    if create_lock:
        (root / "Cargo.lock").write_text(
            f"""
version = 4

[[package]]
name = "ferrum-alloy"
version = "{lock_ver}"
dependencies = [
 "serde",
]

[[package]]
name = "ferrum-alloy-cli"
version = "{lock_ver}"
dependencies = [
 "ferrum-alloy",
]

[[package]]
name = "example-minimal"
version = "{lock_ver}"
dependencies = [
 "ferrum-alloy",
]

[[package]]
name = "serde"
version = "1.0.229"
source = "registry+https://github.com/rust-lang/crates.io-index"
""".lstrip(),
            encoding="utf-8",
        )


def sample_trivy_sbom(
    *,
    serial: str = "urn:uuid:00000000-0000-0000-0000-000000000001",
    timestamp: str = "2026-12-05T00:00:00+00:00",
    root_ref: str = "11111111-1111-1111-1111-111111111111",
    lock_ref: str = "22222222-2222-2222-2222-222222222222",
    reverse_order: bool = False,
) -> dict[str, Any]:
    comps: list[dict[str, Any]] = [
        {
            "bom-ref": lock_ref,
            "type": "application",
            "name": "Cargo.lock",
            "properties": [
                {"name": "aquasecurity:trivy:Type", "value": "cargo"},
                {"name": "aquasecurity:trivy:Class", "value": "lang-pkgs"},
            ],
        },
        {
            "bom-ref": "pkg:cargo/ferrum-alloy-cli@1.2.3",
            "type": "library",
            "name": "ferrum-alloy-cli",
            "version": "1.2.3",
            "purl": "pkg:cargo/ferrum-alloy-cli@1.2.3",
        },
        {
            "bom-ref": "pkg:cargo/ferrum-alloy@1.2.3",
            "type": "library",
            "name": "ferrum-alloy",
            "version": "1.2.3",
            "purl": "pkg:cargo/ferrum-alloy@1.2.3",
        },
        {
            "bom-ref": "pkg:cargo/example-minimal@1.2.3",
            "type": "library",
            "name": "example-minimal",
            "version": "1.2.3",
            "purl": "pkg:cargo/example-minimal@1.2.3",
        },
        {
            "bom-ref": "pkg:cargo/serde@1.0.229",
            "type": "library",
            "name": "serde",
            "version": "1.0.229",
            "purl": "pkg:cargo/serde@1.0.229",
        },
    ]
    deps: list[dict[str, Any]] = [
        {"ref": root_ref, "dependsOn": [lock_ref]},
        {
            "ref": lock_ref,
            "dependsOn": [
                "pkg:cargo/serde@1.0.229",
                "pkg:cargo/ferrum-alloy@1.2.3",
                "pkg:cargo/ferrum-alloy-cli@1.2.3",
                "pkg:cargo/example-minimal@1.2.3",
            ],
        },
        {
            "ref": "pkg:cargo/ferrum-alloy-cli@1.2.3",
            "dependsOn": ["pkg:cargo/ferrum-alloy@1.2.3"],
            "provides": ["pkg:cargo/ferrum-alloy@1.2.3"],
        },
        {"ref": "pkg:cargo/ferrum-alloy@1.2.3", "dependsOn": ["pkg:cargo/serde@1.0.229"]},
        {"ref": "pkg:cargo/example-minimal@1.2.3", "dependsOn": ["pkg:cargo/ferrum-alloy@1.2.3"]},
        {"ref": "pkg:cargo/serde@1.0.229"},
    ]
    if reverse_order:
        comps = list(reversed(comps))
        deps = list(reversed(deps))
        for d in deps:
            if "dependsOn" in d:
                d["dependsOn"] = list(reversed(d["dependsOn"]))
    return {
        "$schema": "http://cyclonedx.org/schema/bom-1.7.schema.json",
        "bomFormat": "CycloneDX",
        "specVersion": "1.7",
        "serialNumber": serial,
        "version": 1,
        "metadata": {
            "timestamp": timestamp,
            "component": {
                "bom-ref": root_ref,
                "type": "application",
                "name": "Cargo.lock",
                "properties": [
                    {"name": "aquasecurity:trivy:SchemaVersion", "value": "2"},
                ],
            },
        },
        "components": comps,
        "dependencies": deps,
        "vulnerabilities": [],
    }


class FakeGitHubApi:
    """In-memory GitHub REST fake exercising all publish_release branches."""

    def __init__(self, repo: str, tag: str, commit_sha: str, *, nested_tag_hops: int = 1) -> None:
        self.repo = repo
        self.tag = tag
        self.tag_objects: dict[str, dict[str, Any]] = {}
        self.ref_response: Any = None
        self.set_tag_target(commit_sha, nested_hops=nested_tag_hops)

        self.releases: list[dict[str, Any]] = []
        self.asset_blobs: dict[int, bytes] = {}
        self._next_release_id = 100
        self._next_asset_id = 500
        self.calls: list[tuple[str, str]] = []
        self.patch_bodies: list[dict[str, Any]] = []
        self.on_before_list_releases: Any = None
        self.on_after_list_releases: Any = None
        self.on_post_release: Any = None
        self.on_after_upload: Any = None
        self.on_tag_lookup: Any = None
        self.on_after_patch: Any = None
        self._tag_lookup_count = 0

    def set_tag_target(self, commit_sha: str, *, nested_hops: int = 1) -> None:
        self.tag_objects.clear()
        current_type = "commit"
        current_sha = commit_sha
        for idx in range(nested_hops):
            tag_sha = f"{idx + 1:040x}"
            self.tag_objects[tag_sha] = {
                "sha": tag_sha,
                "object": {"type": current_type, "sha": current_sha},
            }
            current_type = "tag"
            current_sha = tag_sha
        self.ref_response = {
            "ref": f"refs/tags/{self.tag}",
            "object": {"type": current_type, "sha": current_sha},
        }

    def request(
        self,
        method: str,
        endpoint: str,
        *,
        body: dict[str, Any] | None = None,
        paginate_slurp: bool = False,
        allow_404: bool = False,
    ) -> Any:
        self.calls.append((method, endpoint))
        prefix = f"repos/{self.repo}/"
        assert endpoint.startswith(prefix), endpoint
        path = endpoint[len(prefix) :]

        if method == "GET" and path == f"git/ref/tags/{self.tag}":
            self._tag_lookup_count += 1
            if self.on_tag_lookup is not None:
                self.on_tag_lookup(self, self._tag_lookup_count)
            return self.ref_response

        if method == "GET" and path.startswith("git/tags/"):
            sha = path.removeprefix("git/tags/")
            if sha not in self.tag_objects:
                raise release_check.ReleaseError(f"missing tag object {sha}")
            return self.tag_objects[sha]

        if method == "GET" and path == f"releases/tags/{self.tag}":
            for rel in self.releases:
                if not rel["draft"] and rel["tag_name"] == self.tag:
                    return dict(rel, assets=list(rel["assets"]))
            if allow_404:
                return None
            raise release_check.ReleaseError("HTTP 404")

        if method == "GET" and path == "releases":
            if self.on_before_list_releases is not None:
                cb = self.on_before_list_releases
                self.on_before_list_releases = None
                cb(self)
            snapshot = [dict(r, assets=list(r["assets"])) for r in self.releases]
            if self.on_after_list_releases is not None:
                cb = self.on_after_list_releases
                self.on_after_list_releases = None
                cb(self)
            return snapshot

        if method == "GET" and re.fullmatch(r"releases/\d+", path):
            rel_id = int(path.removeprefix("releases/"))
            for rel in self.releases:
                if rel["id"] == rel_id:
                    return dict(rel, assets=list(rel["assets"]))
            raise release_check.ReleaseError(f"release {rel_id} not found")

        if method == "POST" and path == "releases/generate-notes":
            assert body is not None
            return {"name": body["tag_name"], "body": f"## Generated notes for {body['tag_name']}\n"}

        if method == "POST" and path == "releases":
            assert body is not None
            if self.on_post_release is not None:
                cb = self.on_post_release
                self.on_post_release = None
                cb(self, body)
            rel_id = self._next_release_id
            self._next_release_id += 1
            rel = {
                "id": rel_id,
                "tag_name": body["tag_name"],
                "name": body["name"],
                "body": body["body"],
                "draft": bool(body["draft"]),
                "prerelease": False,
                "upload_url": f"https://uploads.github.com/repos/{self.repo}/releases/{rel_id}/assets{{?name,label}}",
                "assets": [],
            }
            self.releases.append(rel)
            return dict(rel, assets=[])

        if method == "PATCH" and path.startswith("releases/"):
            rel_id = int(path.removeprefix("releases/"))
            assert body is not None
            self.patch_bodies.append(dict(body))
            for rel in self.releases:
                if rel["id"] == rel_id:
                    rel.update(body)
                    if self.on_after_patch is not None:
                        cb = self.on_after_patch
                        self.on_after_patch = None
                        cb(self)
                    return dict(rel, assets=list(rel["assets"]))
            raise release_check.ReleaseError(f"release {rel_id} not found")

        if method == "DELETE" and path.startswith("releases/assets/"):
            asset_id = int(path.removeprefix("releases/assets/"))
            for rel in self.releases:
                rel["assets"] = [a for a in rel["assets"] if a["id"] != asset_id]
            self.asset_blobs.pop(asset_id, None)
            return None

        raise AssertionError(f"unexpected API request: {method} {endpoint}")

    def upload_asset(self, upload_url: str, path: Path) -> dict[str, Any]:
        self.calls.append(("UPLOAD", path.name))
        match = re.search(r"/releases/(\d+)/assets", upload_url)
        assert match is not None
        rel_id = int(match.group(1))
        rel = next(r for r in self.releases if r["id"] == rel_id)
        data = path.read_bytes()
        asset_id = self._next_asset_id
        self._next_asset_id += 1
        asset = {
            "id": asset_id,
            "name": path.name,
            "state": "uploaded",
            "digest": f"sha256:{hashlib.sha256(data).hexdigest()}",
        }
        rel["assets"].append(asset)
        self.asset_blobs[asset_id] = data
        if self.on_after_upload is not None:
            self.on_after_upload(self, path.name)
        return asset

    def download_release_assets(self, repo: str, tag: str, dest: Path) -> None:
        self.calls.append(("DOWNLOAD", tag))
        rel = next(r for r in self.releases if not r["draft"] and r["tag_name"] == tag)
        for asset in rel["assets"]:
            (dest / asset["name"]).write_bytes(self.asset_blobs[asset["id"]])


class ReleaseCheckTagTests(unittest.TestCase):
    def test_repository_manifest_matches_its_own_version_tag(self):
        cargo = tomllib.loads((REPO / "Cargo.toml").read_text(encoding="utf-8"))
        version = cargo["workspace"]["package"]["version"]
        self.assertEqual(release_check.validate_tag(f"v{version}", REPO), version)

    def test_tag_validation_rejects_malformed_and_mismatched_tags(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            self.assertEqual(release_check.validate_tag("v1.2.3", root), "1.2.3")
            for bad in (
                "1.2.3",
                "v1.2.4",
                "v01.2.3",
                "v1.2.3-rc.1",
                "v1.2.3+build",
                "v1.2.3;id",
                "v1.2.3/../x",
                "",
            ):
                with self.subTest(tag=bad):
                    with self.assertRaises(release_check.ReleaseError):
                        release_check.validate_tag(bad, root)

    def test_cargo_workspace_member_discovery_exclusions_and_unused_ws_deps(self):
        # 1. `./crates/ferrum-alloy` dependency with stale version must be caught.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", dep_path="./crates/ferrum-alloy", dep_version="1.2.2")
            with self.assertRaisesRegex(release_check.ReleaseError, "workspace.dependencies"):
                release_check.validate_tag("v1.2.3", root)

        # 2. Descendant under `exclude` reached via glob `crates/*/*` is genuinely excluded.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/*", "crates/*/*"],
                exclude=["crates/excluded-group"],
            )
            nested = root / "crates" / "excluded-group" / "subcrate"
            nested.mkdir(parents=True)
            (nested / "Cargo.toml").write_text('[package]\nname = "sub"\nversion = "0.1.0"\n', encoding="utf-8")
            # Would fail on `version = "0.1.0"` if descendant exclusion did not work.
            self.assertEqual(release_check.validate_tag("v1.2.3", root), "1.2.3")

        # 3. Literal member prefix overrides `exclude` for its implicit child path dep.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/ferrum-alloy"],
                exclude=["crates/ferrum-alloy/child"],
            )
            (root / "crates" / "ferrum-alloy" / "Cargo.toml").write_text(
                '[package]\nname = "ferrum-alloy"\nversion.workspace = true\n\n'
                '[dependencies]\nchild-crate = { path = "child" }\n',
                encoding="utf-8",
            )
            child = root / "crates" / "ferrum-alloy" / "child"
            child.mkdir(parents=True)
            (child / "Cargo.toml").write_text(
                '[package]\nname = "child-crate"\nversion = "1.2.3"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "ferrum-alloy/child/Cargo.toml.*version.workspace"):
                release_check.validate_tag("v1.2.3", root)

        # 4. Unused `[workspace.dependencies]` in-tree crate is NOT treated as a workspace member,
        #    while a member inheriting it via `workspace = true` DOES discover and validate it.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/ferrum-alloy"],
                extra_ws_deps='unused-crate = { path = "crates/unused-crate", version = "1.2.3" }\n',
            )
            unused = root / "crates" / "unused-crate"
            unused.mkdir(parents=True)
            # Not inheriting workspace version and absent from Cargo.lock — ignored while unused!
            (unused / "Cargo.toml").write_text(
                '[package]\nname = "unused-crate"\nversion = "0.0.1"\n',
                encoding="utf-8",
            )
            self.assertEqual(release_check.validate_tag("v1.2.3", root), "1.2.3")

            # Once ferrum-alloy actually inherits `unused-crate = { workspace = true }`, it IS validated.
            (root / "crates" / "ferrum-alloy" / "Cargo.toml").write_text(
                '[package]\nname = "ferrum-alloy"\nversion.workspace = true\n\n'
                '[dependencies]\nunused-crate = { workspace = true }\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "unused-crate/Cargo.toml.*version.workspace"):
                release_check.validate_tag("v1.2.3", root)

        # 5. Strict boolean `version.workspace = 1` rejected.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", crate_version_line="version.workspace = 1")
            with self.assertRaisesRegex(release_check.ReleaseError, "version.workspace = true"):
                release_check.validate_tag("v1.2.3", root)

        # 6. Root-package workspace omitting [workspace].members discovers path dep;
        #    `workspace = true` resolves strictly by dep key (ignoring member-side path/package).
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "Cargo.toml").write_text(
                """
[package]
name = "root-pkg"
version = "1.2.3"

[workspace]

[workspace.package]
version = "1.2.3"
license = "MIT"

[workspace.dependencies]
real-key = { path = "crates/real-crate", version = "1.2.3" }

[dependencies]
real-key = { workspace = true, path = "crates/ignored-path", package = "ignored-pkg" }
""".lstrip(),
                encoding="utf-8",
            )
            real_dir = root / "crates" / "real-crate"
            real_dir.mkdir(parents=True)
            (real_dir / "Cargo.toml").write_text(
                '[package]\nname = "real-crate"\nversion.workspace = true\n',
                encoding="utf-8",
            )
            (root / "Cargo.lock").write_text(
                'version = 4\n\n[[package]]\nname = "root-pkg"\nversion = "1.2.3"\n\n'
                '[[package]]\nname = "real-crate"\nversion = "1.2.3"\n',
                encoding="utf-8",
            )
            self.assertEqual(release_check.validate_tag("v1.2.3", root), "1.2.3")
            # Implicit root package is included with rel "." in workspace members.
            root_members = [rel for rel, _ in release_check.resolve_workspace_members(root, tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8")))]
            self.assertIn(".", root_members)

        # 7. Glob matching only non-crate files (e.g. README.*) is skipped like Cargo,
        #    and glob literal-fallback prefix precedence is independent of member order.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/*", "README.*"],
            )
            (root / "README.md").write_text("hi\n", encoding="utf-8")
            self.assertEqual(release_check.validate_tag("v1.2.3", root), "1.2.3")

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/ferrum-alloy", "crates/ferrum-alloy-cli"],
            )
            # Literal-fallback directory containing glob metacharacter `[a]` in name:
            # reversing member order between glob and literal fallback yields identical result.
            odd_dir = root / "crates" / "pkg[1]"
            odd_child = odd_dir / "sub"
            odd_child.mkdir(parents=True)
            (odd_dir / "Cargo.toml").write_text(
                '[package]\nname = "pkg-odd"\nversion.workspace = true\n', encoding="utf-8"
            )
            (odd_child / "Cargo.toml").write_text(
                '[package]\nname = "pkg-sub"\nversion.workspace = true\n', encoding="utf-8"
            )
            m1 = {"workspace": {"members": ["crates/*/sub", "crates/pkg[1]"], "exclude": ["crates/pkg[1]/sub"]}}
            m2 = {"workspace": {"members": ["crates/pkg[1]", "crates/*/sub"], "exclude": ["crates/pkg[1]/sub"]}}
            self.assertEqual(
                release_check.resolve_workspace_members(root, m1),
                release_check.resolve_workspace_members(root, m2),
            )
            # Even when `crates/pkg[1]` matches `crates/pkg1`, Cargo still honors the
            # raw `crates/pkg[1]` prefix over `exclude = ["crates/pkg[1]/sub"]`.
            pkg1 = root / "crates" / "pkg1"
            pkg1.mkdir(parents=True)
            (pkg1 / "Cargo.toml").write_text('[package]\nname = "pkg1"\nversion.workspace = true\n', encoding="utf-8")
            resolved_with_match = [rel for rel, _ in release_check.resolve_workspace_members(root, m1)]
            self.assertIn("crates/pkg[1]/sub", resolved_with_match)

            # Glob matching a non-excluded directory without Cargo.toml must fail like Cargo.
            empty_dir = root / "crates" / "not-a-crate"
            empty_dir.mkdir(parents=True)
            with self.assertRaisesRegex(release_check.ReleaseError, "without Cargo.toml"):
                release_check.resolve_workspace_members(root, {"workspace": {"members": ["crates/*"]}})

            # Exclude matching manifest file (`.../Cargo.toml`) excludes that crate like Cargo.
            empty_dir.rmdir()
            ex_manifest = {
                "workspace": {
                    "members": ["crates/*"],
                    "exclude": ["crates/ferrum-alloy/Cargo.toml", "crates/pkg[1]", "crates/pkg1"],
                }
            }
            rels = [rel for rel, _ in release_check.resolve_workspace_members(root, ex_manifest)]
            self.assertNotIn("crates/ferrum-alloy", rels)
            self.assertIn("crates/ferrum-alloy-cli", rels)

            # Raw member containing `..` (`crates/../crates/ferrum-alloy`) does NOT override
            # an exclusion for the normalized path (`crates/ferrum-alloy`), and a missing
            # excluded literal member (`crates/../crates/legacy`) is skipped without error.
            dotdot_manifest = {
                "workspace": {
                    "members": [
                        "crates/../crates/ferrum-alloy",
                        "crates/../crates/legacy",
                        "crates/ferrum-alloy-cli",
                    ],
                    "exclude": ["crates/ferrum-alloy", "crates/legacy"],
                }
            }
            rels_dotdot = [rel for rel, _ in release_check.resolve_workspace_members(root, dotdot_manifest)]
            self.assertNotIn("crates/ferrum-alloy", rels_dotdot)
            self.assertNotIn("crates/legacy", rels_dotdot)

            # Excluded symlink under crates/ pointing to a separate crate OUTSIDE members
            # stays excluded lexically (dereferencing would bypass `exclude = ["crates/excluded-link"]`).
            separate_crate = root / "separate-crate"
            separate_crate.mkdir(parents=True)
            (separate_crate / "Cargo.toml").write_text(
                '[package]\nname = "separate"\nversion = "0.1.0"\n', encoding="utf-8"
            )
            sym_dir = root / "crates" / "excluded-link"
            os.symlink(separate_crate, sym_dir)
            sym_manifest = {
                "workspace": {
                    "members": ["crates/*"],
                    "exclude": ["crates/excluded-link", "crates/pkg[1]", "crates/pkg1"],
                }
            }
            rels_sym = [rel for rel, _ in release_check.resolve_workspace_members(root, sym_manifest)]
            self.assertNotIn("crates/excluded-link", rels_sym)
            self.assertNotIn("separate-crate", rels_sym)
            # Recursive `**` glob traverses a non-excluded symlinked parent directory,
            # preserves its lexical path, terminates on symlink cycles, and respects
            # lexical exclusion of the symlink (consistent across Python 3.11+).
            separate_parent = root / "separate-parent"
            nested_crate = separate_parent / "sub-crate"
            nested_crate.mkdir(parents=True)
            (nested_crate / "Cargo.toml").write_text(
                '[package]\nname = "sub-crate"\nversion = "0.1.0"\n', encoding="utf-8"
            )
            sym_parent = root / "crates" / "sym-parent"
            os.symlink(separate_parent, sym_parent)
            sym_cycle = separate_parent / "cycle"
            os.symlink(root / "crates", sym_cycle)
            rec_manifest = {
                "workspace": {
                    "members": ["crates/**/sub-*"],
                }
            }
            rels_rec = [rel for rel, _ in release_check.resolve_workspace_members(root, rec_manifest)]
            self.assertEqual(rels_rec, ["crates/sym-parent/sub-crate"])
            rec_excl_manifest = {
                "workspace": {
                    "members": ["crates/**/sub-*"],
                    "exclude": ["crates/sym-parent"],
                }
            }
            rels_rec_excl = [
                rel for rel, _ in release_check.resolve_workspace_members(root, rec_excl_manifest)
            ]
            self.assertEqual(rels_rec_excl, [])
            sym_cycle.unlink()
            sym_parent.unlink()
            sym_dir.unlink()

        # 8. An excluded crate under crates/ declared in [workspace.dependencies] at a
        #    different version must NOT fail validate_tag.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/ferrum-alloy", "crates/ferrum-alloy-cli"],
                exclude=["crates/legacy-alloy"],
                extra_ws_deps='legacy-alloy = { path = "crates/legacy-alloy", version = "0.9.0" }\n',
            )
            legacy_dir = root / "crates" / "legacy-alloy"
            legacy_dir.mkdir(parents=True)
            (legacy_dir / "Cargo.toml").write_text(
                '[package]\nname = "ferrum-alloy"\nversion = "0.9.0"\n',
                encoding="utf-8",
            )
            self.assertEqual(release_check.validate_tag("v1.2.3", root), "1.2.3")


        # 9. Implicit in-tree path dependency with a symlinked Cargo.toml must be
        #    rejected consistently (both in standalone fallback and via cargo_metadata).
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/ferrum-alloy", "crates/ferrum-alloy-cli"],
            )
            outside = root / "outside-manifest.toml"
            outside.write_text(
                '[package]\nname = "implicit-sym"\nversion = "0.9.0"\n',
                encoding="utf-8",
            )
            sym_crate = root / "crates" / "implicit-sym"
            sym_crate.mkdir(parents=True)
            os.symlink(outside, sym_crate / "Cargo.toml")
            with (root / "crates" / "ferrum-alloy" / "Cargo.toml").open("a", encoding="utf-8") as fh:
                fh.write('\n[dependencies]\nimplicit-sym = { path = "../implicit-sym" }\n')

            with self.assertRaisesRegex(release_check.ReleaseError, "not a symlink"):
                release_check.validate_tag("v1.2.3", root)

            meta_with_sym = {
                "workspace_root": str(root.resolve()),
                "workspace_members": [
                    "path+file:///ferrum-alloy#1.2.3",
                    "path+file:///ferrum-alloy-cli#1.2.3",
                    "path+file:///implicit-sym#0.9.0",
                ],
                "packages": [
                    {
                        "id": "path+file:///ferrum-alloy#1.2.3",
                        "manifest_path": str((root / "crates/ferrum-alloy/Cargo.toml").resolve()),
                    },
                    {
                        "id": "path+file:///ferrum-alloy-cli#1.2.3",
                        "manifest_path": str((root / "crates/ferrum-alloy-cli/Cargo.toml").resolve()),
                    },
                    {
                        "id": "path+file:///implicit-sym#0.9.0",
                        "manifest_path": str(root.resolve() / "crates/implicit-sym/Cargo.toml"),
                    },
                ],
            }
            with self.assertRaisesRegex(release_check.ReleaseError, "not a symlink"):
                release_check.validate_tag("v1.2.3", root, cargo_metadata=meta_with_sym)

            # Replacing the symlink with a regular file whose version does not inherit
            # workspace version is caught by cargo_metadata membership validation.
            (sym_crate / "Cargo.toml").unlink()
            (sym_crate / "Cargo.toml").write_text(
                '[package]\nname = "implicit-sym"\nversion = "0.9.0"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "version.workspace = true"):
                release_check.validate_tag("v1.2.3", root, cargo_metadata=meta_with_sym)

            # Valid cargo_metadata with only the two compliant workspace members passes.
            meta_ok = {
                "workspace_root": str(root.resolve()),
                "workspace_members": [
                    "path+file:///ferrum-alloy#1.2.3",
                    "path+file:///ferrum-alloy-cli#1.2.3",
                ],
                "packages": meta_with_sym["packages"][:2],
            }
            self.assertEqual(release_check.validate_tag("v1.2.3", root, cargo_metadata=meta_ok), "1.2.3")


class ReleaseCheckSbomTests(unittest.TestCase):
    def test_normalize_sbom_reproducible_lowercase_github_purl_and_remote_sources(self):
        commit = "a" * 40
        ts = "2026-12-05T01:24:52-05:00"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", license_id="LicenseRef-Proprietary")
            # Add a git dependency and an alternate-registry dependency in Cargo.lock.
            with (root / "Cargo.lock").open("a", encoding="utf-8") as fh:
                fh.write(
                    '\n[[package]]\nname = "git-dep"\nversion = "0.5.0"\n'
                    'source = "git+https://github.com/example/git-dep#0123456789abcdef"\n'
                    '\n[[package]]\nname = "alt-dep"\nversion = "0.2.0"\n'
                    'source = "registry+https://registry.example.com/index"\n'
                )

            def _make_scan(*, seed_rev: bool) -> dict[str, Any]:
                doc = sample_trivy_sbom(
                    serial=f"urn:uuid:{'a'*8}-aaaa-aaaa-aaaa-{'a'*12}" if not seed_rev else f"urn:uuid:{'d'*8}-dddd-dddd-dddd-{'d'*12}",
                    timestamp="2026-12-05T09:00:01+00:00" if not seed_rev else "2026-12-05T10:30:45+00:00",
                    root_ref=f"{'b'*8}-bbbb-bbbb-bbbb-{'b'*12}" if not seed_rev else f"{'e'*8}-eeee-eeee-eeee-{'e'*12}",
                    lock_ref=f"{'c'*8}-cccc-cccc-cccc-{'c'*12}" if not seed_rev else f"{'f'*8}-ffff-ffff-ffff-{'f'*12}",
                    reverse_order=seed_rev,
                )
                doc["components"].extend(
                    [
                        {
                            "bom-ref": "pkg:cargo/git-dep@0.5.0",
                            "type": "library",
                            "name": "git-dep",
                            "version": "0.5.0",
                            "purl": "pkg:cargo/git-dep@0.5.0",
                        },
                        {
                            "bom-ref": "pkg:cargo/alt-dep@0.2.0",
                            "type": "library",
                            "name": "alt-dep",
                            "version": "0.2.0",
                            "purl": "pkg:cargo/alt-dep@0.2.0",
                        },
                    ]
                )
                lock_ref = next(c["bom-ref"] for c in doc["components"] if c["name"] == "Cargo.lock")
                lock_dep = next(d for d in doc["dependencies"] if d["ref"] == lock_ref)
                lock_dep["dependsOn"].extend(["pkg:cargo/git-dep@0.5.0", "pkg:cargo/alt-dep@0.2.0"])
                doc["dependencies"].extend(
                    [
                        {"ref": "pkg:cargo/git-dep@0.5.0"},
                        {"ref": "pkg:cargo/alt-dep@0.2.0"},
                    ]
                )
                return doc

            sbom_a = root / "scan-a.cdx.json"
            sbom_b = root / "scan-b.cdx.json"
            sbom_a.write_text(json.dumps(_make_scan(seed_rev=False)), encoding="utf-8")
            sbom_b.write_text(json.dumps(_make_scan(seed_rev=True)), encoding="utf-8")

            # Use mixed-case repo slug to verify lowercase GitHub PURL normalization.
            release_check.normalize_sbom(
                sbom_a,
                tag="v1.2.3",
                version="1.2.3",
                commit=commit,
                repo="Ferrum-Edge/Ferrum-Alloy",
                timestamp=ts,
                root=root,
            )
            release_check.normalize_sbom(
                sbom_b,
                tag="v1.2.3",
                version="1.2.3",
                commit=commit,
                repo="Ferrum-Edge/Ferrum-Alloy",
                timestamp=ts,
                root=root,
            )
            self.assertEqual(sbom_a.read_bytes(), sbom_b.read_bytes())

            doc = json.loads(sbom_a.read_text(encoding="utf-8"))
            root_comp = doc["metadata"]["component"]
            # LicenseRef-* must use `expression`, never `license.id`.
            self.assertEqual(root_comp["licenses"], [{"expression": "LicenseRef-Proprietary"}])
            # GitHub PURL namespace/name must be lowercased per PURL spec.
            self.assertEqual(root_comp["purl"], "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3")

            by_name = {c["name"]: c for c in doc["components"]}
            self.assertEqual(
                by_name["ferrum-alloy"]["purl"],
                "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#crates/ferrum-alloy",
            )
            self.assertEqual(by_name["serde"]["purl"], "pkg:cargo/serde@1.0.229")
            self.assertIn("vcs_url=", by_name["git-dep"]["purl"])
            self.assertIn("repository_url=", by_name["alt-dep"]["purl"])

            cli_dep = next(
                d for d in doc["dependencies"] if d["ref"] == by_name["ferrum-alloy-cli"]["bom-ref"]
            )
            self.assertEqual(cli_dep["provides"], [by_name["ferrum-alloy"]["bom-ref"]])

    def test_normalize_sbom_rejects_dangling_input_ref_matching_output_ref_and_unknown_keys(self):
        commit = "a" * 40
        ts = "2026-12-05T06:24:52+00:00"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom_path = root / "sbom.cdx.json"

            # Dangling input ref equal to a generated output PURL must fail (not become a self-edge).
            dangling_out = sample_trivy_sbom()
            dangling_out["dependencies"].append(
                {
                    "ref": "pkg:cargo/serde@1.0.229",
                    "dependsOn": ["pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#crates/ferrum-alloy"],
                }
            )
            dangling_out["dependencies"] = [
                d for d in dangling_out["dependencies"] if d["ref"] != "pkg:cargo/serde@1.0.229"
            ] + [
                {
                    "ref": "pkg:cargo/serde@1.0.229",
                    "dependsOn": ["pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#crates/ferrum-alloy"],
                }
            ]
            sbom_path.write_text(json.dumps(dangling_out), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "unknown input bom-ref"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Unknown key on a dependency entry must fail.
            extra_key = sample_trivy_sbom()
            extra_key["dependencies"][0]["unexpected"] = True
            sbom_path.write_text(json.dumps(extra_key), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "unsupported key"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Nested component tree must fail.
            nested = sample_trivy_sbom()
            nested["components"][1]["components"] = [{"bom-ref": "nested-1", "type": "library", "name": "n"}]
            sbom_path.write_text(json.dumps(nested), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "must not contain 'components'"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Unsupported top-level `services`, `annotations`, or non-empty `vulnerabilities` must fail.
            for section_name, section_val in (
                ("services", [{"bom-ref": "svc-1", "name": "svc"}]),
                ("annotations", [{"subjects": ["11111111-1111-1111-1111-111111111111"], "text": "note"}]),
                ("vulnerabilities", [{"id": "CVE-2026-0001"}]),
            ):
                bad_top = sample_trivy_sbom()
                bad_top[section_name] = section_val
                sbom_path.write_text(json.dumps(bad_top), encoding="utf-8")
                with self.assertRaisesRegex(release_check.ReleaseError, "unsupported top-level section"):
                    release_check.normalize_sbom(
                        sbom_path,
                        tag="v1.2.3",
                        version="1.2.3",
                        commit=commit,
                        repo="ferrum-edge/ferrum-alloy",
                        timestamp=ts,
                        root=root,
                    )

            # Component `pedigree: {}` (even empty!) and `components: null` must fail.
            for bad_key, bad_val in (("pedigree", {}), ("components", None)):
                bad_comp = sample_trivy_sbom()
                bad_comp["components"][1][bad_key] = bad_val
                sbom_path.write_text(json.dumps(bad_comp), encoding="utf-8")
                with self.assertRaisesRegex(release_check.ReleaseError, f"must not contain '{bad_key}'"):
                    release_check.normalize_sbom(
                        sbom_path,
                        tag="v1.2.3",
                        version="1.2.3",
                        commit=commit,
                        repo="ferrum-edge/ferrum-alloy",
                        timestamp=ts,
                        root=root,
                    )

            # Nested tool bom-ref (including inside manufacturer), null tools.components,
            # services in legacy list, and forbidden top-level metadata keys must all fail.
            for bad_meta_patch in (
                {"tools": {"components": [{"name": "trivy", "manufacturer": {"name": "Aqua", "bom-ref": "pkg:cargo/serde@1.0.229"}}]}},
                {"tools": {"components": None}},
                {"tools": [{"name": "trivy", "services": [{"name": "svc"}]}]},
                {"bom-ref": "bad-meta-ref"},
                {"services": [{"name": "svc"}]},
            ):
                bad_tools = sample_trivy_sbom()
                bad_tools["metadata"].update(bad_meta_patch)
                sbom_path.write_text(json.dumps(bad_tools), encoding="utf-8")
                with self.assertRaisesRegex(release_check.ReleaseError, "metadata"):
                    release_check.normalize_sbom(
                        sbom_path,
                        tag="v1.2.3",
                        version="1.2.3",
                        commit=commit,
                        repo="ferrum-edge/ferrum-alloy",
                        timestamp=ts,
                        root=root,
                    )

            # Wrong component type or mismatched crates.io PURL must fail.
            bad_type = sample_trivy_sbom()
            serde_comp = next(c for c in bad_type["components"] if c["name"] == "serde")
            serde_comp["type"] = "operating-system"
            sbom_path.write_text(json.dumps(bad_type), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "unsupported type"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            bad_purl = sample_trivy_sbom()
            serde_comp = next(c for c in bad_purl["components"] if c["name"] == "serde")
            serde_comp["purl"] = "pkg:cargo/other-crate@1.0.229"
            sbom_path.write_text(json.dumps(bad_purl), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "expected 'pkg:cargo/serde@1.0.229'"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Cargo.lock self-loop must fail (even when all component rows exist).
            self_loop = sample_trivy_sbom()
            lock_ref = self_loop["components"][0]["bom-ref"]
            lock_dep = next(d for d in self_loop["dependencies"] if d["ref"] == lock_ref)
            lock_dep["dependsOn"] = [lock_ref]
            sbom_path.write_text(json.dumps(self_loop), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "one or more Cargo packages only"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Missing explicit leaf dependency row (e.g. serde) must fail.
            missing_leaf = sample_trivy_sbom()
            missing_leaf["dependencies"] = [
                d for d in missing_leaf["dependencies"] if d["ref"] != "pkg:cargo/serde@1.0.229"
            ]
            sbom_path.write_text(json.dumps(missing_leaf), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "missing explicit row"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Extra false package-to-package edge absent from Cargo.lock must fail.
            extra_edge = sample_trivy_sbom()
            serde_dep = next(d for d in extra_edge["dependencies"] if d["ref"] == "pkg:cargo/serde@1.0.229")
            serde_dep["dependsOn"] = ["pkg:cargo/ferrum-alloy@1.2.3"]
            sbom_path.write_text(json.dumps(extra_edge), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "dependencies graph mismatch"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Unreachable package (not reachable from Cargo.lock) must fail.
            unreach = sample_trivy_sbom()
            lock_dep = next(d for d in unreach["dependencies"] if d["ref"] == unreach["components"][0]["bom-ref"])
            lock_dep["dependsOn"] = ["pkg:cargo/ferrum-alloy@1.2.3"]
            sbom_path.write_text(json.dumps(unreach), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "unreachable from Cargo.lock"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

        # Excluded local path crate sharing name with a workspace crate at a different version
        # gets a distinct generic PURL instead of colliding with the workspace crate's GitHub PURL.
        with tempfile.TemporaryDirectory() as tmp2:
            root2 = Path(tmp2)
            make_workspace(root2, version="1.2.3")
            lock_text = (root2 / "Cargo.lock").read_text(encoding="utf-8")
            lock_text = lock_text.replace(' "ferrum-alloy",\n', ' "ferrum-alloy 1.2.3",\n')
            lock_text += '\n[[package]]\nname = "ferrum-alloy"\nversion = "0.9.0"\n'
            (root2 / "Cargo.lock").write_text(lock_text, encoding="utf-8")
            # Tag validation MUST also accept the same-name excluded local path dep!
            self.assertEqual(release_check.validate_tag("v1.2.3", root2), "1.2.3")
            doc = sample_trivy_sbom()
            doc["components"].append(
                {
                    "bom-ref": "pkg:cargo/ferrum-alloy@0.9.0",
                    "type": "library",
                    "name": "ferrum-alloy",
                    "version": "0.9.0",
                    "purl": "pkg:cargo/ferrum-alloy@0.9.0",
                }
            )
            lock_dep = next(d for d in doc["dependencies"] if d["ref"] == doc["components"][0]["bom-ref"])
            lock_dep["dependsOn"].append("pkg:cargo/ferrum-alloy@0.9.0")
            doc["dependencies"].append({"ref": "pkg:cargo/ferrum-alloy@0.9.0"})
            sbom_path2 = root2 / "same-name.cdx.json"
            sbom_path2.write_text(json.dumps(doc), encoding="utf-8")
            release_check.normalize_sbom(
                sbom_path2,
                tag="v1.2.3",
                version="1.2.3",
                commit=commit,
                repo="ferrum-edge/ferrum-alloy",
                timestamp=ts,
                root=root2,
            )
            out = json.loads(sbom_path2.read_text(encoding="utf-8"))
            fa_purls = {c["version"]: c["purl"] for c in out["components"] if c["name"] == "ferrum-alloy"}
            self.assertEqual(
                fa_purls["1.2.3"],
                "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#crates/ferrum-alloy",
            )
            self.assertTrue(fa_purls["0.9.0"].startswith("pkg:generic/ferrum-alloy@0.9.0?vcs_url="))

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom_path = root / "sbom.cdx.json"

            # Stale component absent from Cargo.lock must fail.
            stale_comp = sample_trivy_sbom()
            stale_comp["components"].append(
                {"bom-ref": "pkg:cargo/stale@9.9.9", "type": "library", "name": "stale", "version": "9.9.9"}
            )
            sbom_path.write_text(json.dumps(stale_comp), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "not present in Cargo.lock"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Missing Cargo.lock package in SBOM must fail.
            incomplete_sbom = sample_trivy_sbom()
            incomplete_sbom["components"] = [
                c for c in incomplete_sbom["components"] if c["name"] != "serde"
            ]
            sbom_path.write_text(json.dumps(incomplete_sbom), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "missing 1 Cargo.lock"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

            # Missing or empty dependencies graph must fail.
            no_deps = sample_trivy_sbom()
            no_deps["dependencies"] = []
            sbom_path.write_text(json.dumps(no_deps), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "non-empty dependencies"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                )

    def test_normalize_sbom_compound_spdx_and_percent_encoded_paths(self):
        commit = "a" * 40
        ts = "2026-12-05T06:24:52+00:00"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(
                root,
                version="1.2.3",
                members=["crates/ferrum-alloy", "crates/ferrum-alloy-cli", "examples/my app#1"],
                license_id="MIT OR Apache-2.0",
            )
            special_dir = root / "examples" / "my app#1"
            special_dir.mkdir(parents=True)
            (special_dir / "Cargo.toml").write_text(
                '[package]\nname = "example-minimal"\nversion = "1.2.3"\n',
                encoding="utf-8",
            )
            sbom_path = root / "sbom.cdx.json"
            sbom_path.write_text(json.dumps(sample_trivy_sbom()), encoding="utf-8")
            release_check.normalize_sbom(
                sbom_path,
                tag="v1.2.3",
                version="1.2.3",
                commit=commit,
                repo="ferrum-edge/ferrum-alloy",
                timestamp=ts,
                root=root,
            )
            doc = json.loads(sbom_path.read_text(encoding="utf-8"))
            self.assertEqual(doc["metadata"]["component"]["licenses"], [{"expression": "MIT OR Apache-2.0"}])
            ex = next(c for c in doc["components"] if c["name"] == "example-minimal")
            self.assertEqual(
                ex["purl"],
                "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#examples/my%20app%231",
            )

            # An example omitting [package].version defaults to "0.0.0" in Cargo;
            # both cargo_metadata and fallback paths must map it to its workspace PURL.
            (special_dir / "Cargo.toml").write_text('[package]\nname = "example-minimal"\n', encoding="utf-8")
            (root / "Cargo.lock").write_text(
                (root / "Cargo.lock")
                .read_text(encoding="utf-8")
                .replace('name = "example-minimal"\nversion = "1.2.3"', 'name = "example-minimal"\nversion = "0.0.0"'),
                encoding="utf-8",
            )
            sbom_omitted = sample_trivy_sbom()
            for comp in sbom_omitted["components"]:
                if comp.get("name") == "example-minimal":
                    comp["version"] = "0.0.0"
                    comp["purl"] = "pkg:cargo/example-minimal@0.0.0"
            meta_omitted = {
                "workspace_root": str(root.resolve()),
                "workspace_members": [
                    "path+file:///ferrum-alloy#1.2.3",
                    "path+file:///ferrum-alloy-cli#1.2.3",
                    "path+file:///example-minimal#0.0.0",
                ],
                "packages": [
                    {
                        "id": "path+file:///ferrum-alloy#1.2.3",
                        "name": "ferrum-alloy",
                        "version": "1.2.3",
                        "manifest_path": str((root / "crates/ferrum-alloy/Cargo.toml").resolve()),
                    },
                    {
                        "id": "path+file:///ferrum-alloy-cli#1.2.3",
                        "name": "ferrum-alloy-cli",
                        "version": "1.2.3",
                        "manifest_path": str((root / "crates/ferrum-alloy-cli/Cargo.toml").resolve()),
                    },
                    {
                        "id": "path+file:///example-minimal#0.0.0",
                        "name": "example-minimal",
                        "version": "0.0.0",
                        "manifest_path": str((special_dir / "Cargo.toml").resolve()),
                    },
                ],
            }
            for meta_arg in (meta_omitted, None):
                sbom_path.write_text(json.dumps(sbom_omitted), encoding="utf-8")
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    timestamp=ts,
                    root=root,
                    cargo_metadata=meta_arg,
                )
                doc_omitted = json.loads(sbom_path.read_text(encoding="utf-8"))
                ex0 = next(c for c in doc_omitted["components"] if c["name"] == "example-minimal")
                self.assertEqual(ex0["version"], "0.0.0")
                self.assertEqual(
                    ex0["purl"],
                    "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#examples/my%20app%231",
                )

    def test_verify_sums_and_cli_entrypoint(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            art = root / "artifacts"
            art.mkdir()
            sbom_name = "ferrum-alloy-v1.2.3.cdx.json"
            sbom_bytes = b'{"bomFormat": "CycloneDX"}\n'
            (art / sbom_name).write_bytes(sbom_bytes)
            digest = hashlib.sha256(sbom_bytes).hexdigest()
            (art / "SHA256SUMS").write_text(f"{digest}  {sbom_name}\n", encoding="utf-8")
            self.assertEqual(release_check.verify_sums(art, "v1.2.3"), digest)

        cargo = tomllib.loads((REPO / "Cargo.toml").read_text(encoding="utf-8"))
        version = cargo["workspace"]["package"]["version"]
        proc = subprocess.run(
            [sys.executable, "-I", str(REPO / "ci/release_check.py"), "tag", "--tag", f"v{version}"],
            check=False,
            capture_output=True,
            text=True,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(proc.stdout.strip(), version)


class PublishLifecycleTests(unittest.TestCase):
    def _prepare_artifacts(self, root: Path, tag: str = "v1.2.3", *, seed: str = "1") -> tuple[Path, Path]:
        art = root / f"artifacts-{seed}"
        art.mkdir()
        sbom_path = art / f"ferrum-alloy-{tag}.cdx.json"
        sbom_path.write_text(
            json.dumps(
                sample_trivy_sbom(
                    serial=f"urn:uuid:00000000-0000-0000-0000-00000000000{seed}",
                    timestamp=f"2026-12-05T00:00:0{seed}+00:00",
                    root_ref=f"{seed * 8}-{seed * 4}-{seed * 4}-{seed * 4}-{seed * 12}",
                    lock_ref=f"9999999{seed}-9999-9999-9999-999999999999",
                    reverse_order=(seed == "2"),
                )
            ),
            encoding="utf-8",
        )
        release_check.normalize_sbom(
            sbom_path,
            tag=tag,
            version=tag.removeprefix("v"),
            commit="a" * 40,
            repo="ferrum-edge/ferrum-alloy",
            timestamp="2026-12-05T06:24:52+00:00",
            root=root,
        )
        digest = release_check.sha256_file(sbom_path)
        sums_path = art / "SHA256SUMS"
        sums_path.write_text(f"{digest}  {sbom_path.name}\n", encoding="utf-8")
        return sbom_path, sums_path

    def test_fresh_publish_full_rerun_and_make_latest_behavior(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom1, sums1 = self._prepare_artifacts(root, "v1.2.3", seed="1")
            notes = root / "docs/releases/v1.2.3.md"
            notes.parent.mkdir(parents=True)
            notes.write_text("# Ferrum Alloy v1.2.3\n", encoding="utf-8")

            api = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit, nested_tag_hops=7)
            api.releases.append({"id": 50, "tag_name": "v1.2.0", "draft": False, "prerelease": False, "assets": []})

            outcome1 = release_check.publish_release(
                repo="ferrum-edge/ferrum-alloy",
                tag="v1.2.3",
                expected_sha=commit,
                sbom_path=sbom1,
                sums_path=sums1,
                notes_path=notes,
                api=api,
            )
            self.assertEqual(outcome1, "created")
            self.assertEqual(api.patch_bodies[-1]["make_latest"], "true")
            self.assertIs(api.patch_bodies[-1]["prerelease"], False)

            # Full rerun with freshly generated Trivy scan succeeds idempotently.
            sbom2, sums2 = self._prepare_artifacts(root, "v1.2.3", seed="2")
            outcome2 = release_check.publish_release(
                repo="ferrum-edge/ferrum-alloy",
                tag="v1.2.3",
                expected_sha=commit,
                sbom_path=sbom2,
                sums_path=sums2,
                notes_path=notes,
                api=api,
            )
            self.assertEqual(outcome2, "verified-existing")

        # Backfilling an older version when a higher published release (including +build metadata)
        # exists — or is published during upload — sets make_latest="false".
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.0.2")
            art = root / "art"
            art.mkdir()
            sbom = art / "ferrum-alloy-v1.0.2.cdx.json"
            sbom.write_bytes(b'{"bomFormat":"CycloneDX"}\n')
            sums = art / "SHA256SUMS"
            sums.write_text(f"{release_check.sha256_file(sbom)}  {sbom.name}\n", encoding="utf-8")
            notes = root / "docs/releases/v1.0.2.md"
            notes.parent.mkdir(parents=True)
            notes.write_text("# v1.0.2\n", encoding="utf-8")

            api_old = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.0.2", commit)
            # Published concurrently during asset upload with SemVer build metadata!
            api_old.on_after_upload = lambda client, name: (
                client.releases.append(
                    {"id": 60, "tag_name": "v2.0.0+build.1", "draft": False, "prerelease": False, "assets": []}
                )
                if name == "SHA256SUMS"
                else None
            )
            outcome = release_check.publish_release(
                repo="ferrum-edge/ferrum-alloy",
                tag="v1.0.2",
                expected_sha=commit,
                sbom_path=sbom,
                sums_path=sums,
                notes_path=notes,
                api=api_old,
            )
            self.assertEqual(outcome, "created")
            self.assertEqual(api_old.patch_bodies[-1]["make_latest"], "false")

            # A higher release published during the pre-PATCH tag lookup must also
            # be seen before PATCH so a backfill never hijacks Latest.
            api_lookup_race = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.0.2", commit)

            def _publish_higher_during_tag_lookup(client: FakeGitHubApi, count: int) -> None:
                # Lookup #1 is before draft creation; lookup #2 is inside _finalize_workflow_draft.
                if count == 2:
                    client.releases.append(
                        {"id": 61, "tag_name": "v2.0.0", "draft": False, "prerelease": False, "assets": []}
                    )

            api_lookup_race.on_tag_lookup = _publish_higher_during_tag_lookup
            outcome_race = release_check.publish_release(
                repo="ferrum-edge/ferrum-alloy",
                tag="v1.0.2",
                expected_sha=commit,
                sbom_path=sbom,
                sums_path=sums,
                notes_path=notes,
                api=api_lookup_race,
            )
            self.assertEqual(outcome_race, "created")
            self.assertEqual(api_lookup_race.patch_bodies[-1]["make_latest"], "false")

    def test_pre_patch_blocks_stray_or_missing_assets_and_concurrent_publication_during_tag_lookup(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom, sums = self._prepare_artifacts(root, "v1.2.3", seed="1")
            notes = root / "docs/releases/v1.2.3.md"
            notes.parent.mkdir(parents=True)
            notes.write_text("Real notes\n", encoding="utf-8")

            # 1. Stray asset injected after upload must fail BEFORE PATCH (release stays a draft).
            api_stray = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)

            def _inject_stray(client: FakeGitHubApi, uploaded_name: str) -> None:
                if uploaded_name == "SHA256SUMS":
                    client.releases[0]["assets"].append(
                        {"id": 999, "name": "extra.bin", "state": "uploaded", "digest": "sha256:" + "9" * 64}
                    )
                    client.asset_blobs[999] = b"extra"

            api_stray.on_after_upload = _inject_stray
            with self.assertRaisesRegex(release_check.ReleaseError, "refusing to publish"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=notes,
                    api=api_stray,
                )
            self.assertFalse(any(m == "PATCH" for m, _ in api_stray.calls))
            self.assertTrue(api_stray.releases[0]["draft"])

            # 2. Asset deleted after upload must also fail BEFORE PATCH.
            api_missing = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)

            def _drop_sbom(client: FakeGitHubApi, uploaded_name: str) -> None:
                if uploaded_name == "SHA256SUMS":
                    client.releases[0]["assets"] = [
                        a for a in client.releases[0]["assets"] if a["name"] != sbom.name
                    ]

            api_missing.on_after_upload = _drop_sbom
            with self.assertRaisesRegex(release_check.ReleaseError, "refusing to publish"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=notes,
                    api=api_missing,
                )
            self.assertFalse(any(m == "PATCH" for m, _ in api_missing.calls))
            self.assertTrue(api_missing.releases[0]["draft"])

            # 3. Maintainer publishes the draft DURING the pre-PATCH tag lookup -> fails BEFORE PATCH,
            #    preserving maintainer notes untouched.
            api_pub_during_tag = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)

            def _publish_on_second_tag_lookup(client: FakeGitHubApi, count: int) -> None:
                # 1st lookup is pre-create; 2nd lookup is pre-PATCH after uploads finish.
                if count == 2 and client.releases:
                    client.releases[0]["draft"] = False
                    client.releases[0]["body"] = "Maintainer edited & published"

            api_pub_during_tag.on_tag_lookup = _publish_on_second_tag_lookup
            with self.assertRaisesRegex(release_check.ReleaseError, "no longer a draft"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=notes,
                    api=api_pub_during_tag,
                )
            self.assertFalse(any(m == "PATCH" for m, _ in api_pub_during_tag.calls))
            self.assertEqual(api_pub_during_tag.releases[0]["body"], "Maintainer edited & published")

            # 4. Maintainer strips draft marker during tag lookup -> fails BEFORE PATCH.
            api_marker_removed = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)

            def _strip_marker(client: FakeGitHubApi, count: int) -> None:
                if count == 2 and client.releases:
                    client.releases[0]["body"] = "Maintainer took ownership"

            api_marker_removed.on_tag_lookup = _strip_marker
            with self.assertRaisesRegex(release_check.ReleaseError, "not owned by this workflow"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=notes,
                    api=api_marker_removed,
                )
            self.assertFalse(any(m == "PATCH" for m, _ in api_marker_removed.calls))

    def test_published_notes_link_to_the_files_of_the_tag(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom, sums = self._prepare_artifacts(root, "v1.2.3", seed="1")
            notes = root / "docs/releases/v1.2.3.md"
            notes.parent.mkdir(parents=True)
            notes.write_text(
                "[policy](../release.md#stability-policy) [pin](../../contracts/PIN) "
                "[old](v1.2.2.md) [here](#upgrade) [out](https://example.com/a)\n",
                encoding="utf-8",
            )
            api = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            release_check.publish_release(
                repo="ferrum-edge/ferrum-alloy",
                tag="v1.2.3",
                expected_sha=commit,
                sbom_path=sbom,
                sums_path=sums,
                notes_path=notes,
                api=api,
            )
            blob = "https://github.com/ferrum-edge/ferrum-alloy/blob/v1.2.3"
            self.assertEqual(
                api.patch_bodies[-1]["body"],
                f"[policy]({blob}/docs/release.md#stability-policy) [pin]({blob}/contracts/PIN) "
                f"[old]({blob}/docs/releases/v1.2.2.md) [here](#upgrade) [out](https://example.com/a)\n",
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "leaves the repository"):
                release_check.absolute_note_links("[x](../../../y)", "o/r", "v1.2.3", "docs/releases")

    def test_the_relative_links_of_every_release_note_resolve(self):
        repository = Path(__file__).resolve().parents[2]
        for notes in sorted((repository / "docs/releases").glob("v*.md")):
            content = notes.read_text(encoding="utf-8")
            published = release_check.absolute_note_links(content, "o/r", notes.stem, "docs/releases")
            targets = re.findall(r"\]\(https://github\.com/o/r/blob/[^/]+/([^)#]+)", published)
            self.assertTrue(targets, notes.name)
            for target in targets:
                self.assertTrue((repository / target).exists(), f"{notes.name}: {target}")

    def test_generated_notes_fallback_draft_resume_and_moved_tags(self):
        commit = "a" * 40
        other_commit = "b" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom, sums = self._prepare_artifacts(root, "v1.2.3", seed="1")

            # Missing notes file falls back to GitHub generate-notes.
            missing = root / "docs/releases/v1.2.3.md"
            api = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            self.assertEqual(
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api,
                ),
                "created",
            )
            self.assertIn("Generated notes for v1.2.3", api.releases[0]["body"])

            # Workflow-owned draft for THIS (tag, sha) resumes cleanly.
            missing.parent.mkdir(parents=True)
            missing.write_text("Notes\n", encoding="utf-8")
            api_wf = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_wf.releases.append(
                {
                    "id": 101,
                    "tag_name": "v1.2.3",
                    "name": "v1.2.3",
                    "body": f"{release_check.workflow_draft_marker('v1.2.3', commit)}\npartial",
                    "draft": True,
                    "prerelease": False,
                    "upload_url": "https://uploads.github.com/repos/ferrum-edge/ferrum-alloy/releases/101/assets{?name,label}",
                    "assets": [
                        {"id": 501, "name": "stray.txt", "state": "uploaded", "digest": "sha256:" + "0" * 64}
                    ],
                }
            )
            self.assertEqual(
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_wf,
                ),
                "resumed-draft",
            )

            # A retargeted draft carrying another tag/sha's marker is refused untouched.
            api_retargeted = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_retargeted.releases.append(
                {
                    "id": 102,
                    "tag_name": "v1.2.3",
                    "name": "v1.2.3",
                    "body": f"{release_check.workflow_draft_marker('v1.2.2', other_commit)}\nretargeted",
                    "draft": True,
                    "prerelease": False,
                    "upload_url": "https://uploads.github.com/repos/ferrum-edge/ferrum-alloy/releases/102/assets{?name,label}",
                    "assets": [],
                }
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "not owned by this workflow run"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_retargeted,
                )
            self.assertFalse(any(m in ("DELETE", "PATCH") for m, _ in api_retargeted.calls))

            # A workflow-owned draft marked as prerelease must be rejected before reconciling.
            api_pre = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_pre.releases.append(
                {
                    "id": 103,
                    "tag_name": "v1.2.3",
                    "name": "v1.2.3",
                    "body": f"{release_check.workflow_draft_marker('v1.2.3', commit)}\npre",
                    "draft": True,
                    "prerelease": True,
                    "upload_url": "https://uploads.github.com/repos/ferrum-edge/ferrum-alloy/releases/103/assets{?name,label}",
                    "assets": [],
                }
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "marked prerelease"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_pre,
                )
            self.assertFalse(any(m in ("DELETE", "PATCH") for m, _ in api_pre.calls))

            # Existing published release marked as prerelease must be rejected on retry.
            api_pub_pre = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_pub_pre.releases.append(
                {
                    "id": 104,
                    "tag_name": "v1.2.3",
                    "name": "v1.2.3",
                    "body": "Published prerelease",
                    "draft": False,
                    "prerelease": True,
                    "assets": [],
                }
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "marked prerelease"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_pub_pre,
                )

            # Tag moved after upload and before PATCH fails before PATCH.
            api_move = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_move.on_after_upload = lambda client, name: (
                client.set_tag_target(other_commit) if name == "SHA256SUMS" else None
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "refusing to publish"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_move,
                )
            self.assertFalse(any(m == "PATCH" for m, _ in api_move.calls))

            # Tag moved during PATCH fails post-publish check.
            api_move_during = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_move_during.on_after_patch = lambda client: client.set_tag_target(other_commit)
            with self.assertRaisesRegex(release_check.ReleaseError, "refusing to publish"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_move_during,
                )

            # Release flipped to prerelease after PATCH fails post-publication check.
            api_pre_after = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_pre_after.on_after_patch = lambda client: client.releases[0].update({"prerelease": True})
            with self.assertRaisesRegex(release_check.ReleaseError, "marked prerelease"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_pre_after,
                )

            # Same-tag release published between initial tag lookup (404) and GET /releases
            # is routed through tag + asset verification without creating a duplicate draft.
            def _seed_published(client: FakeGitHubApi, *, sbom_bytes: bytes) -> None:
                sums_bytes = sums.read_bytes()
                client.releases.append(
                    {
                        "id": 700,
                        "tag_name": "v1.2.3",
                        "name": "v1.2.3",
                        "body": "Concurrent winner",
                        "draft": False,
                        "prerelease": False,
                        "assets": [
                            {"id": 701, "name": sbom.name, "state": "uploaded"},
                            {"id": 702, "name": "SHA256SUMS", "state": "uploaded"},
                        ],
                    }
                )
                client.asset_blobs[701] = sbom_bytes
                client.asset_blobs[702] = sums_bytes

            api_mid_pub = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_mid_pub.on_before_list_releases = lambda client: _seed_published(
                client, sbom_bytes=sbom.read_bytes()
            )
            self.assertEqual(
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_mid_pub,
                ),
                "verified-existing",
            )
            self.assertFalse(any(m == "POST" and ep.endswith("/releases") for m, ep in api_mid_pub.calls))

            # Same-tag release appearing between reads with mismatched assets is rejected.
            api_mid_bad = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_mid_bad.on_before_list_releases = lambda client: _seed_published(
                client, sbom_bytes=b'{"tampered": true}\n'
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "has SHA-256"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_mid_bad,
                )
            self.assertFalse(any(m == "POST" and ep.endswith("/releases") for m, ep in api_mid_bad.calls))

            # Duplicate-create response (HTTP 422 already_exists) on POST /releases refetches
            # and verifies the winner.
            api_dup = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)

            def _dup_create(client: FakeGitHubApi, _body: dict[str, Any]) -> None:
                _seed_published(client, sbom_bytes=sbom.read_bytes())
                raise release_check.ReleaseError("HTTP 422 Validation Failed: already_exists")

            api_dup.on_post_release = _dup_create
            self.assertEqual(
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api_dup,
                ),
                "verified-existing",
            )


class ReleaseWorkflowContractTests(unittest.TestCase):
    def setUp(self):
        self.raw = WORKFLOW.read_text(encoding="utf-8")
        self.wf = parse_workflow_yaml(self.raw)

    def test_yaml_parser_catches_all_valid_yaml_step_syntax_variants(self):
        expr = "${{ env.EXAMPLE }}"
        variants = [
            f'      - name: Quoted\n        "run": |\n          echo "{expr}"\n',
            f'      - name: Commented\n        run: >- # valid header comment\n          echo "{expr}"\n',
            f'      - name: IndentChomp\n        run: |2-\n          echo "{expr}"\n',
            f'      - {{run: \'echo "{expr}"\', shell: bash}}\n',
        ]
        for snippet in variants:
            parsed = parse_workflow_yaml(self.raw + snippet)
            runs = collect_step_fields(parsed, "run")
            self.assertTrue(any(expr in script for script in runs), snippet)

        flow_uses = parse_workflow_yaml(self.raw + '      - {"uses": "actions/checkout@v7"}\n')
        uses = collect_step_fields(flow_uses, "uses")
        self.assertIn("actions/checkout@v7", uses)

        # YAML anchors and aliases supported by GitHub Actions must parse cleanly.
        aliased = parse_workflow_yaml(
            "x-common: &shared\n  run: echo ok\njobs:\n  demo:\n    steps:\n      - *shared\n"
        )
        self.assertEqual(collect_step_fields(aliased, "run"), ["echo ok"])

    def test_triggers_concurrency_and_least_privilege_permissions(self):
        # YAML 1.1 parsers may parse bare `on:` as boolean True (or JSON key "true").
        on_block = self.wf.get("on", self.wf.get(True, self.wf.get("true")))
        self.assertEqual(on_block, {"push": {"tags": ["v*"]}})
        self.assertEqual(self.wf["concurrency"], {"group": "release-${{ github.ref }}", "cancel-in-progress": False})
        self.assertEqual(self.wf["permissions"], {})
        # The crates.io token is the workflow's only secret, read by one step.
        self.assertEqual(re.findall(r"secrets\.[A-Za-z0-9_]+", self.raw), ["secrets.CARGO_REGISTRY_TOKEN"])

        jobs = self.wf["jobs"]
        self.assertEqual(
            set(jobs.keys()),
            {"validate", "sbom", "attest", "release", "crates-package", "crates-attest", "crates-io"},
        )
        self.assertEqual(jobs["validate"]["permissions"], {"contents": "read"})
        self.assertEqual(jobs["sbom"]["permissions"], {"contents": "read"})
        self.assertEqual(jobs["attest"]["permissions"], {"id-token": "write", "attestations": "write"})
        self.assertEqual(jobs["release"]["permissions"], {"contents": "write"})
        self.assertEqual(jobs["crates-package"]["permissions"], {"contents": "read"})
        self.assertEqual(
            jobs["crates-attest"]["permissions"], {"id-token": "write", "attestations": "write"}
        )
        self.assertEqual(jobs["crates-io"]["permissions"], {"contents": "read"})

        attest_uses = [s.get("uses", "") for s in jobs["attest"]["steps"] if isinstance(s, dict)]
        self.assertFalse(any(u.startswith("actions/checkout@") for u in attest_uses))

    def test_all_actions_pinned_by_full_40_hex_sha_and_no_run_interpolation(self):
        uses = collect_step_fields(self.wf, "uses")
        self.assertEqual(len(uses), 18)
        for ref in uses:
            self.assertRegex(ref, PINNED_ACTION, f"unpinned action reference: {ref}")

        checkouts = [
            step
            for job in self.wf["jobs"].values()
            for step in job.get("steps") or []
            if isinstance(step, dict) and str(step.get("uses", "")).startswith("actions/checkout@")
        ]
        self.assertEqual(len(checkouts), 5)
        for step in checkouts:
            self.assertIs((step.get("with") or {}).get("persist-credentials"), False)

        runs = collect_step_fields(self.wf, "run")
        self.assertEqual(len(runs), 10)
        for script in runs:
            self.assertNotIn("${{", script, f"expression interpolated directly inside run step:\n{script}")

    def test_workflow_steps_enforce_reproducibility_attest_guards_and_publish_helper(self):
        rust_toolchain = tomllib.loads((REPO / "rust-toolchain.toml").read_text(encoding="utf-8"))
        expected_toolchain = rust_toolchain["toolchain"]["channel"]

        jobs = self.wf["jobs"]
        for job_name, job_cfg in jobs.items():
            self.assertNotIn("if", job_cfg, f"job {job_name} must not override default success condition")
            self.assertNotIn("continue-on-error", job_cfg, f"job {job_name} must not declare continue-on-error")
            for idx, step in enumerate(job_cfg.get("steps") or []):
                self.assertNotIn("if", step, f"{job_name}.steps[{idx}] must not declare conditional if")
                self.assertNotIn(
                    "continue-on-error",
                    step,
                    f"{job_name}.steps[{idx}] must not declare continue-on-error",
                )

        # Validate job must use full history + tags, verify Cargo.lock freshness via Cargo metadata,
        # validate tag/version against that metadata, check ancestry, and export both outputs.
        self.assertEqual(
            jobs["validate"].get("outputs"),
            {
                "tag": "${{ steps.tag.outputs.tag }}",
                "version": "${{ steps.tag.outputs.version }}",
            },
        )
        val_steps = jobs["validate"]["steps"]
        self.assertEqual(len(val_steps), 5)
        self.assertTrue(str(val_steps[0].get("uses", "")).startswith("actions/checkout@"))
        self.assertEqual(
            val_steps[0].get("with"),
            {"fetch-depth": 0, "fetch-tags": True, "persist-credentials": False},
        )
        self.assertTrue(str(val_steps[1].get("uses", "")).startswith("dtolnay/rust-toolchain@"))
        self.assertEqual(val_steps[1].get("with"), {"toolchain": expected_toolchain})
        self.assertEqual(
            active_shell_lines(str(val_steps[2]["run"])),
            [
                "set -euo pipefail",
                'cargo metadata --locked --format-version 1 > "$RUNNER_TEMP/cargo-metadata.json"',
            ],
        )
        self.assertEqual(val_steps[3].get("id"), "tag")
        self.assertEqual(
            val_steps[3].get("env"),
            {"RELEASE_TAG": "${{ github.ref_name }}", "REF_TYPE": "${{ github.ref_type }}"},
        )
        self.assertEqual(
            active_shell_lines(str(val_steps[3]["run"])),
            [
                "set -euo pipefail",
                'if [ "$REF_TYPE" != "tag" ]; then',
                'echo "::error::release workflow requires a tag ref (got ref_type=\'${REF_TYPE}\')"',
                "exit 1",
                "fi",
                'version="$(python3 -I ci/release_check.py tag --tag "$RELEASE_TAG" --metadata "$RUNNER_TEMP/cargo-metadata.json")"',
                "{",
                'echo "tag=$RELEASE_TAG"',
                'echo "version=$version"',
                '} >> "$GITHUB_OUTPUT"',
            ],
        )
        self.assertEqual(val_steps[4].get("env"), {"RELEASE_TAG": "${{ steps.tag.outputs.tag }}"})
        self.assertEqual(
            active_shell_lines(str(val_steps[4]["run"])),
            [
                "set -euo pipefail",
                'tag_commit="$(git rev-parse --verify "refs/tags/${RELEASE_TAG}^{commit}")"',
                'if [ "$tag_commit" != "$GITHUB_SHA" ]; then',
                'echo "::error::tag ${RELEASE_TAG} resolves to ${tag_commit}, but this run is for ${GITHUB_SHA}"',
                "exit 1",
                "fi",
                'git rev-parse --verify "refs/remotes/origin/main^{commit}" >/dev/null',
                'if ! git merge-base --is-ancestor "$GITHUB_SHA" refs/remotes/origin/main; then',
                'echo "::error::release tag ${RELEASE_TAG} (${GITHUB_SHA}) must point to a commit reachable from origin/main"',
                "exit 1",
                "fi",
            ],
        )

        self.assertEqual(jobs["sbom"]["needs"], "validate")
        self.assertEqual(
            jobs["sbom"].get("outputs"),
            {"artifact_id": "${{ steps.upload.outputs.artifact-id }}"},
        )
        sbom_steps = jobs["sbom"]["steps"]
        self.assertEqual(len(sbom_steps), 5)
        self.assertTrue(str(sbom_steps[0].get("uses", "")).startswith("actions/checkout@"))
        self.assertEqual(sbom_steps[0].get("with"), {"persist-credentials": False})
        self.assertEqual(sbom_steps[1].get("uses"), val_steps[1].get("uses"))
        self.assertEqual(sbom_steps[1].get("with"), {"toolchain": expected_toolchain})
        trivy_step = sbom_steps[2]
        self.assertTrue(str(trivy_step.get("uses", "")).startswith("aquasecurity/setup-trivy@"))
        trivy_with = trivy_step.get("with") or {}
        self.assertRegex(str(trivy_with.get("version", "")), r"^v\d+\.\d+\.\d+$")
        self.assertIs(trivy_with.get("cache"), False)
        gen_step = sbom_steps[3]
        self.assertEqual(
            gen_step.get("env"),
            {
                "RELEASE_TAG": "${{ needs.validate.outputs.tag }}",
                "RELEASE_VERSION": "${{ needs.validate.outputs.version }}",
                "RELEASE_COMMIT": "${{ github.sha }}",
                "RELEASE_REPO": "${{ github.repository }}",
                "TRIVY_DISABLE_TELEMETRY": "true",
                "TRIVY_SKIP_VERSION_CHECK": "true",
            },
        )
        self.assertEqual(
            active_shell_lines(str(gen_step["run"])),
            [
                "set -euo pipefail",
                "mkdir -p release-artifacts",
                'sbom_name="ferrum-alloy-${RELEASE_TAG}.cdx.json"',
                'sbom_path="release-artifacts/${sbom_name}"',
                'commit_ts="$(git show -s --format=%cI "$RELEASE_COMMIT")"',
                'cargo metadata --locked --format-version 1 > "$RUNNER_TEMP/cargo-metadata.json"',
                "trivy fs --format cyclonedx --scanners '' --offline-scan --quiet --output \"$sbom_path\" Cargo.lock",
                'python3 -I ci/release_check.py normalize-sbom --input "$sbom_path" --tag "$RELEASE_TAG" --version "$RELEASE_VERSION" --commit "$RELEASE_COMMIT" --repo "$RELEASE_REPO" --timestamp "$commit_ts" --metadata "$RUNNER_TEMP/cargo-metadata.json"',
                '(cd release-artifacts && sha256sum -- "$sbom_name" > SHA256SUMS)',
                'python3 -I ci/release_check.py verify-sums --dir release-artifacts --tag "$RELEASE_TAG"',
                "cat release-artifacts/SHA256SUMS",
            ],
        )
        upload_step = sbom_steps[4]
        self.assertEqual(upload_step.get("id"), "upload")
        self.assertTrue(str(upload_step.get("uses", "")).startswith("actions/upload-artifact@"))
        upload_with = upload_step.get("with") or {}
        self.assertEqual(
            upload_with.get("name"),
            "release-sbom-${{ needs.validate.outputs.tag }}-attempt-${{ github.run_attempt }}",
        )
        upload_paths = [line.strip() for line in str(upload_with.get("path", "")).splitlines() if line.strip()]
        self.assertEqual(
            upload_paths,
            [
                "release-artifacts/ferrum-alloy-${{ needs.validate.outputs.tag }}.cdx.json",
                "release-artifacts/SHA256SUMS",
            ],
        )
        self.assertEqual(upload_with.get("if-no-files-found"), "error")
        self.assertEqual(upload_with.get("retention-days"), 30)

        self.assertEqual(jobs["attest"]["needs"], ["validate", "sbom"])
        attest_steps = jobs["attest"]["steps"]
        self.assertEqual(len(attest_steps), 3)
        attest_dl, verify_step, attest_action = attest_steps
        self.assertTrue(str(attest_dl.get("uses", "")).startswith("actions/download-artifact@"))
        self.assertEqual(
            attest_dl.get("with"),
            {"artifact-ids": "${{ needs.sbom.outputs.artifact_id }}", "path": "artifacts"},
        )
        self.assertEqual(verify_step.get("working-directory"), "artifacts")
        self.assertEqual(verify_step.get("env"), {"RELEASE_TAG": "${{ needs.validate.outputs.tag }}"})
        self.assertEqual(
            active_shell_lines(str(verify_step["run"])),
            [
                "set -euo pipefail",
                'expected="ferrum-alloy-${RELEASE_TAG}.cdx.json"',
                'if [ ! -f "$expected" ] || [ -L "$expected" ]; then',
                'echo "::error::expected regular file \'${expected}\'"',
                "exit 1",
                "fi",
                "if [ ! -f SHA256SUMS ] || [ -L SHA256SUMS ]; then",
                'echo "::error::expected regular file \'SHA256SUMS\'"',
                "exit 1",
                "fi",
                '[ "$(find . -mindepth 1 -maxdepth 1 | wc -l)" -eq 2 ]',
                '[ "$(wc -l < SHA256SUMS)" -eq 1 ]',
                'actual_name="$(awk \'NF==2 {print $2}\' SHA256SUMS)"',
                'if [ "$actual_name" != "$expected" ]; then',
                'echo "::error::SHA256SUMS references \'${actual_name}\', expected \'${expected}\'"',
                "exit 1",
                "fi",
                "sha256sum --strict -c SHA256SUMS",
            ],
        )
        self.assertTrue(str(attest_action.get("uses", "")).startswith("actions/attest-build-provenance@"))
        self.assertEqual(
            attest_action.get("with"),
            {
                "subject-path": "artifacts/ferrum-alloy-${{ needs.validate.outputs.tag }}.cdx.json",
                "create-storage-record": False,
            },
        )

        self.assertEqual(
            jobs["release"]["needs"], ["validate", "sbom", "attest", "crates-package", "crates-attest"]
        )
        self.assertEqual(
            jobs["release"]["concurrency"],
            {"group": "release-publish", "cancel-in-progress": False, "queue": "max"},
        )
        release_steps = jobs["release"]["steps"]
        self.assertEqual(len(release_steps), 4)
        rel_co, rel_dl, rel_verify, rel_pub = release_steps
        self.assertTrue(str(rel_co.get("uses", "")).startswith("actions/checkout@"))
        self.assertEqual(rel_co.get("with"), {"persist-credentials": False})
        self.assertTrue(str(rel_dl.get("uses", "")).startswith("actions/download-artifact@"))
        self.assertEqual(
            rel_dl.get("with"),
            {"artifact-ids": "${{ needs.sbom.outputs.artifact_id }}", "path": "artifacts"},
        )
        self.assertEqual(rel_verify.get("env"), {"RELEASE_TAG": "${{ needs.validate.outputs.tag }}"})
        self.assertEqual(
            active_shell_lines(str(rel_verify["run"])),
            [
                "set -euo pipefail",
                'python3 -I ci/release_check.py verify-sums --dir artifacts --tag "$RELEASE_TAG"',
            ],
        )
        self.assertEqual(
            rel_pub.get("env"),
            {
                "GH_TOKEN": "${{ github.token }}",
                "GH_REPO": "${{ github.repository }}",
                "RELEASE_TAG": "${{ needs.validate.outputs.tag }}",
                "RELEASE_SHA": "${{ github.sha }}",
            },
        )
        self.assertEqual(
            active_shell_lines(str(rel_pub["run"])),
            [
                "set -euo pipefail",
                'python3 -I ci/release_check.py publish --repo "$GH_REPO" --tag "$RELEASE_TAG" --sha "$RELEASE_SHA" --sbom "artifacts/ferrum-alloy-${RELEASE_TAG}.cdx.json" --sums "artifacts/SHA256SUMS" --notes "docs/releases/${RELEASE_TAG}.md"',
            ],
        )

    def test_crates_io_job_publishes_last_with_a_step_scoped_token(self):
        job = self.wf["jobs"]["crates-io"]
        # Last: a crates.io version is permanent, so it goes out only after
        # the GitHub Release did, and only archives crates-package verified
        # and crates-attest attested.
        self.assertEqual(job["needs"], ["validate", "release", "crates-package", "crates-attest"])
        self.assertEqual(
            job["concurrency"],
            {"group": "crates-io-publish", "cancel-in-progress": False, "queue": "max"},
        )
        self.assertNotIn("env", job)
        steps = [s for s in job["steps"] if isinstance(s, dict)]
        token_steps = [s for s in steps if "CARGO_REGISTRY_TOKEN" in str(s.get("env", {}))]
        self.assertEqual(len(token_steps), 1)
        publish = token_steps[0]
        self.assertEqual(
            publish["env"],
            {
                "CARGO_REGISTRY_TOKEN": "${{ secrets.CARGO_REGISTRY_TOKEN }}",
                "RELEASE_VERSION": "${{ needs.validate.outputs.version }}",
            },
        )
        self.assertIn(
            'python3 -I ci/publish_crates.py --expect-version "$RELEASE_VERSION" '
            '--archives "$RUNNER_TEMP/crate-archives"',
            publish["run"],
        )
        self.assertNotIn("--dry-run", publish["run"])
        download = steps[-2]
        self.assertTrue(str(download.get("uses", "")).startswith("actions/download-artifact@"))
        self.assertEqual(
            download["with"],
            {
                "artifact-ids": "${{ needs.crates-package.outputs.artifact_id }}",
                "path": "${{ runner.temp }}/crate-archives",
            },
        )
        # The token step is the job's last: nothing runs after it with the
        # registry credentials still in the cargo environment.
        self.assertIs(steps[-1], publish)

    def test_crates_are_built_and_attested_without_the_token(self):
        # Verifying a package builds it, which runs dependency build scripts
        # and proc macros; that happens where no secret exists.
        jobs = self.wf["jobs"]
        package, attest = jobs["crates-package"], jobs["crates-attest"]
        self.assertEqual(package["needs"], "validate")
        self.assertEqual(attest["needs"], ["validate", "crates-package"])
        for job in (package, attest):
            self.assertNotIn("secrets.", json.dumps(job))
        verify = next(s for s in package["steps"] if "publish_crates.py" in str(s.get("run", "")))
        self.assertIn(
            'python3 -I ci/publish_crates.py --dry-run --expect-version "$RELEASE_VERSION" '
            "--package-dir crate-archives",
            verify["run"],
        )
        self.assertEqual(verify["env"], {"RELEASE_VERSION": "${{ needs.validate.outputs.version }}"})
        self.assertEqual(package["outputs"], {"artifact_id": "${{ steps.upload.outputs.artifact-id }}"})
        attest_uses = [str(s.get("uses", "")) for s in attest["steps"]]
        self.assertFalse(any(u.startswith("actions/checkout@") for u in attest_uses))
        provenance = next(s for s in attest["steps"] if "attest-build-provenance" in str(s.get("uses")))
        self.assertEqual(provenance["with"]["subject-path"], "crate-archives/*.crate")

    def test_only_the_library_and_cli_crates_are_publishable(self):
        metadata = json.loads(
            subprocess.run(
                ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
                cwd=REPO,
                check=True,
                capture_output=True,
                text=True,
            ).stdout
        )
        members = set(metadata["workspace_members"])
        publishable = sorted(
            p["name"]
            for p in metadata["packages"]
            # The helper's own rule: any registry, or a list naming crates-io.
            if p["id"] in members
            and (p.get("publish") is None or "crates-io" in p["publish"])
        )
        self.assertEqual(
            publishable,
            [
                "ferrum-alloy",
                "ferrum-alloy-cli",
                "ferrum-alloy-diagnostics",
                "ferrum-alloy-edge",
                "ferrum-alloy-telemetry",
            ],
        )

    def test_ci_workflow_runs_pinned_release_sbom_and_lockfile_smoke_test(self):
        ci_wf = parse_workflow_yaml((REPO / ".github/workflows/ci.yml").read_text(encoding="utf-8"))
        dep_steps = ci_wf["jobs"]["dependencies"]["steps"]
        rel_toolchain_step = self.wf["jobs"]["validate"]["steps"][1]
        rel_trivy_step = self.wf["jobs"]["sbom"]["steps"][2]

        ci_toolchain = next(
            s for s in dep_steps if str(s.get("uses", "")).startswith("dtolnay/rust-toolchain@")
        )
        ci_trivy = next(
            s for s in dep_steps if str(s.get("uses", "")).startswith("aquasecurity/setup-trivy@")
        )
        self.assertEqual(ci_toolchain.get("uses"), rel_toolchain_step.get("uses"))
        self.assertEqual(ci_toolchain.get("with"), rel_toolchain_step.get("with"))
        self.assertEqual(ci_trivy.get("uses"), rel_trivy_step.get("uses"))
        self.assertEqual(ci_trivy.get("with"), rel_trivy_step.get("with"))

        smoke_idx = next(
            i for i, s in enumerate(dep_steps) if s.get("name") == "Release SBOM and lockfile smoke test"
        )
        deny_idx = next(
            i for i, s in enumerate(dep_steps) if str(s.get("run", "")).strip() == "cargo deny check"
        )
        self.assertLess(smoke_idx, deny_idx, "smoke test must run before unlocked cargo deny check")

        smoke = dep_steps[smoke_idx]
        self.assertNotIn("if", smoke)
        self.assertNotIn("continue-on-error", smoke)
        self.assertEqual(
            smoke.get("env"),
            {
                "RELEASE_REPO": "${{ github.repository }}",
                "TRIVY_DISABLE_TELEMETRY": "true",
                "TRIVY_SKIP_VERSION_CHECK": "true",
            },
        )
        self.assertEqual(
            active_shell_lines(str(smoke["run"])),
            [
                "set -euo pipefail",
                'git show "${GITHUB_SHA}:Cargo.lock" | cmp - Cargo.lock',
                'stale_dir="$(mktemp -d "$RUNNER_TEMP/stale-lock.XXXXXX")"',
                'sbom_dir="$(mktemp -d "$RUNNER_TEMP/sbom-smoke.XXXXXX")"',
                'meta_file="$RUNNER_TEMP/cargo-metadata-smoke.json"',
                'trap \'rm -rf "$stale_dir" "$sbom_dir" "$meta_file"\' EXIT',
                'cargo metadata --locked --format-version 1 > "$meta_file"',
                'version="$(python3 -I -c \'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["workspace"]["package"]["version"])\')"',
                'tag="v${version}"',
                'python3 -I ci/release_check.py tag --tag "$tag" --metadata "$meta_file" > /dev/null',
                'mkdir -p "$stale_dir/dep-a/src" "$stale_dir/dep-b/src" "$stale_dir/app/src"',
                'printf \'[package]\\nname = "dep-a"\\nversion = "0.1.0"\\nedition = "2024"\\n\' > "$stale_dir/dep-a/Cargo.toml"',
                'printf \'pub fn a() {}\\n\' > "$stale_dir/dep-a/src/lib.rs"',
                'printf \'[package]\\nname = "dep-b"\\nversion = "0.1.0"\\nedition = "2024"\\n\' > "$stale_dir/dep-b/Cargo.toml"',
                'printf \'pub fn b() {}\\n\' > "$stale_dir/dep-b/src/lib.rs"',
                'printf \'[package]\\nname = "app"\\nversion = "0.1.0"\\nedition = "2024"\\n[dependencies]\\ndep-a = { path = "../dep-a" }\\n\' > "$stale_dir/app/Cargo.toml"',
                'printf \'fn main() {}\\n\' > "$stale_dir/app/src/main.rs"',
                'cargo generate-lockfile --manifest-path "$stale_dir/app/Cargo.toml" --offline',
                'cargo metadata --manifest-path "$stale_dir/app/Cargo.toml" --locked --offline --format-version 1 > /dev/null',
                'printf \'dep-b = { path = "../dep-b" }\\n\' >> "$stale_dir/app/Cargo.toml"',
                'if cargo metadata --manifest-path "$stale_dir/app/Cargo.toml" --locked --offline --format-version 1 > /dev/null 2>&1; then',
                'echo "::error::cargo metadata --locked unexpectedly accepted a stale Cargo.lock"',
                "exit 1",
                "fi",
                'git show "${GITHUB_SHA}:Cargo.lock" | cmp - Cargo.lock',
                'sbom_name="ferrum-alloy-${tag}.cdx.json"',
                'commit_sha="$(git rev-parse HEAD)"',
                'commit_ts="$(git show -s --format=%cI "$commit_sha")"',
                "for i in 1 2; do",
                'out="$sbom_dir/run-${i}"',
                'mkdir -p "$out"',
                "trivy fs --format cyclonedx --scanners '' --offline-scan --quiet --output \"$out/$sbom_name\" Cargo.lock",
                'python3 -I ci/release_check.py normalize-sbom --input "$out/$sbom_name" --tag "$tag" --version "$version" --commit "$commit_sha" --repo "$RELEASE_REPO" --timestamp "$commit_ts" --metadata "$meta_file"',
                '(cd "$out" && sha256sum -- "$sbom_name" > SHA256SUMS)',
                'python3 -I ci/release_check.py verify-sums --dir "$out" --tag "$tag"',
                "done",
                'cmp "$sbom_dir/run-1/$sbom_name" "$sbom_dir/run-2/$sbom_name"',
                'cmp "$sbom_dir/run-1/SHA256SUMS" "$sbom_dir/run-2/SHA256SUMS"',
            ],
        )


if __name__ == "__main__":
    unittest.main()
