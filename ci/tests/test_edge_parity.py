"""Tests that ci/edge_parity.py holds each Edge release to its recorded behavior.

Edge `main` and the releases from forwarded-for.json's `edge_0_9_until` on
forward only their peer when they resolve it as the client
(ferrum-edge/ferrum-edge#7547); earlier releases append it to the inbound
chain, as each case's `edge_0_9` object records. The live check runs in CI's
edge-config job and the Edge main drift check; these tests cover the choice
it makes from `--release`.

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


# The selection rule, on a fixture that does not change when the real one
# drops its `edge_0_9` objects.
SYNTHETIC = {
    "edge_0_9_until": "v1.0.0",
    "edge_peer": "127.0.0.1",
    "cases": [
        {"x_forwarded_for": "203.0.113.7", "forwarded": "203.0.113.7, 127.0.0.1", "client": "203.0.113.7"},
        {
            "x_forwarded_for": "10.1.2.3",
            "forwarded": "127.0.0.1",
            "client": "127.0.0.1",
            "edge_0_9": {"forwarded": "10.1.2.3, 127.0.0.1"},
        },
        {
            "field_lines_latin1": ["203.0.113.7", "\u00ff"],
            "forwarded": "127.0.0.1",
            "client": "127.0.0.1",
            "edge_0_9": {
                "forwarded": "203.0.113.7, 127.0.0.1",
                "alloy_client": "203.0.113.7",
                "known_divergence": "recorded",
            },
        },
    ],
}


class EdgeParityReleaseTests(unittest.TestCase):
    def setUp(self):
        self.fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))

    def test_edge_main_and_1_0_use_the_case_as_written(self):
        expected = [
            {key: value for key, value in case.items() if key != "edge_0_9"}
            for case in SYNTHETIC["cases"]
        ]
        for release in ("main-7f387fa2f009", "v1.0.0", "v1.2.3"):
            self.assertEqual(edge_parity.forwarded_cases(SYNTHETIC, release), expected, release)

    def test_edge_0_9_uses_the_0_9_chain_and_divergence(self):
        for release in ("v0.9.20", "v0.9.21"):
            first, second, third = edge_parity.forwarded_cases(SYNTHETIC, release)
            self.assertEqual(first, SYNTHETIC["cases"][0])
            self.assertEqual(second["forwarded"], "10.1.2.3, 127.0.0.1")
            self.assertNotIn("edge_0_9", second)
            self.assertNotIn("known_divergence", second)
            self.assertEqual(third["forwarded"], "203.0.113.7, 127.0.0.1")
            self.assertEqual(third["client"], "127.0.0.1")
            self.assertEqual(third["alloy_client"], "203.0.113.7")
            self.assertEqual(third["known_divergence"], "recorded")
        # The fixture itself is not modified.
        self.assertIn("edge_0_9", SYNTHETIC["cases"][1])

    def test_an_unrecognized_release_label_is_refused(self):
        for label in ("0.9.21", "v0.9", "v1.0.0-rc.1", "main", "main-XYZ", "latest", ""):
            with self.assertRaises(ValueError, msg=label):
                edge_parity.forwarded_cases(SYNTHETIC, label)

    def test_edge_main_is_never_held_to_a_divergence(self):
        cases = edge_parity.forwarded_cases(self.fixture, "main-7f387fa2f009")
        self.assertEqual(len(cases), len(self.fixture["cases"]))
        for case in cases:
            self.assertNotIn("edge_0_9", case)
            self.assertNotIn("known_divergence", case)
            self.assertNotIn("alloy_client", case)

    def test_0_9_records_exist_exactly_while_a_0_9_release_is_tested(self):
        compatibility = json.loads(COMPATIBILITY.read_text(encoding="utf-8"))
        tested = [entry["release"] for entry in compatibility["edge_support"]["tested"]]
        until = edge_parity.release_version(self.fixture["edge_0_9_until"])
        earlier = [release for release in tested if edge_parity.release_version(release) < until]
        recorded = any("edge_0_9" in case for case in self.fixture["cases"])
        self.assertEqual(
            recorded,
            bool(earlier),
            f"tested releases {tested}: keep each case's edge_0_9 object exactly while one "
            f"is before {self.fixture['edge_0_9_until']}",
        )


if __name__ == "__main__":
    unittest.main()
