#!/usr/bin/env python3
"""Measure the six CLI contracts on a candidate and an independent reference."""

from __future__ import annotations

import argparse
import csv
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import statistics
import subprocess
import tempfile
import time
import uuid
import xml.etree.ElementTree as ET

from bench_gate import (
    FIXTURES,
    MEASUREMENT_VERSION,
    REFERENCE_REVISION,
    SAMPLE_COUNTS,
    SCENARIO_NAMES,
    TIMING_TOOL,
    WARMUPS,
    command_trend,
    command_validate_artifacts,
    eval_failures,
    expected_policy_for_mode,
    validate_pair,
)


ROOT = Path(__file__).resolve().parent.parent
ARTIFACTS = ROOT / "docs/benchmarks"
RELEASE_BINARY = Path("target/release/puml")
BUILD_RECEIPT = Path("target/release/puml-bench-build.json")
OUTPUT = Path("render.svg")
HELLO, MULTI = FIXTURES
SCENARIOS = {
    "cold_start_help": ("--help", None),
    "parser_check": (f"--check {HELLO}", None),
    "parser_dump_scene": (f"--dump scene {HELLO}", None),
    "render_file": (f"{HELLO} --output {OUTPUT}", None),
    "render_stdin": ("-", HELLO),
    "render_stdin_multi": ("--multi -", MULTI),
}


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def checked_output(args: list[str], cwd: Path) -> str:
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def compile_profile(source: Path, stripped: bool) -> dict:
    # Compare the actual release settings, without making comment/whitespace edits
    # invalidate a pair. Build-tool configuration and flags can also affect the code.
    manifest = (source / "Cargo.toml").read_text()
    try:
        import tomllib
    except ImportError:
        # System Python on macOS predates tomllib. Fingerprint the release
        # tables conservatively, including build and per-package overrides.
        sections = re.split(r"(?m)(?=^[ \t]*\[)", manifest)
        settings = []
        for section in sections:
            header = section.partition("]")[0].strip()
            # TOML permits both single and double quotes around dotted keys.
            normalized = "".join(header.split()).replace('"', "").replace("'", "")
            if normalized == "[profile.release" or normalized.startswith("[profile.release."):
                settings.append(section.strip())
            elif "\\" in header:
                raise ValueError("escaped profile keys require Python 3.11 or later")
    else:
        settings = tomllib.loads(manifest).get("profile", {}).get("release")
    if not settings:
        raise ValueError(f"{source}: missing [profile.release]")
    flag_names = {
        "CARGO_BUILD_RUSTFLAGS", "CARGO_BUILD_RUSTC", "CARGO_BUILD_RUSTC_WRAPPER",
        "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_TARGET",
        "CARGO_ENCODED_RUSTFLAGS", "CARGO_INCREMENTAL", "RUSTC", "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER", "RUSTFLAGS", "RUSTUP_TOOLCHAIN",
    }
    configuration = {
        "release": settings,
        "flags": {
            key: value for key, value in os.environ.items()
            if key in flag_names or key.startswith(("CARGO_PROFILE_RELEASE_", "CARGO_TARGET_"))
            if key != "CARGO_TARGET_DIR"
        },
        "cargo_config": {
            file.name: digest(file)
            for file in (source / ".cargo/config", source / ".cargo/config.toml")
            if file.is_file()
        },
    }
    compiler = os.environ.get("RUSTC") or os.environ.get("CARGO_BUILD_RUSTC") or "rustc"
    return {
        "cargo_profile": "release",
        "compiler": checked_output([compiler, "-vV"], source),
        "configuration_sha256": hashlib.sha256(
            json.dumps(configuration, sort_keys=True).encode()
        ).hexdigest(),
        "stripped": stripped,
    }


def build_release(source: Path, target: Path, strip_binary: bool) -> Path:
    subprocess.run(
        ["cargo", "build", "--release", "-p", "puml", "--locked", "--bin", "puml",
         "--target-dir", str(target)],
        cwd=source,
        check=True,
    )
    binary = target / "release/puml"
    if strip_binary:
        strip_flag = "-x" if platform.system() == "Darwin" else "--strip-unneeded"
        subprocess.run(["strip", strip_flag, str(binary)], check=True)
    return binary


def candidate_build(profile: dict, revision: str) -> Path:
    print("[bench] building candidate release binary", flush=True)
    binary = build_release(ROOT, ROOT / "target", profile["stripped"])
    receipt = {"revision": revision, "profile": profile, "binary_sha256": digest(binary)}
    (ROOT / BUILD_RECEIPT).write_text(json.dumps(receipt, indent=2) + "\n")
    return binary


def verify_candidate_build(binary: Path, profile: dict, revision: str) -> None:
    receipt_path = ROOT / BUILD_RECEIPT
    if not receipt_path.is_file():
        raise ValueError("enforced --skip-build requires a build receipt from ./scripts/bench.sh --build-only")
    receipt = json.loads(receipt_path.read_text())
    if receipt != {"revision": revision, "profile": profile, "binary_sha256": digest(binary)}:
        raise ValueError("candidate build receipt does not match the revision, compiler, profile or binary")


def build_reference(directory: Path, candidate_profile: dict) -> tuple[Path, dict]:
    source = directory / "source"
    source.mkdir()
    if checked_output(["git", "rev-parse", f"{REFERENCE_REVISION}^{{commit}}"], ROOT) != REFERENCE_REVISION:
        raise ValueError("pinned reference commit is unavailable")
    archive = directory / "source.tar"
    subprocess.run(["git", "archive", "-o", str(archive), REFERENCE_REVISION], cwd=ROOT, check=True)
    subprocess.run(["tar", "-xf", str(archive), "-C", str(source)], check=True)
    archive.unlink()
    profile = compile_profile(source, candidate_profile["stripped"])
    if profile != candidate_profile:
        raise ValueError("pinned reference compiler or release profile differs from candidate")
    print(f"[bench] building pinned reference {REFERENCE_REVISION}", flush=True)
    return build_release(source, directory / "target", profile["stripped"]), profile


def check_svg(text: bytes | str, expected: set[str]) -> None:
    svg = ET.fromstring(text)
    namespace = "{http://www.w3.org/2000/svg}"
    labels = {"".join(node.itertext()) for node in svg.iter(f"{namespace}text")}
    if svg.tag != f"{namespace}svg" or not svg.get("viewBox") or not expected <= labels:
        raise ValueError(f"expected an SVG containing {', '.join(sorted(expected))}")


def check_output(name: str, stdout: bytes, stderr: bytes, cwd: Path) -> None:
    if name == "cold_start_help":
        for token in (b"Usage: puml", b"--check", b"--dump", b"--multi"):
            if token not in stdout:
                raise ValueError(f"help output is missing {token.decode()!r}")
    elif name == "parser_check":
        if stdout or stderr:
            raise ValueError("valid input should pass syntax check without diagnostics")
    elif name == "parser_dump_scene":
        scene = json.loads(stdout)
        lanes = [lane["id"] for lane in scene["lanes"]]
        messages = [row["event"]["kind"]["Message"]["label"] for row in scene["rows"]]
        if set(lanes) != {"Alice", "Bob"} or messages != ["hi", "hello"]:
            raise ValueError("expected the two participants and both messages in the scene JSON")
    elif name == "render_stdin_multi":
        documents = json.loads(stdout)
        if not isinstance(documents, list) or len(documents) != 3:
            raise ValueError("expected three SVG documents in multi-mode JSON")
        expected_labels = ({"A", "B", "one"}, {"B", "C", "two"}, {"C", "A", "three"})
        for document, expected in zip(documents, expected_labels):
            check_svg(document["svg"], expected)
    elif name == "render_file":
        if stdout:
            raise ValueError("file render should write SVG only to its output file")
        check_svg((cwd / OUTPUT).read_bytes(), {"Alice", "Bob", "hi", "hello"})
    elif name == "render_stdin":
        check_svg(stdout, {"Alice", "Bob", "hi", "hello"})
    else:
        raise ValueError(f"unknown benchmark scenario {name!r}")


def run_cli(binary: Path, arguments: list[str], cwd: Path, stdin: bytes | None) -> tuple[subprocess.CompletedProcess, float]:
    # Use one fresh, non-login shell for every call. An allowlist excludes shell
    # startup hooks (including BASH_ENV and exported functions) and trace settings.
    env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "HOME": str(cwd), "TMPDIR": str(cwd)}
    cmd = ["/bin/bash", "--noprofile", "--norc", "-c", 'exec "$@"', "puml-bench", str(binary), *arguments]
    stdin_args = {"stdin": subprocess.DEVNULL} if stdin is None else {"input": stdin}
    start = time.perf_counter_ns()
    result = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, timeout=10, **stdin_args)
    elapsed = (time.perf_counter_ns() - start) / 1_000_000
    return result, elapsed


def run_scenario(binary: Path, name: str, cwd: Path, fixtures: dict[Path, bytes]) -> float:
    arguments, stdin_fixture = SCENARIOS[name]
    try:
        result, elapsed = run_cli(binary, arguments.split(), cwd, fixtures.get(stdin_fixture))
        if result.returncode != 0:
            raise ValueError(f"exit {result.returncode}: {result.stderr.decode(errors='replace').strip()}")
        check_output(name, result.stdout, result.stderr, cwd)
        return elapsed
    except (KeyError, OSError, TypeError, ValueError, ET.ParseError, subprocess.SubprocessError) as exc:
        raise ValueError(f"{name} using {binary}: {exc}") from exc
    finally:
        if name == "render_file":
            (cwd / OUTPUT).unlink(missing_ok=True)


def require_executable(binary: Path) -> Path:
    binary = binary.resolve()
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise ValueError(f"--skip-build requires an existing executable release binary: {binary}")
    return binary


def measure_pair(
    candidate: Path,
    candidate_profile: dict,
    candidate_revision: str,
    mode: str,
    reference: Path | None = None,
    reference_profile: dict | None = None,
) -> tuple[dict, dict | None]:
    candidate = require_executable(candidate)
    binaries = [candidate]
    if reference is not None:
        reference = require_executable(reference)
        if candidate.samefile(reference):
            raise ValueError("candidate and reference must be independently built binaries")
        if not reference_profile or candidate_profile != reference_profile:
            raise ValueError("reference compiler or release profile differs from candidate")
        binaries.append(reference)

    fixtures = {path: (ROOT / path).read_bytes() for path in FIXTURES}
    environment = {
        "host": "local-runner",
        "os": platform.system(),
        "kernel": platform.release(),
        "arch": platform.machine(),
        "rustc": candidate_profile["compiler"].splitlines()[0],
        "timing_tool": TIMING_TOOL,
    }
    context = {
        "version": MEASUREMENT_VERSION,
        "session": uuid.uuid4().hex,
        "fixtures": {str(path): hashlib.sha256(data).hexdigest() for path, data in fixtures.items()},
        "warmups": WARMUPS,
        "profile": candidate_profile,
    }
    timestamp = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    reports = []
    for index, binary in enumerate(binaries):
        stat = binary.stat()
        role = "candidate" if index == 0 else "reference"
        identity = f"{context['session']}:{stat.st_dev}:{stat.st_ino}"
        reports.append({
            "timestamp_utc": timestamp,
            "binary": f"{role}/puml",
            "binary_bytes": stat.st_size,
            "binary_sha256": digest(binary),
            "binary_identity": hashlib.sha256(identity.encode()).hexdigest(),
            "role": role,
            "revision": candidate_revision if index == 0 else REFERENCE_REVISION,
            "mode": mode,
            "environment": environment,
            "measurement": context,
            "benchmark_policy": expected_policy_for_mode(mode),
            "scenarios": [],
        })

    runs = SAMPLE_COUNTS[mode]
    print(f"[bench] mode={mode} backend={TIMING_TOOL} warmups={WARMUPS} samples={runs}", flush=True)
    with tempfile.TemporaryDirectory(prefix="puml-bench-") as temporary:
        cwd = Path(temporary)
        for path, data in fixtures.items():
            (cwd / path.parent).mkdir(parents=True, exist_ok=True)
            (cwd / path).write_bytes(data)
        malformed = cwd / "invalid.puml"
        malformed.write_bytes(b"@startuml\n!include missing-benchmark-fixture.puml\n@enduml\n")
        for binary in binaries:
            result, _ = run_cli(binary, ["--check", malformed.name], cwd, None)
            if result.returncode != 1 or b"missing-benchmark-fixture.puml" not in result.stderr:
                raise ValueError(f"parser_check using {binary}: invalid input must produce a diagnostic")
        for scenario, name in enumerate(SCENARIO_NAMES):
            samples = [[] for _ in binaries]
            for index in range(WARMUPS + runs):
                # Alternate both which build runs first and which build starts
                # each scenario. No competing measurements share runner resources.
                order = range(len(binaries)) if (scenario + index) % 2 == 0 else reversed(range(len(binaries)))
                for binary_index in order:
                    elapsed = run_scenario(binaries[binary_index], name, cwd, fixtures)
                    if index >= WARMUPS:
                        samples[binary_index].append(elapsed)
            for report, times in zip(reports, samples):
                report["scenarios"].append({
                    "name": name,
                    "tool": TIMING_TOOL,
                    "mean_ms": statistics.mean(times),
                    "stddev_ms": statistics.pstdev(times),
                    "runs": runs,
                })
    return reports[0], reports[1] if reference is not None else None


def write_report(output: Path, current: dict, reference: dict | None, baseline: Path) -> None:
    output.mkdir(parents=True, exist_ok=True)
    latest = output / "latest.json"
    latest.write_text(json.dumps(current, indent=2, allow_nan=False) + "\n")
    if reference is not None:
        baseline = output / "latest_reference.json"
        baseline.write_text(json.dumps(reference, indent=2, allow_nan=False) + "\n")
    with (output / "latest.csv").open("w", newline="") as stream:
        writer = csv.writer(stream, lineterminator="\n")
        writer.writerow(["name", "tool", "mean_ms", "stddev_ms", "runs", "timestamp_utc"])
        for row in current["scenarios"]:
            writer.writerow([
                row["name"], row["tool"], f"{row['mean_ms']:.3f}", f"{row['stddev_ms']:.3f}",
                row["runs"], current["timestamp_utc"],
            ])
    md = [
        "# Benchmark Results", "",
        f"- Timestamp (UTC): `{current['timestamp_utc']}`",
        f"- Binary: `{current['binary']}`",
        f"- Mode: `{current['mode']}`",
        f"- Baseline: `{baseline.name}`",
        f"- Timing tool: `{TIMING_TOOL}`",
        "| Scenario | Mean (ms) | Stddev (ms) | Runs | Tool |",
        "|---|---:|---:|---:|---|",
    ]
    for row in current["scenarios"]:
        md.append(f"| `{row['name']}` | {row['mean_ms']:.3f} | {row['stddev_ms']:.3f} | {row['runs']} | `{row['tool']}` |")
    (output / "latest.md").write_text("\n".join(md) + "\n")
    policy = current["benchmark_policy"]
    environment = current["environment"]
    command_trend(argparse.Namespace(
        current=latest, previous=baseline, output_json=output / "latest_trend.json",
        output_md=output / "latest_trend.md", timestamp_utc=current["timestamp_utc"],
        mode=current["mode"], abs_limit=policy["absolute_mean_ms_limit"],
        regression_limit_pct=policy["regression_pct_limit"],
        regression_min_delta_ms=policy["regression_min_delta_ms"], binary_bytes=current["binary_bytes"],
        binary_limit_bytes=policy["binary_limit_bytes"], host=environment["host"],
        os_name=environment["os"], kernel=environment["kernel"], arch=environment["arch"],
        rustc=environment["rustc"], timing_tool=TIMING_TOOL,
    ))


def gate_failures(current: dict, reference: dict | None, mode: str) -> list[str]:
    policy = expected_policy_for_mode(mode)
    if reference is not None:
        validate_pair(current, reference, mode)
    return eval_failures(
        current, reference, mode, policy["absolute_mean_ms_limit"],
        policy["regression_pct_limit"], policy["regression_min_delta_ms"],
        current["binary_bytes"], policy["binary_limit_bytes"],
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--quick", action="store_true", help="run the quick profile")
    parser.add_argument("--dry", action="store_true", help="print scenarios without executing")
    parser.add_argument("--enforce-gates", action="store_true", help="require a passing pinned-reference comparison")
    parser.add_argument("--update-baseline", action="store_true", help="update the historical mode baseline")
    parser.add_argument("--check-artifacts", action="store_true", help="validate committed policy metadata and exit")
    build_mode = parser.add_mutually_exclusive_group()
    build_mode.add_argument("--skip-build", action="store_true", help="reuse an existing executable target/release/puml")
    build_mode.add_argument("--build-only", action="store_true", help="build the candidate and record its release profile")
    parser.add_argument("--output-dir", type=Path, default=ARTIFACTS, help="directory for benchmark reports")
    args = parser.parse_args()
    mode = "quick" if args.quick else "full"
    baseline = ARTIFACTS / f"baseline_{mode}.json"
    if args.enforce_gates and (args.dry or args.check_artifacts):
        parser.error("--enforce-gates requires a measurement")
    if args.check_artifacts:
        return command_validate_artifacts(argparse.Namespace(
            artifact=[ARTIFACTS / f for f in ("latest.json", "latest_trend.json", "baseline_full.json", "baseline_quick.json")]
        ))
    if args.dry:
        print(f"[bench] dry run (no execution) mode={mode} backend={TIMING_TOOL} binary={ROOT / RELEASE_BINARY}")
        for name, (arguments, stdin_fixture) in SCENARIOS.items():
            stdin = f" < {stdin_fixture}" if stdin_fixture else ""
            print(f"  - {name}: puml {arguments}{stdin}")
        return 0
    if args.update_baseline and args.enforce_gates:
        parser.error("--update-baseline is for historical reports and cannot be used with --enforce-gates")
    if args.build_only and (args.update_baseline or args.enforce_gates):
        parser.error("--build-only cannot be combined with benchmark evaluation or updates")

    try:
        stripped = os.environ.get("PUML_BENCH_STRIPPED") == "1"
        profile = compile_profile(ROOT, stripped)
        binary = ROOT / RELEASE_BINARY
        revision = checked_output(["git", "rev-parse", "HEAD"], ROOT)
        if args.skip_build:
            require_executable(binary)
            if args.enforce_gates:
                verify_candidate_build(binary, profile, revision)
        else:
            binary = candidate_build(profile, revision)
        if args.build_only:
            return 0
        if args.enforce_gates:
            with tempfile.TemporaryDirectory(prefix="puml-bench-reference-") as temporary:
                reference, reference_profile = build_reference(Path(temporary), profile)
                current, previous = measure_pair(binary, profile, revision, mode, reference, reference_profile)
                if previous is None:
                    raise ValueError("missing pinned reference measurement")
        else:
            current, previous = measure_pair(binary, profile, revision, mode)

        failures = gate_failures(current, previous, mode)
        if not isinstance(failures, list):
            raise ValueError("benchmark evaluator did not return a result")
        write_report(args.output_dir, current, previous, baseline)
        if failures:
            status = "gate failures" if args.enforce_gates else "gate warnings"
            print(f"[bench] {status}:")
            for failure in failures:
                print(f"  - {failure}")
        else:
            print("[bench] gates: pass" if args.enforce_gates else "[bench] absolute timing and size checks: pass")
        print(f"[bench] trend: {args.output_dir / 'latest_trend.json'}")
        if failures and (args.enforce_gates or args.update_baseline):
            return 1
        if args.update_baseline:
            baseline.write_text(json.dumps(current, indent=2, allow_nan=False) + "\n")
            print(f"[bench] historical baseline updated: {baseline}")
    except (OSError, ValueError, OverflowError, subprocess.SubprocessError) as exc:
        parser.exit(1, f"[bench] {exc}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
