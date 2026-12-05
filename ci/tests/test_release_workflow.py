"""Tests for ci/release_check.py and .github/workflows/release.yml contracts.

Run: python3 -I -m unittest discover -s ci/tests -p 'test_*.py' -v
"""

from __future__ import annotations

import hashlib
import json
import os
import re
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
JOB_START = re.compile(r"^  [a-z][a-z0-9-]*:\n", re.MULTILINE)
USES_LINE = re.compile(r"^\s*(?:-\s*)?uses:\s*([^\s#]+)", re.MULTILINE)
PINNED_ACTION = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(?:/[A-Za-z0-9_./-]+)?@[0-9a-f]{40}$")
RUN_BLOCK = re.compile(r"^        run: \|\n((?:(?: {10}.*)?\n)+)", re.MULTILINE)


def job_block(text: str, name: str) -> str:
    start = text.index(f"\n  {name}:\n") + 1
    rest = text[start + 1 :]
    following = JOB_START.search(rest)
    return text[start:] if following is None else text[start : start + 1 + following.start()]


def make_workspace(
    root: Path,
    *,
    version: str = "1.2.3",
    dep_path: str = "crates/ferrum-alloy",
    dep_version: str | None = None,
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

[[package]]
name = "ferrum-alloy-cli"
version = "{lock_ver}"

[[package]]
name = "example-minimal"
version = "{lock_ver}"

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
        {"ref": "pkg:cargo/ferrum-alloy-cli@1.2.3", "dependsOn": ["pkg:cargo/ferrum-alloy@1.2.3"]},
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
        self.on_before_patch: Any = None
        self.on_after_patch: Any = None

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
            return self.ref_response

        if method == "GET" and path.startswith("git/tags/"):
            sha = path.removeprefix("git/tags/")
            if sha not in self.tag_objects:
                raise release_check.ReleaseError(f"missing tag object {sha}")
            return self.tag_objects[sha]

        if method == "GET" and path == f"releases/tags/{self.tag}":
            for rel in self.releases:
                if not rel["draft"] and rel["tag_name"] == self.tag:
                    return rel
            if allow_404:
                return None
            raise release_check.ReleaseError("HTTP 404")

        if method == "GET" and path == "releases":
            return list(self.releases)

        if method == "POST" and path == "releases/generate-notes":
            assert body is not None
            return {"name": body["tag_name"], "body": f"## Generated notes for {body['tag_name']}\n"}

        if method == "POST" and path == "releases":
            assert body is not None
            rel_id = self._next_release_id
            self._next_release_id += 1
            rel = {
                "id": rel_id,
                "tag_name": body["tag_name"],
                "name": body["name"],
                "body": body["body"],
                "draft": bool(body["draft"]),
                "upload_url": f"https://uploads.github.com/repos/{self.repo}/releases/{rel_id}/assets{{?name,label}}",
                "assets": [],
            }
            self.releases.append(rel)
            return rel

        if method == "PATCH" and path.startswith("releases/"):
            rel_id = int(path.removeprefix("releases/"))
            if self.on_before_patch is not None:
                self.on_before_patch(self)
            assert body is not None
            for rel in self.releases:
                if rel["id"] == rel_id:
                    rel.update(body)
                    if self.on_after_patch is not None:
                        self.on_after_patch(self)
                    return rel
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

    def test_tag_validation_enforces_equivalent_paths_globs_and_strict_bool(self):
        # `./crates/ferrum-alloy` dependency with stale version must be caught.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", dep_path="./crates/ferrum-alloy", dep_version="1.2.2")
            with self.assertRaisesRegex(release_check.ReleaseError, "workspace.dependencies"):
                release_check.validate_tag("v1.2.3", root)

        # `./crates/*` member path and `crates/*` glob must both resolve and validate.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", members=["./crates/ferrum-alloy", "crates/*"])
            self.assertEqual(release_check.validate_tag("v1.2.3", root), "1.2.3")

        # `version.workspace = 1` (integer, not strict bool True) must fail.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", crate_version_line="version.workspace = 1")
            with self.assertRaisesRegex(release_check.ReleaseError, "version.workspace = true"):
                release_check.validate_tag("v1.2.3", root)

        # Explicit literal version instead of inheritance must fail.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", crate_version_line='version = "1.2.3"')
            with self.assertRaisesRegex(release_check.ReleaseError, "version.workspace = true"):
                release_check.validate_tag("v1.2.3", root)

        # Stale Cargo.lock or missing Cargo.lock must fail.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", lock_version="1.2.2")
            with self.assertRaisesRegex(release_check.ReleaseError, "Cargo.lock"):
                release_check.validate_tag("v1.2.3", root)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3", create_lock=False)
            with self.assertRaisesRegex(release_check.ReleaseError, "Cargo.lock"):
                release_check.validate_tag("v1.2.3", root)


class ReleaseCheckSbomTests(unittest.TestCase):
    def test_normalize_sbom_is_reproducible_and_rewrites_local_workspace_purls(self):
        commit = "a" * 40
        ts = "2026-12-05T01:24:52-05:00"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")

            sbom_a = root / "scan-a.cdx.json"
            sbom_b = root / "scan-b.cdx.json"
            sbom_a.write_text(
                json.dumps(
                    sample_trivy_sbom(
                        serial="urn:uuid:aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
                        timestamp="2026-12-05T09:00:01+00:00",
                        root_ref="bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb",
                        lock_ref="cccccccc-cccc-cccc-cccc-cccccccccccc",
                        reverse_order=False,
                    )
                ),
                encoding="utf-8",
            )
            sbom_b.write_text(
                json.dumps(
                    sample_trivy_sbom(
                        serial="urn:uuid:dddddddd-dddd-dddd-dddd-dddddddddddd",
                        timestamp="2026-12-05T10:30:45+00:00",
                        root_ref="eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee",
                        lock_ref="ffffffff-ffff-ffff-ffff-ffffffffffff",
                        reverse_order=True,
                    )
                ),
                encoding="utf-8",
            )

            count_a = release_check.normalize_sbom(
                sbom_a,
                tag="v1.2.3",
                version="1.2.3",
                commit=commit,
                repo="ferrum-edge/ferrum-alloy",
                timestamp=ts,
                root=root,
            )
            count_b = release_check.normalize_sbom(
                sbom_b,
                tag="v1.2.3",
                version="1.2.3",
                commit=commit,
                repo="ferrum-edge/ferrum-alloy",
                timestamp=ts,
                root=root,
            )
            self.assertEqual(count_a, 5)
            self.assertEqual(count_b, 5)

            # Byte-for-byte reproducibility across independent scans.
            bytes_a = sbom_a.read_bytes()
            bytes_b = sbom_b.read_bytes()
            self.assertEqual(bytes_a, bytes_b)

            doc = json.loads(bytes_a.decode("utf-8"))
            self.assertEqual(doc["metadata"]["timestamp"], "2026-12-05T06:24:52+00:00")
            root_comp = doc["metadata"]["component"]
            self.assertEqual(root_comp["name"], "ferrum-alloy")
            self.assertEqual(root_comp["version"], "1.2.3")
            self.assertEqual(root_comp["purl"], "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3")

            by_name = {c["name"]: c for c in doc["components"]}
            # Unpublished workspace crates use pkg:github/...#<member>, never pkg:cargo/...
            self.assertEqual(
                by_name["ferrum-alloy"]["purl"],
                "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#crates/ferrum-alloy",
            )
            self.assertEqual(
                by_name["ferrum-alloy-cli"]["purl"],
                "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#crates/ferrum-alloy-cli",
            )
            self.assertEqual(
                by_name["example-minimal"]["purl"],
                "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3#examples/minimal",
            )
            # External crates.io dependencies keep their pkg:cargo/ identity.
            self.assertEqual(by_name["serde"]["purl"], "pkg:cargo/serde@1.0.229")

            # Every dependency reference points to a real bom-ref in the document.
            known_refs = {root_comp["bom-ref"]} | {c["bom-ref"] for c in doc["components"]}
            for dep in doc["dependencies"]:
                self.assertIn(dep["ref"], known_refs)
                for target in dep.get("dependsOn", []):
                    self.assertIn(target, known_refs)

    def test_verify_sums_and_release_assets(self):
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

            (art / "extra.txt").write_text("oops", encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "expected exactly"):
                release_check.verify_sums(art, "v1.2.3")
            (art / "extra.txt").unlink()

            dl = root / "downloaded"
            dl.mkdir()
            (dl / sbom_name).write_bytes(sbom_bytes)
            (dl / "SHA256SUMS").write_text(f"{digest}  {sbom_name}\n", encoding="utf-8")
            self.assertEqual(
                release_check.check_release_assets(art / sbom_name, art / "SHA256SUMS", dl),
                ["SHA256SUMS", sbom_name],
            )

            (dl / sbom_name).write_bytes(b'{"bomFormat": "CycloneDX", "tampered": true}\n')
            with self.assertRaisesRegex(release_check.ReleaseError, "SHA-256"):
                release_check.check_release_assets(art / sbom_name, art / "SHA256SUMS", dl)

            link = art / "link.json"
            os.symlink(art / sbom_name, link)
            with self.assertRaisesRegex(release_check.ReleaseError, "non-regular"):
                release_check.verify_sums(art, "v1.2.3")
            link.unlink()

    def test_cli_entrypoint_tag_subcommand(self):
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

    def test_fresh_publish_and_full_rerun_succeed_with_reproducible_sbom(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom1, sums1 = self._prepare_artifacts(root, "v1.2.3", seed="1")
            notes = root / "docs/releases/v1.2.3.md"
            notes.parent.mkdir(parents=True)
            notes.write_text("# Ferrum Alloy v1.2.3\n\nRelease notes.\n", encoding="utf-8")

            # Use 7 nested annotated tag hops (> old 5-hop limit).
            api = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit, nested_tag_hops=7)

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
            self.assertEqual(len(api.releases), 1)
            published = api.releases[0]
            self.assertFalse(published["draft"])
            self.assertNotIn(release_check.WORKFLOW_DRAFT_MARKER, published["body"])
            self.assertEqual(published["body"], "# Ferrum Alloy v1.2.3\n\nRelease notes.\n")
            self.assertEqual(
                sorted(a["name"] for a in published["assets"]),
                ["SHA256SUMS", "ferrum-alloy-v1.2.3.cdx.json"],
            )

            # Full rerun with freshly generated Trivy scan (different UUIDs/timestamps)
            # reproduces identical normalized bytes and passes idempotently.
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

    def test_generated_notes_fallback_and_notes_validation(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom, sums = self._prepare_artifacts(root, "v1.2.3", seed="1")
            api = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)

            # Missing notes file falls back to GitHub generate-notes.
            missing = root / "docs/releases/v1.2.3.md"
            outcome = release_check.publish_release(
                repo="ferrum-edge/ferrum-alloy",
                tag="v1.2.3",
                expected_sha=commit,
                sbom_path=sbom,
                sums_path=sums,
                notes_path=missing,
                api=api,
            )
            self.assertEqual(outcome, "created")
            self.assertIn("Generated notes for v1.2.3", api.releases[0]["body"])

            # Empty notes file is rejected before creating a draft.
            api2 = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            missing.parent.mkdir(parents=True, exist_ok=True)
            missing.write_text("   \n", encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "empty"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api2,
                )
            self.assertEqual(api2.releases, [])

            # Symlink notes file is rejected.
            target = root / "other.md"
            target.write_text("hi\n", encoding="utf-8")
            missing.unlink()
            os.symlink(target, missing)
            with self.assertRaisesRegex(release_check.ReleaseError, "symlink"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=missing,
                    api=api2,
                )

    def test_resumes_workflow_owned_draft_and_refuses_maintainer_draft(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom, sums = self._prepare_artifacts(root, "v1.2.3", seed="1")
            notes = root / "docs/releases/v1.2.3.md"
            notes.parent.mkdir(parents=True)
            notes.write_text("Real notes\n", encoding="utf-8")

            # Maintainer-owned draft (no marker) must be refused untouched.
            api_maint = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_maint.releases.append(
                {
                    "id": 99,
                    "tag_name": "v1.2.3",
                    "name": "v1.2.3",
                    "body": "WIP maintainer draft",
                    "draft": True,
                    "upload_url": "https://uploads.github.com/repos/ferrum-edge/ferrum-alloy/releases/99/assets{?name,label}",
                    "assets": [],
                }
            )
            with self.assertRaisesRegex(release_check.ReleaseError, "not owned by this workflow"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=notes,
                    api=api_maint,
                )
            self.assertTrue(api_maint.releases[0]["draft"])

            # Workflow-owned interrupted draft with stale asset is cleanly reconciled and published.
            api_wf = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_wf.releases.append(
                {
                    "id": 101,
                    "tag_name": "v1.2.3",
                    "name": "v1.2.3",
                    "body": f"{release_check.WORKFLOW_DRAFT_MARKER}\nold partial",
                    "draft": True,
                    "upload_url": "https://uploads.github.com/repos/ferrum-edge/ferrum-alloy/releases/101/assets{?name,label}",
                    "assets": [
                        {
                            "id": 501,
                            "name": "ferrum-alloy-v1.2.3.cdx.json",
                            "state": "starter",
                            "digest": "sha256:" + "0" * 64,
                        },
                        {
                            "id": 502,
                            "name": "stray.txt",
                            "state": "uploaded",
                            "digest": "sha256:" + "1" * 64,
                        },
                    ],
                }
            )
            outcome = release_check.publish_release(
                repo="ferrum-edge/ferrum-alloy",
                tag="v1.2.3",
                expected_sha=commit,
                sbom_path=sbom,
                sums_path=sums,
                notes_path=notes,
                api=api_wf,
            )
            self.assertEqual(outcome, "resumed-draft")
            rel = api_wf.releases[0]
            self.assertFalse(rel["draft"])
            self.assertEqual(rel["body"], "Real notes\n")
            self.assertEqual(
                sorted(a["name"] for a in rel["assets"]),
                ["SHA256SUMS", "ferrum-alloy-v1.2.3.cdx.json"],
            )

    def test_moved_tag_cyclic_tag_and_prefix_array_ref_are_rejected(self):
        commit = "a" * 40
        other_commit = "b" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom, sums = self._prepare_artifacts(root, "v1.2.3", seed="1")
            notes = root / "docs/releases/v1.2.3.md"
            notes.parent.mkdir(parents=True)
            notes.write_text("Notes\n", encoding="utf-8")

            # Prefix-array response from /git/ref/tags/<tag> is rejected.
            api_arr = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_arr.ref_response = [{"ref": "refs/tags/v1.2.3-rc1", "object": {"type": "commit", "sha": commit}}]
            with self.assertRaisesRegex(release_check.ReleaseError, "exact remote tag ref"):
                release_check.resolve_tag_commit(api_arr, "ferrum-edge/ferrum-alloy", "v1.2.3")

            # Cyclic annotated tag object is rejected.
            api_cyc = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            cyc_sha = "c" * 40
            api_cyc.ref_response = {"ref": "refs/tags/v1.2.3", "object": {"type": "tag", "sha": cyc_sha}}
            api_cyc.tag_objects = {cyc_sha: {"sha": cyc_sha, "object": {"type": "tag", "sha": cyc_sha}}}
            with self.assertRaisesRegex(release_check.ReleaseError, "cyclic"):
                release_check.resolve_tag_commit(api_cyc, "ferrum-edge/ferrum-alloy", "v1.2.3")

            # Tag moved immediately before publish leaves draft unpublished and fails.
            api_move_before = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_move_before.set_tag_target(other_commit)
            with self.assertRaisesRegex(release_check.ReleaseError, "refusing to publish"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=notes,
                    api=api_move_before,
                )

            # Tag moved during publish is caught by post-publish check.
            api_move_during = FakeGitHubApi("ferrum-edge/ferrum-alloy", "v1.2.3", commit)
            api_move_during.on_after_patch = lambda client: client.set_tag_target(other_commit)
            with self.assertRaisesRegex(release_check.ReleaseError, "refusing to publish"):
                release_check.publish_release(
                    repo="ferrum-edge/ferrum-alloy",
                    tag="v1.2.3",
                    expected_sha=commit,
                    sbom_path=sbom,
                    sums_path=sums,
                    notes_path=notes,
                    api=api_move_during,
                )


class ReleaseWorkflowContractTests(unittest.TestCase):
    def setUp(self):
        self.workflow = WORKFLOW.read_text(encoding="utf-8")

    def test_triggers_concurrency_and_least_privilege_permissions(self):
        self.assertIn("on:\n  push:\n    tags:\n      - \"v*\"\n", self.workflow)
        self.assertNotIn("pull_request", self.workflow)
        self.assertNotIn("workflow_dispatch", self.workflow)
        self.assertIn("cancel-in-progress: false\n", self.workflow)
        self.assertIn("permissions: {}\n", self.workflow)
        self.assertNotIn("secrets.", self.workflow)

        validate = job_block(self.workflow, "validate")
        sbom = job_block(self.workflow, "sbom")
        attest = job_block(self.workflow, "attest")
        release = job_block(self.workflow, "release")

        self.assertIn("    permissions:\n      contents: read\n", validate)
        self.assertNotIn(": write", validate)
        self.assertIn("    permissions:\n      contents: read\n", sbom)
        self.assertNotIn(": write", sbom)

        self.assertIn("    permissions:\n      id-token: write\n      attestations: write\n", attest)
        self.assertNotIn("contents: write", attest)
        self.assertNotIn("actions/checkout", attest)

        self.assertIn("    permissions:\n      contents: write\n", release)
        self.assertNotIn("id-token: write", release)
        self.assertNotIn("attestations: write", release)

    def test_all_actions_are_pinned_by_full_40_hex_commit_sha(self):
        uses = USES_LINE.findall(self.workflow)
        self.assertGreaterEqual(len(uses), 7)
        for ref in uses:
            self.assertRegex(ref, PINNED_ACTION, f"unpinned action reference: {ref}")

        checkout_count = self.workflow.count("actions/checkout@")
        self.assertGreaterEqual(checkout_count, 3)
        self.assertEqual(self.workflow.count("persist-credentials: false"), checkout_count)

    def test_no_untrusted_ref_interpolation_in_run_blocks(self):
        for match in RUN_BLOCK.finditer(self.workflow):
            body = match.group(1)
            self.assertNotIn("${{", body, f"expression interpolated directly inside run block:\n{body}")

    def test_workflow_uses_attempt_scoped_artifact_ids_reproducible_sbom_and_publish_helper(self):
        validate = job_block(self.workflow, "validate")
        self.assertIn('ci/release_check.py tag --tag "$RELEASE_TAG"', validate)
        self.assertIn('git merge-base --is-ancestor "$GITHUB_SHA" refs/remotes/origin/main', validate)

        sbom = job_block(self.workflow, "sbom")
        self.assertIn("aquasecurity/setup-trivy@", sbom)
        self.assertRegex(sbom, r"version:\s*v\d+\.\d+\.\d+")
        self.assertNotIn("version: latest", sbom)
        self.assertIn("--timestamp \"$commit_ts\"", sbom)
        self.assertIn("artifact_id: ${{ steps.upload.outputs.artifact-id }}", sbom)
        self.assertIn("attempt-${{ github.run_attempt }}", sbom)

        attest = job_block(self.workflow, "attest")
        self.assertIn("artifact-ids: ${{ needs.sbom.outputs.artifact_id }}", attest)
        self.assertIn("actions/attest-build-provenance@", attest)
        self.assertIn("create-storage-record: false", attest)
        self.assertIn("ferrum-alloy-${{ needs.validate.outputs.tag }}.cdx.json", attest)

        release = job_block(self.workflow, "release")
        self.assertIn("needs: [validate, sbom, attest]", release)
        self.assertIn("artifact-ids: ${{ needs.sbom.outputs.artifact_id }}", release)
        self.assertIn("ci/release_check.py publish", release)
        self.assertIn("--notes \"docs/releases/${RELEASE_TAG}.md\"", release)


if __name__ == "__main__":
    unittest.main()
