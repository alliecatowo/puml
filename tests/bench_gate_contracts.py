"""Benchmark contract tests without compiling or timing PUML."""

from copy import deepcopy
import contextlib
import io
import json
import os
from pathlib import Path
from subprocess import CompletedProcess, run
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))

import bench_gate
import bench_run


PROFILE = {
    "cargo_profile": "release",
    "compiler": "rustc test",
    "configuration_sha256": "a" * 64,
    "stripped": False,
}


def reports(mode):
    candidate = {
        "revision": "2" * 40,
        "binary": "candidate/puml",
        "binary_bytes": 10_000_000,
        "binary_identity": "1" * 64,
        "binary_sha256": "a" * 64,
        "role": "candidate",
        "mode": mode,
        "environment": {
            "host": "local-runner", "os": "Linux", "kernel": "test", "arch": "aarch64",
            "rustc": "rustc test", "timing_tool": bench_gate.TIMING_TOOL,
        },
        "measurement": {
            "version": bench_gate.MEASUREMENT_VERSION, "session": "a" * 32,
            "fixtures": {str(path): "a" * 64 for path in bench_gate.FIXTURES},
            "warmups": bench_gate.WARMUPS, "profile": deepcopy(PROFILE),
        },
        "benchmark_policy": bench_gate.expected_policy_for_mode(mode),
        "scenarios": [
            {
                "name": name, "tool": bench_gate.TIMING_TOOL, "mean_ms": 100.0,
                "stddev_ms": 0.1, "runs": bench_gate.SAMPLE_COUNTS[mode],
            }
            for name in bench_gate.SCENARIO_NAMES
        ],
    }
    reference = deepcopy(candidate)
    reference.update(
        binary="reference/puml", binary_identity="2" * 64,
        role="reference", revision=bench_gate.REFERENCE_REVISION,
    )
    return candidate, reference


class GateContracts(unittest.TestCase):
    def test_original_limits_in_both_profiles(self):
        for mode, absolute, relative, delta in (("full", 250, 10, 40), ("quick", 350, 20, 50)):
            with self.subTest(mode=mode):
                candidate, reference = reports(mode)
                policy = candidate["benchmark_policy"]
                self.assertEqual(policy["binary_limit_bytes"], 16_000_000)
                self.assertEqual(policy["absolute_mean_ms_limit"], absolute)
                self.assertEqual(policy["regression_pct_limit"], relative)
                self.assertEqual(policy["regression_min_delta_ms"], delta)
                self.assertEqual(bench_run.gate_failures(candidate, reference, mode), [])
                candidate["scenarios"][0]["mean_ms"] = 100 + delta
                self.assertEqual(bench_run.gate_failures(candidate, reference, mode), [])
                candidate["scenarios"][0]["mean_ms"] += 0.1
                self.assertIn("regression", bench_run.gate_failures(candidate, reference, mode)[0])
                candidate["scenarios"][0]["mean_ms"] = absolute + 1
                candidate["binary_bytes"] = 16_000_001
                failures = bench_run.gate_failures(candidate, reference, mode)
                self.assertEqual(len(failures), 3)
                for expected in ("binary size", "absolute limit", "regression"):
                    self.assertTrue(any(expected in item for item in failures))
        candidate, reference = reports("full")
        candidate["scenarios"][0]["mean_ms"], reference["scenarios"][0]["mean_ms"] = 551, 510
        self.assertEqual(len(bench_run.gate_failures(candidate, reference, "full")), 1)

    def test_rejects_incomplete_and_incompatible_pair(self):
        candidate, reference = reports("full")
        with self.assertRaisesRegex(ValueError, "reference benchmark report"):
            bench_gate.validate_pair(candidate, None, "full")
        for key, value in (
            ("mode", "quick"), ("revision", "1" * 40), ("benchmark_policy", {}),
            ("binary_bytes", 0), ("binary_identity", candidate["binary_identity"]),
            ("scenarios", reference["scenarios"][:-1]), ("scenarios", [reference["scenarios"][0]] * 6),
        ):
            with self.subTest(key=key), self.assertRaises(ValueError):
                bench_gate.validate_pair(candidate, {**reference, key: value}, "full")
        for section, key, value in (
            ("environment", "timing_tool", "hyperfine"),
            ("environment", "kernel", "another-host"),
            ("measurement", "session", "b" * 32),
            ("measurement", "version", "old"),
            ("measurement", "warmups", 1),
            ("measurement", "fixtures", {str(path): "b" * 64 for path in bench_gate.FIXTURES}),
            ("measurement", "profile", {**PROFILE, "stripped": True}),
            ("measurement", "profile", {**PROFILE, "cargo_profile": "release-ci"}),
            ("measurement", "profile", {**PROFILE, "compiler": "rustc different"}),
            ("measurement", "profile", {**PROFILE, "configuration_sha256": "c" * 64}),
        ):
            with self.subTest(section=section, key=key), self.assertRaises(ValueError):
                altered = deepcopy(reference)
                altered[section][key] = value
                bench_gate.validate_pair(candidate, altered, "full")

    def test_rejects_bad_metrics_in_either_role(self):
        for role in (0, 1):
            for key, value in (
                ("mean_ms", None), ("mean_ms", "100.0"), ("mean_ms", True), ("mean_ms", 0),
                ("mean_ms", float("nan")), ("mean_ms", float("inf")),
                ("stddev_ms", -0.1), ("stddev_ms", float("inf")), ("runs", 11),
            ):
                with self.subTest(role=role, key=key, value=value), self.assertRaises(ValueError):
                    pair = reports("full")
                    pair[role]["scenarios"][0][key] = value
                    bench_gate.validate_pair(*pair, "full")

    def test_evaluator_rejects_missing_malformed_or_failing_reports(self):
        candidate, reference = reports("full")
        with TemporaryDirectory() as directory:
            current = Path(directory) / "candidate.json"
            former = Path(directory) / "reference.json"
            current.write_text(json.dumps(candidate))
            command = [
                sys.executable, str(ROOT / "scripts/bench_gate.py"), "failures",
                "--current", str(current), "--previous", str(former), "--mode", "full",
            ]
            self.assertEqual(run(command, capture_output=True).returncode, 1)
            former.write_text("{bad JSON")
            self.assertEqual(run(command, capture_output=True).returncode, 1)
            former.write_text(json.dumps(reference))
            self.assertEqual(run(command, capture_output=True).returncode, 0)
            former.write_text(json.dumps(reports("quick")[1]))
            mismatch = run(command, capture_output=True, text=True)
            self.assertEqual(mismatch.returncode, 1)
            self.assertIn("mode or policy", mismatch.stderr)
            former.write_text(json.dumps(reference))
            candidate["binary_bytes"] = 16_000_001
            candidate["scenarios"][0]["mean_ms"] = 260
            current.write_text(json.dumps(candidate))
            failure = run(command, capture_output=True, text=True)
            self.assertEqual(failure.returncode, 1)
            self.assertIn("binary size 16000001B exceeds 16000000B", failure.stdout)
            self.assertIn("mean 260.000ms exceeds absolute limit 250.000ms", failure.stdout)
            self.assertIn("regression 160.000% exceeds limit 10.000%", failure.stdout)
            self.assertIn("delta 160.000ms exceeds floor 40.000ms", failure.stdout)

    def test_release_build_contract(self):
        with TemporaryDirectory() as directory, patch.object(bench_run.subprocess, "run") as invoke:
            root = Path(directory)
            target = root / "target"
            self.assertEqual(bench_run.build_release(root, target, False), root / bench_run.RELEASE_BINARY)
            invoke.assert_called_once_with(
                ["cargo", "build", "--release", "-p", "puml", "--locked", "--bin", "puml",
                 "--target-dir", str(target)],
                cwd=root, check=True,
            )

    def test_alternates_warmups_and_samples_between_independent_files(self):
        with TemporaryDirectory() as directory, contextlib.redirect_stdout(io.StringIO()):
            candidate, reference = (Path(directory).resolve() / name for name in ("candidate", "reference"))
            for binary in (candidate, reference):
                binary.write_bytes(b"same bytes from separate files")
                binary.chmod(0o700)
            invalid_file = CompletedProcess([], 1, b"", b"missing-benchmark-fixture.puml")
            for mode in ("full", "quick"):
                with self.subTest(mode=mode), patch.object(bench_run, "run_cli", return_value=(invalid_file, 1.0)), patch.object(
                    bench_run, "run_scenario", return_value=1.0,
                ) as scenario:
                    current, previous = bench_run.measure_pair(
                        candidate, PROFILE, "2" * 40, mode, reference, PROFILE,
                    )
                    bench_gate.validate_pair(current, previous, mode)
                    runs = bench_gate.SAMPLE_COUNTS[mode] + bench_gate.WARMUPS
                    self.assertEqual(scenario.call_count, runs * 2 * len(bench_gate.SCENARIO_NAMES))
                    self.assertEqual(
                        [call.args[0] for call in scenario.call_args_list[:4]],
                        [candidate, reference, reference, candidate],
                    )
            alias = Path(directory) / "alias"
            os.link(candidate, alias)
            with self.assertRaisesRegex(ValueError, "independently built"):
                bench_run.measure_pair(candidate, PROFILE, "2" * 40, "quick", alias, PROFILE)
            with self.assertRaisesRegex(ValueError, "profile differs"):
                bench_run.measure_pair(
                    candidate, PROFILE, "2" * 40, "quick", reference, {**PROFILE, "stripped": True},
                )

    def test_profile_includes_per_package_overrides(self):
        with TemporaryDirectory() as directory, patch.object(bench_run, "checked_output", return_value="rustc test"):
            root = Path(directory)
            manifest = root / "Cargo.toml"
            original = '[profile.release]\nopt-level = "z"\n[profile.release-ci]\ninherits = "release"\n'
            manifest.write_text(original)
            profile = bench_run.compile_profile(root, False)
            for table in ("profile.release.package.example", 'profile."release".build-override'):
                manifest.write_text(original + f'[{table}]\nopt-level = 0\n')
                self.assertNotEqual(bench_run.compile_profile(root, False), profile)

    def test_compiler_overrides_are_probed(self):
        with patch.object(bench_run, "checked_output", return_value="rustc test") as probe:
            with patch.dict(os.environ, {"RUSTC": "", "CARGO_BUILD_RUSTC": "cargo-compiler"}):
                bench_run.compile_profile(ROOT, False)
                probe.assert_called_with(["cargo-compiler", "-vV"], ROOT)
                os.environ["RUSTC"] = "explicit-compiler"
                bench_run.compile_profile(ROOT, False)
                probe.assert_called_with(["explicit-compiler", "-vV"], ROOT)

    def test_wrong_output_fails_even_when_the_process_succeeds(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            fixtures = {path: b"test" for path in bench_gate.FIXTURES}
            for name in bench_gate.SCENARIO_NAMES:
                result = CompletedProcess([], 0, b"invalid", b"")
                if name == "render_file":
                    result.stdout = b""
                    (root / bench_run.OUTPUT).write_bytes(b"<svg/>")
                with self.subTest(name=name), patch.object(bench_run, "run_cli", return_value=(result, 1.0)):
                    with self.assertRaisesRegex(ValueError, name):
                        bench_run.run_scenario(root / "candidate", name, root, fixtures)
            self.assertFalse((root / bench_run.OUTPUT).exists())

    def test_candidate_reuse_requires_exact_receipt(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / bench_run.RELEASE_BINARY
            receipt = root / bench_run.BUILD_RECEIPT
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"candidate")
            revision = "2" * 40
            with patch.object(bench_run, "ROOT", root):
                with self.assertRaisesRegex(ValueError, "requires a build receipt"):
                    bench_run.verify_candidate_build(binary, PROFILE, revision)
                receipt.write_text(json.dumps({
                    "revision": revision, "profile": PROFILE, "binary_sha256": bench_run.digest(binary),
                }))
                bench_run.verify_candidate_build(binary, PROFILE, revision)
                binary.write_bytes(b"replaced")
                with self.assertRaisesRegex(ValueError, "does not match"):
                    bench_run.verify_candidate_build(binary, PROFILE, revision)

    def test_non_measuring_flags_cannot_pass_enforcement(self):
        for flag in ("--dry", "--check-artifacts", "--build-only", "--update-baseline"):
            result = run(
                ["/bin/bash", str(ROOT / "scripts/bench.sh"), "--enforce-gates", flag],
                capture_output=True,
            )
            self.assertEqual(result.returncode, 2, result.stdout)

    def test_fresh_shell_ignores_startup_profiles_and_preserves_argv(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root / "test script"
            binary.write_text('#!/bin/sh\nprintf "%s" "$1"\n')
            binary.chmod(0o700)
            marker = root / "profile-ran"
            hook = f"printf started > {str(marker)!r}\n"
            (root / ".bash_profile").write_text(hook)
            (root / "hook").write_text(hook)
            with patch.dict(os.environ, {"BASH_ENV": str(root / "hook"), "HOME": str(root)}):
                result, _ = bench_run.run_cli(binary, ["one argument"], root, None)
            self.assertEqual(result.returncode, 0)
            self.assertEqual(result.stdout, b"one argument")
            self.assertFalse(marker.exists())

    def test_default_bash_scripts_forward_no_extra_arguments(self):
        with TemporaryDirectory() as directory:
            root = Path(directory)
            scripts, smoke = root / "scripts", root / "agent-pack/tests"
            scripts.mkdir()
            smoke.mkdir(parents=True)
            for name in ("autonomy-check.sh", "harness-check.sh"):
                (scripts / name).write_text((ROOT / "scripts" / name).read_text())
            (scripts / "bench.sh").write_text('test "$#" = 0\n')
            (scripts / "validate_agent_pack.py").write_text("")
            (scripts / "render_check.py").write_text(
                'import sys\nassert sys.argv[1:] == ["--fail-on-doc-drift"]\n',
            )
            (smoke / "mcp_smoke.sh").write_text("")
            cargo = root / "cargo"
            cargo.write_text("#!/bin/sh\nexit 0\n")
            cargo.chmod(0o700)
            result = run(
                ["/bin/bash", str(scripts / "autonomy-check.sh")],
                env={**os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}"},
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("[harness] complete", result.stdout)
            self.assertIn("[autonomy] complete", result.stdout)


if __name__ == "__main__":
    unittest.main()
