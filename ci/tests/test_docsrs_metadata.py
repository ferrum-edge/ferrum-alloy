"""Tests that every published library crate asks docs.rs for all features.

docs.rs builds with default features unless `[package.metadata.docs.rs]`
says otherwise, and `ferrum-alloy`'s default feature set is empty, so the
published API reference would omit every optional integration (#394).

Run: python3 -I -m unittest discover -s ci/tests -p 'test_*.py' -v
"""

from __future__ import annotations

import tomllib
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]

# The library crates published to crates.io. The CLI is a binary-only crate,
# for which docs.rs builds no API reference.
LIBRARY_CRATES = (
    "ferrum-alloy",
    "ferrum-alloy-telemetry",
    "ferrum-alloy-edge",
    "ferrum-alloy-diagnostics",
)


def manifest(crate_dir: Path) -> dict:
    with (crate_dir / "Cargo.toml").open("rb") as handle:
        return tomllib.load(handle)


class DocsRsMetadataTests(unittest.TestCase):
    def test_the_published_library_crates_are_the_listed_ones(self):
        # A new published library crate must be added above, so it cannot
        # ship with default-feature documentation by accident.
        published = sorted(
            crate_dir.name
            for crate_dir in (REPO / "crates").iterdir()
            if (crate_dir / "Cargo.toml").is_file()
            and (crate_dir / "src" / "lib.rs").is_file()
            and manifest(crate_dir)["package"].get("publish") is True
        )
        self.assertEqual(published, sorted(LIBRARY_CRATES))

    def test_docs_rs_builds_every_feature(self):
        for crate in LIBRARY_CRATES:
            with self.subTest(crate=crate):
                package = manifest(REPO / "crates" / crate)["package"]
                docs_rs = package.get("metadata", {}).get("docs", {}).get("rs", {})
                self.assertIs(docs_rs.get("all-features"), True, docs_rs)
                self.assertNotIn("features", docs_rs)
                self.assertNotIn("no-default-features", docs_rs)
                args = docs_rs.get("rustdoc-args", [])
                self.assertIn(["--cfg", "docsrs"], [args[i : i + 2] for i in range(len(args))])


if __name__ == "__main__":
    unittest.main()
