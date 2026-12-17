"""Exercise the oracle shell and CI validator without Java or a Rust build."""

from datetime import datetime, timezone
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

from oracle_svg import compare, percent_drift, read_svg


JAVA = """#!/bin/sh
if [ "$3" = "-version" ]; then
    echo 'Picked up JAVA_TOOL_OPTIONS: -Djava.awt.headless=true' >&2
    echo 'PlantUML version 1.2026.3 (test fixture)'
    exit 0
fi
label="$(cat)"
if [ "$label" = blank ]; then
    echo '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><text> </text></svg>'
elif [ "$label" = jar-only ]; then
    echo '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><text>Oracle only</text></svg>'
elif printf '%s' "$label" | grep -q 'newpage'; then
    if printf '%s' "$label" | grep -q 'page2-drift'; then
        printf '%s%s\n' \
            '<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Page 1</text></svg>' \
            '<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Page 2 ref</text></svg>'
    else
        printf '%s%s\n' \
            '<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Page 1</text></svg>' \
            '<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Page 2</text></svg>'
    fi
elif [ "$(printf '%s\n' "$label" | grep -c '^@startuml')" -ge 2 ]; then
    printf '%s%s\n' \
        '<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Block 1</text></svg>' \
        '<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Block 2</text></svg>'
else
    echo '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><text>Hello &amp; world</text></svg>'
fi
"""
PUML = """#!/bin/sh
if [ "$1" = - ]; then
    label="$(cat)"
    out="-"
else
    label="$(cat "$1")"
    out="$3"
fi
is_multi=0
if printf '%s' "$label" | grep -q 'newpage'; then
    is_multi=1
    svg1='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Page 1</text></svg>'
    svg2='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Page 2</text></svg>'
elif [ "$(printf '%s\n' "$label" | grep -c '^@startuml')" -ge 2 ]; then
    is_multi=1
    svg1='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Block 1</text></svg>'
    svg2='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect/><text>Block 2</text></svg>'
fi
if [ "$is_multi" = 1 ]; then
    if [ "$1" = - ]; then
        echo 'multiple diagrams/pages detected; rerun with --multi' >&2
        exit 1
    fi
    if [ "$out" = - ]; then
        printf '%s%s' "$svg1" "$svg2"
    else
        # Simulate real puml CLI multi-page sibling file emission (<stem>-1.svg, <stem>-2.svg),
        # leaving the requested <out> file missing.
        stem="${out%.svg}"
        printf '%s' "$svg1" > "${stem}-1.svg"
        printf '%s' "$svg2" > "${stem}-2.svg"
    fi
    exit 0
fi
case "$label" in
    blank) label='<tspan> </tspan>' ;;
    drift) label='Hello <tspan>someone else</tspan>' ;;
    jar-only) exit 1 ;;
    *) label='Hello <tspan>&#38;</tspan> world' ;;
esac
svg="<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'><text>$label</text></svg>"
if [ "$out" = - ]; then printf '%s\n' "$svg"; else printf '%s\n' "$svg" > "$out"; fi
"""


def utc_now():
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def executable(path, body):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body)
    path.chmod(0o700)


class OracleContracts(unittest.TestCase):
    def setUp(self):
        self.temporary = TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.scripts = self.root / "scripts"
        self.scripts.mkdir()
        for name in ("oracle.sh", "oracle_svg.py", "oracle_report_gate.py", "oracle_promoted_gate.py"):
            shutil.copy2(ROOT / "scripts" / name, self.scripts / name)
        executable(self.root / "target/release/puml", PUML)
        executable(self.root / "java", JAVA)
        self.jar = self.root / "test.jar"
        self.jar.touch()
        self.fixture_root = self.root / "tests/fixtures"
        self.fixture_root.mkdir(parents=True)
        (self.root / "docs/examples").mkdir(parents=True)
        self.manifest = self.root / "tests/oracle_promoted_fixtures.json"
        self.report = self.root / "oracle_report.json"
        self.github_output = self.root / "github-output"
        self.started_at = utc_now()

    def configure(self, labels, promoted_index=0):
        for index, label in enumerate(labels):
            (self.fixture_root / f"case-{index}.puml").write_text(label)
        self.manifest.write_text(json.dumps({
            "schema_version": "1.0",
            "promoted_fixtures": [f"tests/fixtures/case-{promoted_index}.puml"],
        }))

    def run_oracle(self, extra_args=(), **overrides):
        env = {
            **os.environ,
            "PUML_ORACLE_JAR": str(self.jar),
            "PUML_ORACLE_JAVA": str(self.root / "java"),
        }
        env.pop("PUML_ORACLE_REQUIRE_JAR", None)
        for key, value in overrides.items():
            if value is None:
                env.pop(key, None)
            else:
                env[key] = value
        return subprocess.run(
            ["/bin/bash", str(self.scripts / "oracle.sh"), *extra_args, "--report-file", str(self.report)],
            env=env, capture_output=True, text=True,
        )

    def validate(self, exit_code):
        self.github_output.unlink(missing_ok=True)
        return subprocess.run(
            [
                sys.executable, "-E", "-B", str(self.scripts / "oracle_report_gate.py"), "validate-ci",
                "--repo-root", str(self.root), "--report", str(self.report),
                "--manifest", str(self.manifest), "--exit-code", str(exit_code),
                "--started-at", self.started_at, "--jar-version", "1.2026.3",
                "--github-output", str(self.github_output),
            ],
            capture_output=True, text=True,
        )

    def test_real_pass_with_blank_and_nested_labels(self):
        self.configure(["match", "blank"])
        result = self.run_oracle()
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(self.report.read_text())
        self.assertEqual(json.loads(result.stdout), report)
        self.assertEqual(report["summary"]["total"], 2)
        self.assertEqual(report["summary"]["match"], 2)
        self.assertEqual(report["promoted_gate"]["blocking_passed"], 1)
        validation = self.validate(0)
        self.assertEqual(validation.returncode, 0, validation.stderr)
        self.assertIn("report_valid=true", self.github_output.read_text())

    def test_advisory_only_after_complete_report_and_consistent_exit(self):
        self.configure(["match", "blank", "drift"])
        result = self.run_oracle()
        self.assertEqual(result.returncode, 1, result.stderr)
        report = json.loads(self.report.read_text())
        self.assertEqual(report["summary"]["drift"], 1)
        self.assertFalse(report["fixtures"][2]["metrics"]["text_set"]["match"])
        self.assertTrue(report["fixtures"][2]["metrics"]["color_set"]["match"])
        validation = self.validate(1)
        self.assertEqual(validation.returncode, 0, validation.stderr)
        self.assertIn("match_pct=66", self.github_output.read_text())
        wrong_exit = self.validate(0)
        self.assertEqual(wrong_exit.returncode, 4, wrong_exit.stderr)
        self.assertFalse(self.github_output.exists())

    def test_broad_corpus_failure_is_preserved_and_publishable(self):
        self.configure(["match", "jar-only", "drift"])
        result = self.run_oracle()
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertEqual(json.loads(self.report.read_text())["summary"]["jar_only"], 1)
        validation = self.validate(2)
        self.assertEqual(validation.returncode, 2, validation.stderr)
        self.assertIn("report_valid=true", self.github_output.read_text())

    def test_promoted_failure_is_preserved_and_publishable(self):
        self.configure(["drift", "match", "match", "match", "match"])
        result = self.run_oracle()
        self.assertEqual(result.returncode, 3, result.stderr)
        promoted = json.loads(self.report.read_text())["promoted_gate"]
        self.assertEqual(promoted["violations"][0]["actual_category"], "drift")
        validation = self.validate(3)
        self.assertEqual(validation.returncode, 3, validation.stderr)
        self.assertIn("report_valid=true", self.github_output.read_text())

    def test_only_unconfigured_standalone_skips(self):
        self.configure(["match"])
        result = self.run_oracle(PUML_ORACLE_JAR="")
        self.assertEqual(result.returncode, 0, result.stderr)
        sentinel = json.loads(result.stdout)
        self.assertTrue(sentinel["skipped"])
        self.assertEqual(sentinel["status"], "skipped")
        self.assertFalse(sentinel["verified"])
        self.assertEqual(sentinel["fixture_count"], 0)
        self.assertFalse(sentinel["java_attempted"])
        self.assertEqual(self.validate(0).returncode, 4)
        self.assertFalse(self.github_output.exists())

    def test_require_jar_fails_closed_distinct_from_conformance_mismatches(self):
        # First confirm conformance failures (exit 2/3) emit complete reports
        # and are distinguishable from unavailable JAR/runner errors (exit 4).
        self.configure(["match", "jar-only", "drift"])
        mismatch = self.run_oracle()
        self.assertEqual(mismatch.returncode, 2, mismatch.stderr)
        self.assertEqual(json.loads(mismatch.stdout)["summary"]["total"], 3)
        earlier = self.report.read_bytes()

        cases = [
            ("cli-flag-unset", ("--require-jar",), {"PUML_ORACLE_JAR": None}),
            ("cli-flag-empty", ("--require-jar",), {"PUML_ORACLE_JAR": ""}),
            ("env-var-unset", (), {"PUML_ORACLE_JAR": None, "PUML_ORACLE_REQUIRE_JAR": "1"}),
            ("env-var-empty", (), {"PUML_ORACLE_JAR": "", "PUML_ORACLE_REQUIRE_JAR": "1"}),
        ]
        for label, extra_args, overrides in cases:
            with self.subTest(case=label):
                result = self.run_oracle(extra_args=extra_args, **overrides)
                self.assertEqual(result.returncode, 4, result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertIn("PUML_ORACLE_JAR", result.stderr)
                self.assertIn("--require-jar", result.stderr)
                self.assertEqual(self.report.read_bytes(), earlier)
                self.assertEqual(self.validate(4).returncode, 4)
                self.assertFalse(self.github_output.exists())

        help_out = subprocess.run(
            ["/bin/bash", str(self.scripts / "oracle.sh"), "--help"],
            capture_output=True, text=True,
        )
        self.assertEqual(help_out.returncode, 0, help_out.stderr)
        self.assertIn("--require-jar", help_out.stdout)
        self.assertIn("PUML_ORACLE_REQUIRE_JAR", help_out.stdout)

    def test_configured_errors_never_publish_an_old_report(self):
        self.configure(["match", "blank", "drift"])
        self.assertEqual(self.run_oracle().returncode, 1)
        earlier = self.report.read_bytes()
        for config in (
            {"PUML_ORACLE_JAR": str(self.root / "missing.jar")},
            {"PUML_ORACLE_JAVA": str(self.root / "missing-java")},
            {"PUML_ORACLE_JAVA": "/usr/bin/false"},
        ):
            with self.subTest(config=config):
                result = self.run_oracle(**config)
                self.assertEqual(result.returncode, 4, result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertEqual(self.report.read_bytes(), earlier)
                self.assertEqual(self.validate(4).returncode, 4)
                self.assertFalse(self.github_output.exists())
        for fixture in self.fixture_root.glob("*.puml"):
            fixture.unlink()
        result = self.run_oracle()
        self.assertEqual(result.returncode, 4, result.stderr)
        self.assertIn("no fixtures", result.stderr)

    def test_stale_missing_empty_partial_and_inconsistent_reports_fail(self):
        self.configure(["match", "blank", "drift"])
        self.assertEqual(self.run_oracle().returncode, 1)
        report = json.loads(self.report.read_text())
        variants = [
            {**report, "timestamp": "2020-01-01T00:00:00Z"},
            {**report, "summary": {**report["summary"], "total": 0}},
            {**report, "fixtures": report["fixtures"][:2]},
            {**report, "fixtures": report["fixtures"][:2] + report["fixtures"][:1]},
            {**report, "promoted_gate": {}},
            {**report, "jar_version": "PlantUML version 1.2024.7"},
        ]
        for variant in variants:
            with self.subTest(variant=variant):
                self.report.write_text(json.dumps(variant))
                self.assertEqual(self.validate(1).returncode, 4)
                self.assertFalse(self.github_output.exists())
        self.report.unlink()
        self.assertEqual(self.validate(1).returncode, 4)

    def test_empty_configured_promoted_manifest_cannot_pass(self):
        self.configure(["match"])
        self.assertEqual(self.run_oracle().returncode, 0)
        self.manifest.write_text(json.dumps({"schema_version": "1.0", "promoted_fixtures": []}))
        run = self.run_oracle()
        self.assertEqual(run.returncode, 4, run.stderr)
        result = self.validate(0)
        self.assertEqual(result.returncode, 4, result.stderr)
        self.assertIn("nonempty promoted", result.stderr)
        self.assertFalse(self.github_output.exists())

    def test_positioned_tspans_are_separate_visible_lines(self):
        positioned = self.root / "positioned.svg"
        positioned.write_text(
            '<svg><text><tspan x="4" y="7">Line <tspan>1</tspan></tspan>'
            '<tspan x="4" y="21">Line 2<a><title>not visible</title></a></tspan>'
            '<tspan x="4" dy="1.2em">Line 3</tspan></text></svg>',
        )
        self.assertEqual(read_svg(positioned).labels, {"Line 1", "Line 2", "Line 3"})
        all_inline = self.root / "inline.svg"
        all_inline.write_text('<svg><text>H<tspan dy="-0.2em">2</tspan>O</text></svg>')
        self.assertEqual(read_svg(all_inline).labels, {"H2O"})

    def test_multiple_svg_documents_preserve_every_label(self):
        svg = '<?xml version="1.0"?><svg viewBox="0 0 10.25 10"><text>one</text></svg>'
        tail = '<?xml version="1.0"?><svg><text>two <tspan>parts</tspan></text></svg>'
        ours, reference = (self.root / name for name in ("ours.svg", "reference.svg"))
        ours.write_text(svg + tail)
        reference.write_text(svg + tail.replace("parts", "pieces"))
        measured = read_svg(ours)
        self.assertEqual(measured.labels, {"one", "two parts"})
        self.assertEqual(measured.elements, 2)
        category, metrics = compare(measured, read_svg(reference))
        self.assertEqual(category, "drift")
        self.assertFalse(metrics["text_set"]["match"])
        self.assertEqual(metrics["viewbox"]["ours"], "10.25 10")

    def test_malformed_and_forged_reports_fail_validation(self):
        self.configure(["match", "blank", "drift"])
        self.assertEqual(self.run_oracle().returncode, 1)
        report = json.loads(self.report.read_text())

        for raw in ("", '{"schema_version":', "[]"):
            with self.subTest(raw=raw):
                self.report.write_text(raw)
                self.assertEqual(self.validate(1).returncode, 4)
                self.assertFalse(self.github_output.exists())

        forged_drift = json.loads(json.dumps(report))
        forged_drift["fixtures"][2]["category"] = "match"
        forged_drift["summary"]["match"] = 3
        forged_drift["summary"]["drift"] = 0

        variants = [
            ("forged-match", forged_drift, 0),
            ("future-timestamp", {**report, "timestamp": "2099-01-01T00:00:00Z"}, 1),
            ("jar-version-prefix", {**report, "jar_version": "PlantUML version 1.2026.30"}, 1),
            ("jar-version-newline", {**report, "jar_version": "PlantUML version 1.2026.3\nreport_valid=true"}, 1),
        ]
        for label, variant, exit_code in variants:
            with self.subTest(label=label):
                self.report.write_text(json.dumps(variant))
                self.assertEqual(self.validate(exit_code).returncode, 4)
                self.assertFalse(self.github_output.exists())

    def test_report_only_manifest_and_empty_promoted_flag_rejected_by_validate_ci(self):
        self.configure(["match"])
        self.manifest.write_text(json.dumps({
            "schema_version": "1.1",
            "name": "report-only manifest",
            "coverage_goals": ["verify validate-ci requires blocking fixtures"],
            "promoted_fixtures": [{
                "path": "tests/fixtures/case-0.puml",
                "gate": "report",
                "family": "sequence",
                "matrix_tags": ["oracle"],
                "evidence": {"visual_gate": "semantic-svg"},
                "issue": 88,
                "reason": "report-only contract test entry",
            }],
        }))
        run = self.run_oracle()
        self.assertEqual(run.returncode, 0, run.stderr)
        validation = self.validate(0)
        self.assertEqual(validation.returncode, 4, validation.stderr)
        self.assertIn("nonempty blocking", validation.stderr)
        self.assertFalse(self.github_output.exists())

        self.configure(["match"])
        env = {
            **os.environ,
            "PUML_ORACLE_JAR": str(self.jar),
            "PUML_ORACLE_JAVA": str(self.root / "java"),
        }
        no_manifest = subprocess.run(
            [
                "/bin/bash", str(self.scripts / "oracle.sh"),
                "--report-file", str(self.report),
                "--promoted-fixtures", "",
            ],
            env=env, capture_output=True, text=True,
        )
        self.assertEqual(no_manifest.returncode, 0, no_manifest.stderr)
        self.assertNotIn("promoted_gate", json.loads(self.report.read_text()))
        validation = self.validate(0)
        self.assertEqual(validation.returncode, 4, validation.stderr)
        self.assertFalse(self.github_output.exists())

    def test_multi_diagram_and_newpage_stream_without_false_jar_only(self):
        multi_block = (
            "@startuml\nAlice -> Bob: Block 1\n@enduml\n\n"
            "@startuml\nCarol -> Dave: Block 2\n@enduml\n"
        )
        newpage_match = (
            "@startuml\nAlice -> Bob: Page 1\nnewpage\nAlice -> Bob: Page 2\n@enduml\n"
        )
        newpage_drift = (
            "@startuml\nAlice -> Bob: Page 1\nnewpage\n' page2-drift\nAlice -> Bob: Page 2\n@enduml\n"
        )
        self.configure([multi_block, newpage_match, newpage_drift], promoted_index=0)
        result = self.run_oracle(extra_args=("--require-jar",))
        # 2 of 3 match (66% -> advisory exit 1), promoted case-0 matches, ZERO false jar-only.
        self.assertEqual(result.returncode, 1, result.stderr)
        report = json.loads(self.report.read_text())
        self.assertEqual(report["summary"]["total"], 3)
        self.assertEqual(report["summary"]["jar_only"], 0)
        self.assertEqual(report["summary"]["match"], 2)
        self.assertEqual(report["summary"]["drift"], 1)

        by_path = {entry["path"]: entry for entry in report["fixtures"]}
        # Every page's elements (2 <rect> + 2 <text> = 4) must be counted across both SVG docs.
        for path in ("tests/fixtures/case-0.puml", "tests/fixtures/case-1.puml"):
            entry = by_path[path]
            self.assertEqual(entry["category"], "match", entry)
            self.assertEqual(entry["metrics"]["elem_count"]["ours"], 4)
            self.assertEqual(entry["metrics"]["elem_count"]["ref"], 4)
            self.assertTrue(entry["metrics"]["text_set"]["match"])

        # Page 2 label mismatch on case-2 must be caught as drift (not hidden or jar-only).
        drift_entry = by_path["tests/fixtures/case-2.puml"]
        self.assertEqual(drift_entry["category"], "drift")
        self.assertEqual(drift_entry["metrics"]["elem_count"]["ours"], 4)
        self.assertEqual(drift_entry["metrics"]["elem_count"]["ref"], 4)
        self.assertFalse(drift_entry["metrics"]["text_set"]["match"])

        validation = self.validate(1)
        self.assertEqual(validation.returncode, 0, validation.stderr)
        self.assertIn("report_valid=true", self.github_output.read_text())

    def test_svg_viewbox_edge_cases_and_percent_drift_zero_reference(self):
        for bad_viewbox in ("0 0 -10 10", "0 0 10 -1", "NaN 0 10 10", "0 Infinity 10 10", "0 0 10"):
            with self.subTest(viewbox=bad_viewbox):
                svg = self.root / "bad.svg"
                svg.write_text(f'<svg viewBox="{bad_viewbox}"><text>hi</text></svg>')
                self.assertIsNone(read_svg(svg))
        self.assertEqual(percent_drift(0, 0), 0)
        self.assertEqual(percent_drift(5, 0), 100)


if __name__ == "__main__":
    unittest.main()
