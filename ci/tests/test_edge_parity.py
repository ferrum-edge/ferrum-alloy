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


def by_inbound(cases: list[dict]) -> dict[str, dict]:
    return {case["x_forwarded_for"]: case for case in cases if "x_forwarded_for" in case}


class EdgeParityReleaseTests(unittest.TestCase):
    def setUp(self):
        self.fixture = json.loads(FIXTURE.read_text(encoding="utf-8"))

    def test_edge_main_and_1_0_forward_only_the_resolved_peer(self):
        for release in ("main-7f387fa2f009", "v1.0.0", "v1.2.3"):
            cases = edge_parity.forwarded_cases(self.fixture, release)
            self.assertEqual(by_inbound(cases)["10.1.2.3, 10.4.5.6"]["forwarded"], "127.0.0.1")
            self.assertEqual(by_inbound(cases)["203.0.113.7, garbage"]["forwarded"], "127.0.0.1")
            self.assertFalse(any("edge_0_9" in case for case in cases), release)
            self.assertFalse(any("known_divergence" in case for case in cases), release)

    def test_edge_0_9_appends_its_peer_and_keeps_the_divergence(self):
        for release in ("v0.9.20", "v0.9.21"):
            cases = edge_parity.forwarded_cases(self.fixture, release)
            self.assertEqual(
                by_inbound(cases)["10.1.2.3, 10.4.5.6"]["forwarded"],
                "10.1.2.3, 10.4.5.6, 127.0.0.1",
            )
            divergent = [case for case in cases if "known_divergence" in case]
            self.assertEqual(len(divergent), 1, release)
            self.assertEqual(divergent[0]["forwarded"], "203.0.113.7, 127.0.0.1")
            self.assertEqual(divergent[0]["alloy_client"], "203.0.113.7")
            self.assertEqual(divergent[0]["client"], "127.0.0.1")

    def test_cases_without_a_0_9_record_are_the_same_for_every_release(self):
        current = edge_parity.forwarded_cases(self.fixture, "main-7f387fa2f009")
        earlier = edge_parity.forwarded_cases(self.fixture, "v0.9.21")
        self.assertEqual(len(current), len(self.fixture["cases"]))
        for original, now, before in zip(self.fixture["cases"], current, earlier):
            if "edge_0_9" not in original:
                self.assertEqual(now, before)
        # The fixture itself is not modified.
        self.assertTrue(any("edge_0_9" in case for case in self.fixture["cases"]))

    def test_an_unrecognized_release_label_is_refused(self):
        for label in ("0.9.21", "v0.9", "v1.0.0-rc.1", "main", "main-XYZ", "latest", ""):
            with self.assertRaises(ValueError, msg=label):
                edge_parity.forwarded_cases(self.fixture, label)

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
