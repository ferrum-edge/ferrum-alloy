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
    dep_version: str | None = None,
    crate_inherits: bool = True,
    lock_version: str | None = None,
    license_id: str = "PolyForm-Noncommercial-1.0.0",
    create_lock: bool = True,
) -> None:
    dep_ver = version if dep_version is None else dep_version
    lock_ver = version if lock_version is None else lock_version
    (root / "Cargo.toml").write_text(
        f"""
[workspace]
members = ["crates/ferrum-alloy", "crates/ferrum-alloy-cli", "examples/minimal"]

[workspace.package]
version = "{version}"
license = "{license_id}"

[workspace.dependencies]
ferrum-alloy = {{ path = "crates/ferrum-alloy", version = "{dep_ver}" }}
""".lstrip(),
        encoding="utf-8",
    )
    for crate_name in ("ferrum-alloy", "ferrum-alloy-cli"):
        crate_dir = root / "crates" / crate_name
        crate_dir.mkdir(parents=True, exist_ok=True)
        ver_line = "version.workspace = true" if crate_inherits else f'version = "{version}"'
        (crate_dir / "Cargo.toml").write_text(
            f'[package]\nname = "{crate_name}"\n{ver_line}\n',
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
name = "serde"
version = "1.0.229"
source = "registry+https://github.com/rust-lang/crates.io-index"
""".lstrip(),
            encoding="utf-8",
        )


def sample_trivy_sbom() -> dict:
    return {
        "$schema": "http://cyclonedx.org/schema/bom-1.7.schema.json",
        "bomFormat": "CycloneDX",
        "specVersion": "1.7",
        "serialNumber": "urn:uuid:00000000-0000-0000-0000-000000000001",
        "version": 1,
        "metadata": {
            "timestamp": "2026-12-05T00:00:00+00:00",
            "component": {
                "bom-ref": "00000000-0000-0000-0000-000000000002",
                "type": "application",
                "name": "Cargo.lock",
                "properties": [
                    {"name": "aquasecurity:trivy:SchemaVersion", "value": "2"},
                ],
            },
        },
        "components": [
            {
                "bom-ref": "00000000-0000-0000-0000-000000000003",
                "type": "library",
                "name": "serde",
                "version": "1.0.229",
            }
        ],
    }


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

    def test_tag_validation_enforces_internal_dep_crate_and_lockfile_sync(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "dep-mismatch"
            root.mkdir()
            make_workspace(root, version="1.2.3", dep_version="1.2.2")
            with self.assertRaisesRegex(release_check.ReleaseError, "workspace.dependencies"):
                release_check.validate_tag("v1.2.3", root)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "no-inherit"
            root.mkdir()
            make_workspace(root, version="1.2.3", crate_inherits=False)
            with self.assertRaisesRegex(release_check.ReleaseError, "version.workspace = true"):
                release_check.validate_tag("v1.2.3", root)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "lock-mismatch"
            root.mkdir()
            make_workspace(root, version="1.2.3", lock_version="1.2.2")
            with self.assertRaisesRegex(release_check.ReleaseError, "Cargo.lock"):
                release_check.validate_tag("v1.2.3", root)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "no-lock"
            root.mkdir()
            make_workspace(root, version="1.2.3", create_lock=False)
            with self.assertRaisesRegex(release_check.ReleaseError, "Cargo.lock"):
                release_check.validate_tag("v1.2.3", root)


class ReleaseCheckSbomAndAssetTests(unittest.TestCase):
    def test_normalize_sbom_enriches_metadata_and_rejects_invalid_inputs(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_workspace(root, version="1.2.3")
            sbom_path = root / "ferrum-alloy-v1.2.3.cdx.json"
            sbom_path.write_text(json.dumps(sample_trivy_sbom()), encoding="utf-8")

            count = release_check.normalize_sbom(
                sbom_path,
                tag="v1.2.3",
                version="1.2.3",
                commit=commit,
                repo="ferrum-edge/ferrum-alloy",
                cargo_toml=root / "Cargo.toml",
            )
            self.assertEqual(count, 1)
            normalized = json.loads(sbom_path.read_text(encoding="utf-8"))
            comp = normalized["metadata"]["component"]
            self.assertEqual(comp["name"], "ferrum-alloy")
            self.assertEqual(comp["version"], "1.2.3")
            self.assertEqual(comp["purl"], "pkg:github/ferrum-edge/ferrum-alloy@v1.2.3")
            self.assertEqual(comp["licenses"], [{"license": {"id": "PolyForm-Noncommercial-1.0.0"}}])
            self.assertEqual(
                comp["externalReferences"],
                [{"type": "vcs", "url": f"https://github.com/ferrum-edge/ferrum-alloy/tree/{commit}"}],
            )
            self.assertEqual(
                comp["properties"],
                [
                    {"name": "source:file", "value": "Cargo.lock"},
                    {"name": "source:commit", "value": commit},
                    {"name": "source:tag", "value": "v1.2.3"},
                ],
            )

            # Empty components must fail.
            bad = sample_trivy_sbom()
            bad["components"] = []
            sbom_path.write_text(json.dumps(bad), encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "non-empty"):
                release_check.normalize_sbom(
                    sbom_path,
                    tag="v1.2.3",
                    version="1.2.3",
                    commit=commit,
                    repo="ferrum-edge/ferrum-alloy",
                    cargo_toml=root / "Cargo.toml",
                )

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

            # Extra file fails verify-sums.
            (art / "extra.txt").write_text("oops", encoding="utf-8")
            with self.assertRaisesRegex(release_check.ReleaseError, "expected exactly"):
                release_check.verify_sums(art, "v1.2.3")
            (art / "extra.txt").unlink()

            # Matching downloaded assets pass release-assets.
            dl = root / "downloaded"
            dl.mkdir()
            (dl / sbom_name).write_bytes(sbom_bytes)
            (dl / "SHA256SUMS").write_text(f"{digest}  {sbom_name}\n", encoding="utf-8")
            self.assertEqual(
                release_check.check_release_assets(art / sbom_name, art / "SHA256SUMS", dl),
                ["SHA256SUMS", sbom_name],
            )

            # Tampered downloaded SBOM fails release-assets.
            (dl / sbom_name).write_bytes(b'{"bomFormat": "CycloneDX", "tampered": true}\n')
            with self.assertRaisesRegex(release_check.ReleaseError, "SHA-256"):
                release_check.check_release_assets(art / sbom_name, art / "SHA256SUMS", dl)

            # Missing asset fails release-assets.
            (dl / sbom_name).unlink()
            with self.assertRaisesRegex(release_check.ReleaseError, "do not match expected"):
                release_check.check_release_assets(art / sbom_name, art / "SHA256SUMS", dl)

            # Symlink fails verify-sums.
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


class ReleaseWorkflowContractTests(unittest.TestCase):
    def setUp(self):
        self.workflow = WORKFLOW.read_text(encoding="utf-8")

    def test_triggers_concurrency_and_least_privilege_permissions(self):
        # Strictly tag push only.
        self.assertIn("on:\n  push:\n    tags:\n      - \"v*\"\n", self.workflow)
        self.assertNotIn("pull_request", self.workflow)
        self.assertNotIn("workflow_dispatch", self.workflow)

        # Never cancel an in-flight release.
        self.assertIn("cancel-in-progress: false\n", self.workflow)

        # Zero default permissions at workflow level; no secrets referenced.
        self.assertIn("permissions: {}\n", self.workflow)
        self.assertNotIn("secrets.", self.workflow)

        validate = job_block(self.workflow, "validate")
        sbom = job_block(self.workflow, "sbom")
        attest = job_block(self.workflow, "attest")
        release = job_block(self.workflow, "release")

        # Validate and sbom are strictly read-only.
        self.assertIn("    permissions:\n      contents: read\n", validate)
        self.assertNotIn(": write", validate)
        self.assertIn("    permissions:\n      contents: read\n", sbom)
        self.assertNotIn(": write", sbom)

        # Attest holds only id-token: write and attestations: write, and never checks out repo code.
        self.assertIn("    permissions:\n      id-token: write\n      attestations: write\n", attest)
        self.assertNotIn("contents: write", attest)
        self.assertNotIn("actions/checkout", attest)

        # Release holds only contents: write.
        self.assertIn("    permissions:\n      contents: write\n", release)
        self.assertNotIn("id-token: write", release)
        self.assertNotIn("attestations: write", release)

    def test_all_actions_are_pinned_by_full_40_hex_commit_sha(self):
        uses = USES_LINE.findall(self.workflow)
        self.assertGreaterEqual(len(uses), 7)
        for ref in uses:
            self.assertRegex(ref, PINNED_ACTION, f"unpinned action reference: {ref}")

        # Every checkout must disable credential persistence.
        checkout_count = self.workflow.count("actions/checkout@")
        self.assertGreaterEqual(checkout_count, 3)
        self.assertEqual(self.workflow.count("persist-credentials: false"), checkout_count)

    def test_no_untrusted_ref_interpolation_in_run_blocks(self):
        for match in RUN_BLOCK.finditer(self.workflow):
            body = match.group(1)
            self.assertNotIn("${{", body, f"expression interpolated directly inside run block:\n{body}")

    def test_workflow_implements_required_validation_sbom_attestation_and_release_steps(self):
        validate = job_block(self.workflow, "validate")
        self.assertIn("ci/release_check.py tag --tag \"$RELEASE_TAG\"", validate)
        self.assertIn("git merge-base --is-ancestor \"$GITHUB_SHA\" refs/remotes/origin/main", validate)

        sbom = job_block(self.workflow, "sbom")
        self.assertIn("aquasecurity/setup-trivy@", sbom)
        self.assertRegex(sbom, r"version:\s*v\d+\.\d+\.\d+")
        self.assertNotIn("version: latest", sbom)
        self.assertIn("ferrum-alloy-${RELEASE_TAG}.cdx.json", sbom)
        self.assertIn("Cargo.lock", sbom)
        self.assertIn("SHA256SUMS", sbom)

        attest = job_block(self.workflow, "attest")
        self.assertIn("actions/attest-build-provenance@", attest)
        self.assertIn("create-storage-record: false", attest)
        self.assertIn("ferrum-alloy-${{ needs.validate.outputs.tag }}.cdx.json", attest)

        release = job_block(self.workflow, "release")
        self.assertIn("docs/releases/${RELEASE_TAG}.md", release)
        self.assertIn("--notes-file", release)
        self.assertIn("--generate-notes", release)
        self.assertIn("ci/release_check.py release-assets", release)
        self.assertIn("gh release create", release)
        self.assertIn("--verify-tag", release)


if __name__ == "__main__":
    unittest.main()
