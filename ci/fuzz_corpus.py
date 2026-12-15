#!/usr/bin/env python3
"""Pick and unpack a retained fuzz corpus artifact for .github/workflows/fuzz-scheduled.yml.

When the Actions cache misses, the scheduled fuzz job restores the newest
`fuzz-corpus-<target>` artifact instead. Any run in the repository can upload
an artifact of that name, including a pull request's run of its own copy of
the workflow, and a fork's pull request reports its branch name (which can be
`main`). So a run is trusted by its identity, never by its branch name alone:

  candidates   reads `GET /repos/{repo}/actions/artifacts` JSON on stdin and
               prints `<run id> <artifact id>` for each unexpired artifact whose
               run is on the default branch of this repository (run and head
               repository ids), newest first.
  verify-run   reads `GET /repos/{repo}/actions/runs/{id}` JSON on stdin and
               exits 0 only for a scheduled or dispatched run of the fuzz
               workflow on the default branch of this repository.
  extract      unpacks a corpus zip into a new (or empty) directory, refusing
               (exit 1, the directory left as it was) an archive with any entry that is
               not a plain regular file directly in that directory (symlinks,
               directories, devices, names with a path separator or `..`), or
               an entry that cannot be read in full.

Run the tests: python3 -I -m unittest discover -s ci/tests -p 'test_*.py' -v
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import stat
import sys
import tempfile
import zipfile
from pathlib import Path

WORKFLOW_PATH = ".github/workflows/fuzz-scheduled.yml"
TRUSTED_EVENTS = ("schedule", "workflow_dispatch")
# libFuzzer names corpus files by the SHA-1 of their contents; seeds copied
# in keep simple file names.
ENTRY_NAME = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9._-]{0,254}$")


def _id(value: object) -> int | None:
    return value if isinstance(value, int) and not isinstance(value, bool) else None


def candidates(listing: dict, repository_id: int, default_branch: str) -> list[tuple[int, int]]:
    """`(run id, artifact id)` for this repository's default-branch artifacts, newest first."""
    found = []
    for artifact in listing.get("artifacts") or []:
        run = artifact.get("workflow_run") or {}
        run_id, artifact_id = _id(run.get("id")), _id(artifact.get("id"))
        if (
            artifact.get("expired") is False
            and run_id is not None
            and artifact_id is not None
            and run.get("head_branch") == default_branch
            and _id(run.get("repository_id")) == repository_id
            and _id(run.get("head_repository_id")) == repository_id
        ):
            found.append((str(artifact.get("created_at") or ""), run_id, artifact_id))
    found.sort(reverse=True)
    return [(run_id, artifact_id) for _, run_id, artifact_id in found]


def run_problem(run: dict, repository_id: int, default_branch: str) -> str | None:
    """Why `run` is not a trusted corpus producer, or None when it is."""
    if run.get("event") not in TRUSTED_EVENTS:
        return f"event {run.get('event')!r} is not schedule or workflow_dispatch"
    if run.get("head_branch") != default_branch:
        return f"branch {run.get('head_branch')!r} is not {default_branch!r}"
    for field in ("repository", "head_repository"):
        if _id((run.get(field) or {}).get("id")) != repository_id:
            return f"{field} is not this repository"
    path = run.get("path")
    if path not in (WORKFLOW_PATH, f"{WORKFLOW_PATH}@refs/heads/{default_branch}"):
        return f"workflow {path!r} is not {WORKFLOW_PATH}"
    if not isinstance(run.get("head_sha"), str) or not re.fullmatch(r"[0-9a-f]{40}", run["head_sha"]):
        return "the run has no head commit"
    return None


def entry_problem(info: zipfile.ZipInfo) -> str | None:
    """Why a zip entry may not be unpacked into the corpus, or None."""
    name = info.filename
    if info.is_dir():
        return f"{name!r} is a directory"
    if not ENTRY_NAME.match(name):
        return f"{name!r} is not a plain file name"
    mode = info.external_attr >> 16
    if info.create_system == 3 and stat.S_IFMT(mode) not in (0, stat.S_IFREG):
        return f"{name!r} is not a regular file (mode {oct(mode)})"
    return None


def extract(archive: Path, destination: Path) -> int:
    """Unpack only plain regular files; refuse the whole archive otherwise.

    The archive is unpacked into a staging directory beside `destination`,
    which becomes `destination` only once every entry has been read in full
    (a damaged entry fails its CRC check on read). A refused or damaged
    archive leaves `destination` as it was, never a partial corpus that the
    job's save steps would keep.
    """
    if destination.is_symlink() or (
        destination.exists() and (not destination.is_dir() or any(destination.iterdir()))
    ):
        raise ValueError(f"{destination} already exists and is not an empty directory")
    with zipfile.ZipFile(archive) as bundle:
        entries = bundle.infolist()
        seen = set()
        for info in entries:
            problem = entry_problem(info)
            if problem is None and info.filename in seen:
                problem = f"{info.filename!r} appears twice"
            if problem is not None:
                raise ValueError(problem)
            seen.add(info.filename)
        destination.parent.mkdir(parents=True, exist_ok=True)
        staging = Path(tempfile.mkdtemp(prefix=f".{destination.name}-", dir=destination.parent))
        try:
            for info in entries:
                with bundle.open(info) as source, open(staging / info.filename, "xb") as target:
                    while chunk := source.read(1 << 20):
                        target.write(chunk)
            if destination.is_dir():
                destination.rmdir()  # empty, checked above
            staging.rename(destination)
        except BaseException:
            shutil.rmtree(staging, ignore_errors=True)
            raise
    return len(entries)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("candidates", "verify-run"):
        command = commands.add_parser(name)
        command.add_argument("--repository-id", type=int, required=True)
        command.add_argument("--default-branch", required=True)
    unpack = commands.add_parser("extract")
    unpack.add_argument("archive", type=Path)
    unpack.add_argument("destination", type=Path)
    args = parser.parse_args(argv)

    if args.command == "candidates":
        for run_id, artifact_id in candidates(json.load(sys.stdin), args.repository_id, args.default_branch):
            print(run_id, artifact_id)
        return 0
    if args.command == "verify-run":
        problem = run_problem(json.load(sys.stdin), args.repository_id, args.default_branch)
        if problem is not None:
            print(problem)
            return 1
        return 0
    try:
        count = extract(args.archive, args.destination)
    except (ValueError, OSError, zipfile.BadZipFile) as error:
        print(f"refused: {error}", file=sys.stderr)
        return 1
    print(f"{count} inputs")
    return 0


if __name__ == "__main__":
    sys.exit(main())
