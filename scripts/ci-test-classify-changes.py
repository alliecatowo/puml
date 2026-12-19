#!/usr/bin/env python3
"""Tests for scripts/ci-classify-changes.py."""

from __future__ import annotations

import importlib.util
import itertools
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("ci-classify-changes.py")
SPEC = importlib.util.spec_from_file_location("ci_classify_changes", SCRIPT)
assert SPEC and SPEC.loader
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
classify = MODULE.classify

EXAMPLE = "docs/examples/example.puml"


class MixedDocsExamplesTest(unittest.TestCase):
    def test_required_gate_survives_either_order(self) -> None:
        for other in ("Cargo.toml", "src/lib.rs", "crates/puml-wasm/src/lib.rs", "unknown.bin"):
            for paths in itertools.permutations([other, EXAMPLE]):
                with self.subTest(paths=paths):
                    self.assertTrue(classify(list(paths))["run_full_gate"])

    def test_order_never_changes_outputs(self) -> None:
        paths = ["Cargo.toml", EXAMPLE, "crates/puml-wasm/src/lib.rs", "README.md", "site/x.html"]
        expected = classify(paths)
        for ordering in itertools.permutations(paths):
            self.assertEqual(classify(list(ordering)), expected, ordering)

    def test_examples_only_skips_full_gate(self) -> None:
        outputs = classify([EXAMPLE])
        self.assertFalse(outputs["run_full_gate"])
        self.assertTrue(outputs["docs_examples_changed"])
        self.assertTrue(outputs["run_site_smoke"])
        self.assertTrue(outputs["run_docs_examples_drift"])


if __name__ == "__main__":
    unittest.main()
