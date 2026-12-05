"""Tests that ci/edge_parity.py enforces Alloy 1.0+'s Ferrum Edge 1.0+ parity contract.

Ferrum Edge >= v1.0.0 and Edge `main` forward only their peer when they resolve
it as the client (ferrum-edge/ferrum-edge#7547), with no known divergences from
Alloy. Pre-1.0 Edge releases are unsupported from Alloy 1.0.0 and are refused.

Run: python3 -I -m unittest discover -s ci/tests -p 'test_*.py' -v
"""

from __future__ import annotations

import importlib.util
import json
import sys
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
FIXTURE = REPO / "crates/ferrum-alloy-edge/fixtures/edge-parity/forwarded-for.json"
COMPATIBILITY = REPO / "docs/compatibility.json"


def load_edge_parity():
    spec = importlib.util.spec_from_file_location("edge_parity", REPO / "ci/edge_parity.py")
    module = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(module)
    return module


edge_parity = load_edge_parity()


class EdgeParityReleaseTests(unittest.TestCase):
    def setUp(self):
        self.fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))

    def test_edge_main_and_1_x_use_the_fixture_cases_as_written(self):
        for release in ("main-a2974b9f1594", "v1.0.0", "v1.0.1", "v1.2.3"):
            self.assertEqual(
                edge_parity.forwarded_cases(self.fixture, release),
                self.fixture["cases"],
                release,
            )

    def test_pre_1_0_and_unrecognized_release_labels_are_refused(self):
        for label in (
            "v0.9.20",
            "v0.9.21",
            "0.9.21",
            "1.0.1",
            "v1.0",
            "v1.0.0-rc.1",
            "main",
            "main-XYZ",
            "latest",
            "",
        ):
            with self.assertRaises(ValueError, msg=label):
                edge_parity.forwarded_cases(self.fixture, label)

    def test_fixture_has_no_pre_1_0_compatibility_or_divergence_records(self):
        self.assertNotIn("edge_0_9_until", self.fixture)
        for case in self.fixture["cases"]:
            self.assertNotIn("edge_0_9", case)
            self.assertNotIn("known_divergence", case)
            self.assertNotIn("alloy_client", case)

    def test_all_tested_edge_releases_meet_the_1_x_support_policy(self):
        compatibility = json.loads(COMPATIBILITY.read_text(encoding="utf-8"))
        tested = [entry["release"] for entry in compatibility["edge_support"]["tested"]]
        self.assertGreaterEqual(len(tested), 1)
        for release in tested:
            version = edge_parity.release_version(release)
            self.assertIsNotNone(version, release)
            self.assertGreaterEqual(version, (1, 0, 0), release)
            self.assertLess(version, (2, 0, 0), release)


if __name__ == "__main__":
    unittest.main()
