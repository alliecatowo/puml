#!/usr/bin/env python3
"""Benchmark trend + gate evaluation helper.

This script keeps benchmark gate logic testable outside shell glue.
"""

from __future__ import annotations

import argparse
import json
import math
import pathlib
import re
import sys

POLICY_VERSION = "bench-gate-v2-2026-05-17"
MEASUREMENT_VERSION = "paired-cli-v1"
REFERENCE_REVISION = "e38e45dd6c790251b67d295b4053bdd2a8fe6c34"
TIMING_TOOL = "python-perf-counter"
WARMUPS = 2
SAMPLE_COUNTS = {"full": 12, "quick": 7}
FIXTURES = (
    pathlib.Path("tests/fixtures/basic/hello.puml"),
    pathlib.Path("tests/fixtures/structure/multi_three.puml"),
)
SCENARIO_NAMES = (
    "cold_start_help",
    "parser_check",
    "parser_dump_scene",
    "render_file",
    "render_stdin",
    "render_stdin_multi",
)


def policy_metadata(
    *,
    mode: str,
    abs_limit: float,
    regression_limit_pct: float,
    regression_min_delta_ms: float,
    binary_limit_bytes: int,
) -> dict:
    return {
        "version": POLICY_VERSION,
        "mode": mode,
        "absolute_mean_ms_limit": abs_limit,
        "regression_pct_limit": regression_limit_pct,
        "regression_min_delta_ms": regression_min_delta_ms,
        "binary_limit_bytes": binary_limit_bytes,
    }


def expected_policy_for_mode(mode: str) -> dict:
    if mode == "full":
        return policy_metadata(
            mode="full",
            abs_limit=250.0,
            regression_limit_pct=10.0,
            regression_min_delta_ms=40.0,
            binary_limit_bytes=16_000_000,
        )
    if mode == "quick":
        return policy_metadata(
            mode="quick",
            abs_limit=350.0,
            regression_limit_pct=20.0,
            regression_min_delta_ms=50.0,
            binary_limit_bytes=16_000_000,
        )
    raise ValueError(f"unknown benchmark policy mode: {mode}")


def load_json(path: pathlib.Path) -> dict:
    return json.loads(path.read_text())


def maybe_load_json(path: pathlib.Path) -> dict | None:
    if not path.exists() or path.stat().st_size == 0:
        return None
    return load_json(path)


def build_rows(current: dict, previous: dict | None) -> list[dict]:
    prev_means: dict[str, float] = {}
    if previous:
        for item in previous.get("scenarios", []):
            prev_means[item["name"]] = float(item["mean_ms"])

    rows: list[dict] = []
    for item in current.get("scenarios", []):
        name = item["name"]
        curr = float(item["mean_ms"])
        prev_val = prev_means.get(name)
        delta_ms = None if prev_val is None else round(curr - prev_val, 3)
        delta_pct = None
        if prev_val not in (None, 0.0):
            delta_pct = round(((curr - prev_val) / prev_val) * 100.0, 3)
        rows.append(
            {
                "name": name,
                "current_mean_ms": round(curr, 3),
                "previous_mean_ms": None if prev_val is None else round(prev_val, 3),
                "delta_ms": delta_ms,
                "delta_pct": delta_pct,
            }
        )

    rows.sort(key=lambda r: r["name"])
    return rows


def command_trend(args: argparse.Namespace) -> int:
    current = load_json(args.current)
    previous = maybe_load_json(args.previous)
    policy = policy_metadata(
        mode=args.mode,
        abs_limit=args.abs_limit,
        regression_limit_pct=args.regression_limit_pct,
        regression_min_delta_ms=args.regression_min_delta_ms,
        binary_limit_bytes=args.binary_limit_bytes,
    )

    baseline_mode_match = previous is not None and previous.get("mode") == args.mode
    if previous and not baseline_mode_match:
        previous = None

    rows = build_rows(current, previous)
    paired = bool(
        previous and previous.get("role") == "reference"
        and current.get("measurement") == previous.get("measurement")
    )

    trend = {
        "timestamp_utc": args.timestamp_utc,
        "mode": args.mode,
        "source": args.current.name,
        "baseline_source": args.previous.name,
        "binary": {
            "path": current.get("binary"),
            "size_bytes": args.binary_bytes,
            "limit_bytes": args.binary_limit_bytes,
            "within_limit": args.binary_bytes <= args.binary_limit_bytes,
        },
        "gates": {
            "absolute_mean_ms_limit": args.abs_limit,
            "regression_pct_limit": args.regression_limit_pct,
            "regression_min_delta_ms": args.regression_min_delta_ms,
        },
        "benchmark_policy": policy,
        "scenarios": rows,
        "baseline": {
            "timestamp_utc": None if previous is None else previous.get("timestamp_utc"),
            "available": previous is not None,
            "mode_match": baseline_mode_match,
            "kind": "pinned-reference" if paired else "historical",
            "revision": previous.get("revision") if paired else None,
        },
        "environment": {
            "host": args.host,
            "os": args.os_name,
            "kernel": args.kernel,
            "arch": args.arch,
            "rustc": args.rustc,
            "timing_tool": args.timing_tool,
        },
        "plantuml_oracle": {
            "status": "todo",
            "notes": "No-Java baseline keeps oracle placeholders only.",
        },
    }

    args.output_json.write_text(json.dumps(trend, indent=2, sort_keys=True) + "\n")

    lines = [
        "# Benchmark Trend",
        "",
        f"- Timestamp (UTC): `{args.timestamp_utc}`",
        f"- Mode: `{args.mode}`",
        f"- Baseline source: `{args.previous.name}`",
        f"- Baseline kind: `{trend['baseline']['kind']}`",
        f"- Reference revision: `{trend['baseline']['revision'] or 'n/a'}`",
        f"- Baseline mode match: `{str(baseline_mode_match).lower()}`",
        f"- Baseline timestamp (UTC): `{trend['baseline']['timestamp_utc'] or 'none'}`",
        f"- Binary: `{args.binary_bytes}` bytes (limit `{args.binary_limit_bytes}`)",
        (
            f"- Regression gate: delta > `{args.regression_limit_pct:.3f}%` "
            f"and `>{args.regression_min_delta_ms:.3f}ms`"
        ),
        "",
        "| Scenario | Current Mean (ms) | Previous Mean (ms) | Delta (ms) | Delta (%) |",
        "|---|---:|---:|---:|---:|",
    ]

    for row in rows:
        prev_mean = "n/a" if row["previous_mean_ms"] is None else f"{row['previous_mean_ms']:.3f}"
        delta_ms = "n/a" if row["delta_ms"] is None else f"{row['delta_ms']:.3f}"
        delta_pct = "n/a" if row["delta_pct"] is None else f"{row['delta_pct']:.3f}"
        lines.append(
            f"| `{row['name']}` | {row['current_mean_ms']:.3f} | {prev_mean} | {delta_ms} | {delta_pct} |"
        )

    lines.extend(
        [
            "",
            "## PlantUML Oracle",
            "- Status: `todo`",
            "- Notes: no-Java baseline keeps oracle placeholders only.",
        ]
    )
    args.output_md.write_text("\n".join(lines) + "\n")
    return 0


def hex_string(value: object, length: int) -> bool:
    return isinstance(value, str) and re.fullmatch(f"[a-f0-9]{{{length}}}", value) is not None


def validate_pair(current: dict, previous: dict, mode: str) -> None:
    policy = expected_policy_for_mode(mode)
    for role, report in (("candidate", current), ("reference", previous)):
        if not isinstance(report, dict) or report.get("role") != role:
            raise ValueError(f"missing or invalid {role} benchmark report")
        if report.get("mode") != mode or report.get("benchmark_policy") != policy:
            raise ValueError(f"{role} benchmark mode or policy does not match {mode}")
        if not hex_string(report.get("revision"), 40):
            raise ValueError(f"{role} benchmark revision is missing or malformed")
        if report.get("binary") != f"{role}/puml" or not hex_string(report.get("binary_identity"), 64):
            raise ValueError(f"{role} binary identity is missing or invalid")
        if type(report.get("binary_bytes")) is not int or report["binary_bytes"] <= 0:
            raise ValueError(f"{role} binary size is missing or invalid")
        if not hex_string(report.get("binary_sha256"), 64):
            raise ValueError(f"{role} binary digest is missing or invalid")
        environment = report.get("environment")
        if not isinstance(environment, dict) or environment.get("timing_tool") != TIMING_TOOL or any(
            not isinstance(environment.get(field), str) or not environment[field]
            for field in ("host", "os", "kernel", "arch", "rustc")
        ):
            raise ValueError(f"{role} benchmark environment or timing backend is missing or invalid")
        measurement = report.get("measurement")
        if not isinstance(measurement, dict) or measurement.get("version") != MEASUREMENT_VERSION:
            raise ValueError(f"{role} benchmark measurement method is missing or incompatible")
        if not hex_string(measurement.get("session"), 32) or measurement.get("warmups") != WARMUPS:
            raise ValueError(f"{role} benchmark session or warmups are missing or invalid")
        fixtures = measurement.get("fixtures")
        if not isinstance(fixtures, dict) or set(fixtures) != set(map(str, FIXTURES)) or any(
            not hex_string(value, 64) for value in fixtures.values()
        ):
            raise ValueError(f"{role} benchmark fixture digests are missing or invalid")
        profile = measurement.get("profile")
        if (
            not isinstance(profile, dict) or profile.get("cargo_profile") != "release"
            or not isinstance(profile.get("compiler"), str) or not profile["compiler"]
            or not hex_string(profile.get("configuration_sha256"), 64)
            or type(profile.get("stripped")) is not bool
            or profile["compiler"].splitlines()[0] != environment["rustc"]
        ):
            raise ValueError(f"{role} benchmark compiler or release profile is missing or invalid")
        scenarios = report.get("scenarios")
        if not isinstance(scenarios, list) or any(
            not isinstance(row, dict) or not isinstance(row.get("name"), str) for row in scenarios
        ):
            raise ValueError(f"{role} benchmark scenarios are missing or malformed")
        names = [row["name"] for row in scenarios]
        if len(names) != len(SCENARIO_NAMES) or set(names) != set(SCENARIO_NAMES):
            raise ValueError(f"{role} benchmark must include each of the six scenarios exactly once")
        for row in scenarios:
            if row.get("tool") != TIMING_TOOL or type(row.get("runs")) is not int or row["runs"] != SAMPLE_COUNTS[mode]:
                raise ValueError(f"{role} {row['name']}: invalid timing backend or sample count")
            mean, deviation = row.get("mean_ms"), row.get("stddev_ms")
            if (
                type(mean) not in (int, float) or not math.isfinite(mean) or mean <= 0
                or type(deviation) not in (int, float) or not math.isfinite(deviation) or deviation < 0
            ):
                raise ValueError(f"{role} {row['name']}: missing or invalid timing metrics")

    if previous["revision"] != REFERENCE_REVISION:
        raise ValueError("reference revision does not match the pinned commit")
    if current["binary_identity"] == previous["binary_identity"]:
        raise ValueError("candidate and reference must be independently built binaries")
    if current["environment"] != previous["environment"]:
        raise ValueError("candidate and reference benchmark environments differ")
    for field in ("session", "fixtures", "profile", "warmups", "version"):
        if current["measurement"][field] != previous["measurement"][field]:
            raise ValueError(f"candidate and reference benchmark {field} differ")


def eval_failures(
    current: dict,
    previous: dict | None,
    mode: str,
    abs_limit: float,
    regression_limit_pct: float,
    regression_min_delta_ms: float,
    binary_bytes: int,
    binary_limit_bytes: int,
) -> list[str]:
    failures: list[str] = []

    if binary_bytes > binary_limit_bytes:
        failures.append(f"binary size {binary_bytes}B exceeds {binary_limit_bytes}B")

    prev_map: dict[str, float] = {}
    can_compare_regression = False
    if previous and previous.get("mode") == mode:
        can_compare_regression = True
        for item in previous.get("scenarios", []):
            prev_map[item["name"]] = float(item["mean_ms"])

    for item in current.get("scenarios", []):
        name = item["name"]
        curr = float(item["mean_ms"])
        if curr > abs_limit:
            failures.append(
                f"{name}: mean {curr:.3f}ms exceeds absolute limit {abs_limit:.3f}ms"
            )

        if can_compare_regression:
            prev = prev_map.get(name)
            if prev is not None and prev > 0:
                delta_ms = curr - prev
                delta_pct = ((curr - prev) / prev) * 100.0
                if delta_pct > regression_limit_pct and delta_ms > regression_min_delta_ms:
                    failures.append(
                        (
                            f"{name}: regression {delta_pct:.3f}% exceeds limit "
                            f"{regression_limit_pct:.3f}% and delta {delta_ms:.3f}ms "
                            f"exceeds floor {regression_min_delta_ms:.3f}ms "
                            f"(current {curr:.3f}ms vs previous {prev:.3f}ms)"
                        )
                    )

    return failures


def compare_policy(path: pathlib.Path, artifact: dict) -> list[str]:
    mode = artifact.get("mode")
    if mode not in ("full", "quick"):
        return [f"{path}: missing or unsupported mode for benchmark policy validation"]

    expected = expected_policy_for_mode(mode)
    actual = artifact.get("benchmark_policy")
    failures: list[str] = []
    if not isinstance(actual, dict):
        return [f"{path}: missing benchmark_policy metadata"]

    for key, expected_value in expected.items():
        actual_value = actual.get(key)
        if actual_value != expected_value:
            failures.append(
                f"{path}: benchmark_policy.{key} is {actual_value!r}, expected {expected_value!r}"
            )

    gates = artifact.get("gates")
    if isinstance(gates, dict):
        gate_checks = {
            "absolute_mean_ms_limit": expected["absolute_mean_ms_limit"],
            "regression_pct_limit": expected["regression_pct_limit"],
            "regression_min_delta_ms": expected["regression_min_delta_ms"],
        }
        for key, expected_value in gate_checks.items():
            actual_value = gates.get(key)
            if actual_value != expected_value:
                failures.append(f"{path}: gates.{key} is {actual_value!r}, expected {expected_value!r}")

    binary = artifact.get("binary")
    if isinstance(binary, dict):
        actual_limit = binary.get("limit_bytes")
        expected_limit = expected["binary_limit_bytes"]
        if actual_limit != expected_limit:
            failures.append(
                f"{path}: binary.limit_bytes is {actual_limit!r}, expected {expected_limit!r}"
            )

    return failures


def command_validate_artifacts(args: argparse.Namespace) -> int:
    failures: list[str] = []
    for path in args.artifact:
        artifact = load_json(path)
        failures.extend(compare_policy(path, artifact))

    for failure in failures:
        print(failure)
    return 1 if failures else 0


def command_failures(args: argparse.Namespace) -> int:
    current = load_json(args.current)
    previous = load_json(args.previous)
    validate_pair(current, previous, args.mode)
    policy = expected_policy_for_mode(args.mode)
    failures = eval_failures(
        current=current,
        previous=previous,
        mode=args.mode,
        abs_limit=policy["absolute_mean_ms_limit"],
        regression_limit_pct=policy["regression_pct_limit"],
        regression_min_delta_ms=policy["regression_min_delta_ms"],
        binary_bytes=current["binary_bytes"],
        binary_limit_bytes=policy["binary_limit_bytes"],
    )

    for line in failures:
        print(line)
    return 1 if failures else 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Benchmark gate helper")
    sub = parser.add_subparsers(dest="cmd", required=True)

    trend = sub.add_parser("trend", help="write trend json+markdown")
    trend.add_argument("--current", type=pathlib.Path, required=True)
    trend.add_argument("--previous", type=pathlib.Path, required=True)
    trend.add_argument("--output-json", type=pathlib.Path, required=True)
    trend.add_argument("--output-md", type=pathlib.Path, required=True)
    trend.add_argument("--timestamp-utc", required=True)
    trend.add_argument("--mode", required=True)
    trend.add_argument("--abs-limit", type=float, required=True)
    trend.add_argument("--regression-limit-pct", type=float, required=True)
    trend.add_argument("--regression-min-delta-ms", type=float, required=True)
    trend.add_argument("--binary-bytes", type=int, required=True)
    trend.add_argument("--binary-limit-bytes", type=int, required=True)
    trend.add_argument("--host", required=True)
    trend.add_argument("--os-name", required=True)
    trend.add_argument("--kernel", required=True)
    trend.add_argument("--arch", required=True)
    trend.add_argument("--rustc", required=True)
    trend.add_argument("--timing-tool", required=True)
    trend.set_defaults(func=command_trend)

    failures = sub.add_parser("failures", help="print gate failures")
    failures.add_argument("--current", type=pathlib.Path, required=True)
    failures.add_argument("--previous", type=pathlib.Path, required=True)
    failures.add_argument("--mode", required=True)
    failures.set_defaults(func=command_failures)

    validate = sub.add_parser(
        "validate-artifacts",
        help="fail if committed benchmark JSON artifacts do not match current gate policy",
    )
    validate.add_argument("artifact", nargs="+", type=pathlib.Path)
    validate.set_defaults(func=command_validate_artifacts)

    return parser


def main() -> int:
    parser = build_parser()
    args = parser.parse_args()
    try:
        return int(args.func(args))
    except (OSError, ValueError, OverflowError) as exc:
        parser.exit(1, f"[bench] {exc}\n")


if __name__ == "__main__":
    sys.exit(main())
