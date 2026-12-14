"""Tests for ci/fuzz_corpus.py and its use in .github/workflows/fuzz-scheduled.yml.

Run: python3 -I -m unittest discover -s ci/tests -p 'test_*.py' -v
"""

from __future__ import annotations

import json
import re
import stat
import subprocess
import sys
import tempfile
import unittest
import warnings
import zipfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
SCRIPT = REPO / "ci/fuzz_corpus.py"
WORKFLOW = REPO / ".github/workflows/fuzz-scheduled.yml"
REPO_ID = 111
FORK_ID = 999
SHA = "a" * 40


def run_script(*args: str, stdin: str = "") -> subprocess.CompletedProcess:
    return subprocess.run(
        [sys.executable, "-I", str(SCRIPT), *args],
        input=stdin,
        check=False,
        capture_output=True,
        text=True,
    )


def artifact(artifact_id: int, created: str, *, head_repo: int = REPO_ID, branch: str = "main",
             expired: bool = False, repo: int = REPO_ID) -> dict:
    return {
        "id": artifact_id,
        "name": "fuzz-corpus-traceparent",
        "expired": expired,
        "created_at": created,
        "workflow_run": {
            "id": artifact_id * 10,
            "repository_id": repo,
            "head_repository_id": head_repo,
            "head_branch": branch,
            "head_sha": SHA,
        },
    }


def run(**overrides: object) -> dict:
    base = {
        "id": 1010,
        "event": "schedule",
        "head_branch": "main",
        "head_sha": SHA,
        "path": ".github/workflows/fuzz-scheduled.yml",
        "repository": {"id": REPO_ID},
        "head_repository": {"id": REPO_ID},
    }
    base.update(overrides)
    return base


def candidate_lines(listing: dict) -> list[str]:
    result = run_script(
        "candidates", "--repository-id", str(REPO_ID), "--default-branch", "main",
        stdin=json.dumps(listing),
    )
    assert result.returncode == 0, result.stderr
    return result.stdout.splitlines()


def link(name: str, target: str) -> tuple[zipfile.ZipInfo, bytes]:
    info = zipfile.ZipInfo(name)
    info.create_system = 3
    info.external_attr = (stat.S_IFLNK | 0o777) << 16
    return info, target.encode()


def regular(name: str, data: bytes = b"x", mode: int = stat.S_IFREG | 0o644) -> tuple[zipfile.ZipInfo, bytes]:
    info = zipfile.ZipInfo(name)
    info.create_system = 3
    info.external_attr = mode << 16
    return info, data


def archive(directory: Path, *entries: tuple[zipfile.ZipInfo, bytes]) -> Path:
    path = directory / "corpus.zip"
    with zipfile.ZipFile(path, "w") as bundle, warnings.catch_warnings():
        warnings.simplefilter("ignore")  # a duplicate name is one of the cases
        for info, data in entries:
            bundle.writestr(info, data)
    return path


class CandidateTests(unittest.TestCase):
    def test_a_fork_pull_request_on_a_branch_named_main_is_not_a_candidate(self):
        # The reported listing: 101 from this repository's scheduled run,
        # 202 newer, from a fork's pull request whose branch is `main`.
        listing = {"artifacts": [
            artifact(101, "2026-12-06T04:40:00Z"),
            artifact(202, "2026-12-10T12:00:00Z", head_repo=FORK_ID),
        ]}
        self.assertEqual(candidate_lines(listing), ["1010 101"])

    def test_newest_first_and_only_unexpired_default_branch_runs_of_this_repository(self):
        listing = {"artifacts": [
            artifact(1, "2026-12-01T00:00:00Z"),
            artifact(2, "2026-12-03T00:00:00Z"),
            artifact(3, "2026-12-04T00:00:00Z", expired=True),
            artifact(4, "2026-12-05T00:00:00Z", branch="feature"),
            artifact(5, "2026-12-06T00:00:00Z", repo=FORK_ID),
            artifact(6, "2026-12-07T00:00:00Z", head_repo=FORK_ID),
            artifact(7, "2026-12-02T00:00:00Z"),
        ]}
        self.assertEqual(candidate_lines(listing), ["20 2", "70 7", "10 1"])

    def test_malformed_entries_are_ignored(self):
        bad = artifact(8, "2026-12-08T00:00:00Z")
        bad["workflow_run"]["head_repository_id"] = str(REPO_ID)
        flagged = artifact(9, "2026-12-09T00:00:00Z")
        flagged["workflow_run"]["repository_id"] = True
        no_run = artifact(10, "2026-12-10T00:00:00Z")
        del no_run["workflow_run"]
        self.assertEqual(candidate_lines({"artifacts": [bad, flagged, no_run]}), [])
        self.assertEqual(candidate_lines({"artifacts": []}), [])


class VerifyRunTests(unittest.TestCase):
    def verify(self, value: dict) -> subprocess.CompletedProcess:
        return run_script(
            "verify-run", "--repository-id", str(REPO_ID), "--default-branch", "main",
            stdin=json.dumps(value),
        )

    def test_scheduled_and_dispatched_runs_of_this_workflow_are_trusted(self):
        for event in ("schedule", "workflow_dispatch"):
            self.assertEqual(self.verify(run(event=event)).returncode, 0, event)

    def test_anything_else_is_refused(self):
        refused = {
            "pull_request": run(event="pull_request"),
            "pull_request_target": run(event="pull_request_target"),
            "push": run(event="push"),
            "fork head": run(head_repository={"id": FORK_ID}),
            "no head repository": run(head_repository=None),
            "other repository": run(repository={"id": FORK_ID}),
            "other branch": run(head_branch="feature"),
            "other workflow": run(path=".github/workflows/ci.yml"),
            "no commit": run(head_sha=None),
            "short commit": run(head_sha="abc123"),
        }
        for label, value in refused.items():
            result = self.verify(value)
            self.assertEqual(result.returncode, 1, label)
            self.assertTrue(result.stdout.strip(), label)


class ExtractTests(unittest.TestCase):
    def extract(self, *entries: tuple[zipfile.ZipInfo, bytes]) -> tuple[subprocess.CompletedProcess, Path]:
        directory = Path(self.enterContext(tempfile.TemporaryDirectory()))
        zip_path = archive(directory, *entries)
        corpus = directory / "fuzz/corpus/traceparent"
        return run_script("extract", str(zip_path), str(corpus)), corpus

    def test_plain_files_are_unpacked(self):
        result, corpus = self.extract(
            regular("seed-1", b"00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01"),
            regular("da39a3ee5e6b4b0d3255bfef95601890afd80709", b""),
            regular("no-mode", b"y", mode=0),
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(sorted(p.name for p in corpus.iterdir()),
                         ["da39a3ee5e6b4b0d3255bfef95601890afd80709", "no-mode", "seed-1"])
        self.assertTrue((corpus / "seed-1").read_bytes().startswith(b"00-"))
        self.assertTrue(all(p.is_file() and not p.is_symlink() for p in corpus.iterdir()))

    def test_a_symlink_entry_refuses_the_archive_and_writes_nothing(self):
        # The reported link-only.zip: a seed and a link to /etc/passwd.
        result, corpus = self.extract(regular("seed-1"), link("passwd", "/etc/passwd"))
        self.assertEqual(result.returncode, 1)
        self.assertIn("not a regular file", result.stderr)
        self.assertFalse(corpus.exists() and any(corpus.iterdir()))

    def test_writing_through_a_link_or_out_of_the_directory_is_refused(self):
        # The reported traverse.zip, then other names that leave the directory.
        for entries in (
            (link("lnk", "../../../outside"), regular("lnk/planted")),
            (regular("../outside"),),
            (regular("/etc/cron.d/x"),),
            (regular("nested/file"),),
            (regular("..\\outside"),),
            (regular(".hidden"),),
            (regular(".."),),
        ):
            result, corpus = self.extract(*entries)
            self.assertEqual(result.returncode, 1, [e[0].filename for e in entries])
            self.assertFalse(corpus.exists() and any(corpus.iterdir()))
            self.assertFalse((corpus.parent.parent.parent / "outside").exists())

    def test_directories_devices_and_duplicates_are_refused(self):
        directory = zipfile.ZipInfo("sub/")
        directory.create_system = 3
        directory.external_attr = (stat.S_IFDIR | 0o755) << 16
        for entries in (
            ((directory, b""),),
            (regular("fifo", mode=stat.S_IFIFO | 0o644),),
            (regular("dup", b"1"), regular("dup", b"2")),
        ):
            result, corpus = self.extract(*entries)
            self.assertEqual(result.returncode, 1, [e[0].filename for e in entries])
            self.assertFalse(corpus.exists() and any(corpus.iterdir()))

    def test_a_damaged_entry_leaves_no_partial_corpus(self):
        directory = Path(self.enterContext(tempfile.TemporaryDirectory()))
        zip_path = directory / "corpus.zip"
        with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_STORED) as bundle:
            bundle.writestr("first", b"F" * 64)
            bundle.writestr("second", b"S" * 64)
        data = bytearray(zip_path.read_bytes())
        offset = data.index(b"S" * 64)
        data[offset] ^= 0xFF  # the second entry now fails its CRC check on read
        zip_path.write_bytes(bytes(data))
        corpus = directory / "fuzz/corpus/traceparent"
        result = run_script("extract", str(zip_path), str(corpus))
        self.assertEqual(result.returncode, 1)
        self.assertIn("CRC", result.stderr)
        self.assertFalse(corpus.exists())
        self.assertEqual(list(corpus.parent.iterdir()), [], "no staging directory is left behind")

    def test_an_existing_empty_directory_is_filled_and_a_non_empty_one_refused(self):
        directory = Path(self.enterContext(tempfile.TemporaryDirectory()))
        zip_path = archive(directory, regular("seed-1"))
        corpus = directory / "corpus"
        corpus.mkdir()
        self.assertEqual(run_script("extract", str(zip_path), str(corpus)).returncode, 0)
        self.assertEqual([p.name for p in corpus.iterdir()], ["seed-1"])
        result = run_script("extract", str(zip_path), str(corpus))
        self.assertEqual(result.returncode, 1)
        self.assertIn("not an empty directory", result.stderr)

    def test_a_file_that_is_not_a_zip_is_refused(self):
        directory = Path(self.enterContext(tempfile.TemporaryDirectory()))
        bogus = directory / "corpus.zip"
        bogus.write_bytes(b"not a zip")
        result = run_script("extract", str(bogus), str(directory / "corpus"))
        self.assertEqual(result.returncode, 1)


class WorkflowTests(unittest.TestCase):
    def restore_step(self) -> str:
        text = WORKFLOW.read_text(encoding="utf-8")
        start = text.index("      - name: Restore the corpus from the newest retained artifact\n")
        end = text.index("\n      - name: ", start + 1)
        return text[start:end]

    def test_the_artifact_fallback_selects_by_run_identity_and_unpacks_safely(self):
        step = self.restore_step()
        self.assertIn("REPOSITORY_ID: ${{ github.repository_id }}", step)
        self.assertIn("python3 -I ci/fuzz_corpus.py candidates --repository-id \"$REPOSITORY_ID\"", step)
        self.assertIn("python3 -I ci/fuzz_corpus.py verify-run --repository-id \"$REPOSITORY_ID\"", step)
        self.assertRegex(step, r'compare/\$sha\.\.\.\$DEFAULT_BRANCH" --jq \.status')
        self.assertIn('python3 -I ci/fuzz_corpus.py extract "$RUNNER_TEMP/corpus.zip" "fuzz/corpus/$TARGET"', step)
        # No selection by branch name alone, and no extractor that recreates links.
        self.assertNotIn("unzip", step)
        self.assertNotIn("head_branch", step)
        # Every gh call inside the candidate loop leaves the list on stdin alone.
        loop = step[step.index("while read -r run artifact"):step.index('done < "$RUNNER_TEMP/candidates.txt"')]
        for call in re.findall(r"gh api [^\n]*", loop):
            self.assertIn("< /dev/null", call)

    def test_a_failed_artifact_restore_saves_no_corpus(self):
        text = WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("id: artifact\n", self.restore_step())
        saves = [
            step for step in text.split("\n      - ")
            if step.startswith(("name: Save the corpus", "name: Keep the corpus"))
        ]
        self.assertEqual(len(saves), 2)
        for step in saves:
            self.assertIn("steps.artifact.outcome != 'failure'", step)


if __name__ == "__main__":
    unittest.main()
