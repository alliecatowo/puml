#!/usr/bin/env python3
"""Produce full oracle reports and verify configured CI results before using them."""

from __future__ import annotations

import argparse
from collections import Counter
from datetime import datetime, timezone
from decimal import Decimal, InvalidOperation
import json
import os
from pathlib import Path
import re
import sys
from tempfile import NamedTemporaryFile

from oracle_promoted_gate import VALID_CATEGORIES, evaluate, read_json, validate_manifest
from oracle_svg import compare, percent_drift, read_svg


TECHNICAL_ERROR = 4


def raise_walk_error(error: OSError) -> None:
    raise error


def discover(directories: list[Path]) -> list[Path]:
    fixtures = set()
    for directory in directories:
        if directory == Path(os.devnull):
            continue
        if not directory.is_dir():
            raise ValueError(f"oracle fixture directory not found: {directory}")
        for root, _, files in os.walk(directory.resolve(), onerror=raise_walk_error):
            for name in files:
                path = Path(root) / name
                if name.endswith(".puml") and not path.is_symlink() and path.is_file():
                    fixtures.add(path)
    if not fixtures:
        raise ValueError("configured oracle found no fixtures")
    return sorted(fixtures)


def report_path(path: Path, root: Path) -> str:
    return str(path.relative_to(root)) if path.is_relative_to(root) else str(path)


def fixture_report(args: argparse.Namespace) -> int:
    ours = read_svg(args.ours) if args.ours else None
    reference = read_svg(args.reference) if args.reference else None
    category, metrics = compare(ours, reference)
    print(json.dumps({"path": args.fixture, "category": category, "metrics": metrics}))
    return 0


def nonnegative_integer(value: object) -> bool:
    return type(value) is int and value >= 0


def validate_metrics(category: str, metrics: dict) -> None:
    if category == "puml-only":
        if not nonnegative_integer(metrics.get("our_elem_count")):
            raise ValueError("missing PUML element count")
    elif category == "jar-only":
        if not nonnegative_integer(metrics.get("ref_elem_count")):
            raise ValueError("missing PlantUML element count")
    elif category in {"match", "drift"}:
        elements = metrics["elem_count"]
        viewbox = metrics["viewbox"]
        counts = [elements["ours"], elements["ref"]]
        if not all(map(nonnegative_integer, counts)):
            raise ValueError("invalid SVG element counts")
        boxes = [tuple(map(Decimal, viewbox[key].split())) for key in ("ours", "ref")]
        if any(len(box) != 2 or any(not d.is_finite() or d < 0 for d in box) for box in boxes):
            raise ValueError("invalid SVG viewBox metrics")
        expected = [percent_drift(*counts), *(percent_drift(a, b) for a, b in zip(*boxes))]
        actual = [elements["drift_pct"], viewbox["w_drift_pct"], viewbox["h_drift_pct"]]
        matches = [metrics["text_set"]["match"], metrics["color_set"]["match"]]
        if not all(map(nonnegative_integer, actual)) or actual != expected:
            raise ValueError("inconsistent SVG drift")
        if any(type(match) is not bool for match in matches):
            raise ValueError("invalid SVG set comparison")
        expected_match = max(expected) <= 10 and all(matches)
        if (category == "match") != expected_match:
            raise ValueError("fixture category disagrees with its SVG metrics")


def fixture_counts(fixtures: list, expected_paths: set[str]) -> dict:
    if not isinstance(fixtures, list) or not expected_paths or len(fixtures) != len(expected_paths):
        raise ValueError("oracle report does not cover the complete nonempty fixture corpus")
    counts: Counter = Counter()
    paths = set()
    for fixture in fixtures:
        if not isinstance(fixture, dict):
            raise ValueError("invalid result for oracle fixture")
        path, category, metrics = fixture.get("path"), fixture.get("category"), fixture.get("metrics")
        if not isinstance(path, str) or path not in expected_paths or path in paths:
            raise ValueError(f"unexpected or duplicate oracle fixture: {path!r}")
        if category not in VALID_CATEGORIES or not isinstance(metrics, dict):
            raise ValueError(f"missing category or metrics for {path}")
        try:
            validate_metrics(category, metrics)
        except (AttributeError, KeyError, TypeError, ValueError, InvalidOperation) as exc:
            raise ValueError(f"{path}: invalid fixture metrics: {exc}") from exc
        paths.add(path)
        counts[category] += 1
    return {
        "total": len(fixtures),
        **{category.replace("-", "_"): counts[category] for category in sorted(VALID_CATEGORIES)},
    }


def match_percentage(summary: dict) -> int:
    return summary["match"] * 100 // summary["total"]


def oracle_status(report: dict) -> int:
    if report.get("promoted_gate", {}).get("status") == "fail":
        return 3
    percentage = match_percentage(report["summary"])
    if percentage < 50:
        return 2
    return 0 if percentage >= 80 else 1


def promoted_result(report: dict, path: Path, root: Path, require_blocking: bool) -> dict:
    manifest = read_json(path)
    errors = validate_manifest(manifest, root)
    if errors:
        raise ValueError(f"invalid promoted fixture manifest: {errors}")
    gate = evaluate(report, manifest)
    if gate["total"] <= 0:
        raise ValueError("configured oracle requires nonempty promoted fixture checks")
    if require_blocking and gate["blocking_total"] <= 0:
        raise ValueError("configured CI requires nonempty blocking fixture checks")
    return gate


def write_atomic(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent, delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(content)
            stream.close()
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)


def finish(args: argparse.Namespace) -> int:
    root = args.repo_root.resolve()
    paths = {
        report_path(Path(os.fsdecode(path)), root)
        for path in args.fixture_list.read_bytes().split(b"\0") if path
    }
    with args.results.open(encoding="utf-8") as stream:
        fixtures = [json.loads(line) for line in stream]
    summary = fixture_counts(fixtures, paths)
    report = {
        "schema_version": "1.0",
        "timestamp": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "jar_version": args.jar_version,
        "summary": summary,
        "fixtures": fixtures,
    }
    if args.manifest:
        report["promoted_gate"] = promoted_result(report, Path(args.manifest), root, require_blocking=False)
    result = json.dumps(report, separators=(",", ":")) + "\n"
    write_atomic(args.report, result)
    sys.stdout.write(result)
    print(
        f"[oracle] report written to {args.report}; total={summary['total']}, "
        f"match={summary['match']} ({match_percentage(summary)}%), status={oracle_status(report)}",
        file=sys.stderr,
    )
    return oracle_status(report)


def validate_ci(args: argparse.Namespace) -> int:
    if args.exit_code not in (0, 1, 2, 3):
        raise ValueError(f"oracle execution errored with exit {args.exit_code}")
    report = read_json(args.report)
    if report.get("schema_version") != "1.0" or report.get("skipped", False) is not False:
        raise ValueError("configured oracle requires a completed schema 1.0 report")
    report_time = datetime.strptime(report["timestamp"], "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    started_at = datetime.strptime(args.started_at, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    if not started_at <= report_time <= datetime.now(timezone.utc):
        raise ValueError("oracle report timestamp is outside the current run")
    version = report.get("jar_version")
    if not isinstance(version, str) or "\n" in version or "\r" in version or not re.match(
        rf"PlantUML version {re.escape(args.jar_version)}(?:\s|$)", version
    ):
        raise ValueError(f"oracle report has the wrong PlantUML version: {version!r}")

    root = args.repo_root.resolve()
    paths = {report_path(path, root) for path in discover([root / "tests/fixtures", root / "docs/examples"])}
    summary = fixture_counts(report.get("fixtures"), paths)
    actual_summary = report.get("summary")
    if not isinstance(actual_summary, dict) or summary != actual_summary or not all(
        map(nonnegative_integer, actual_summary.values())
    ):
        raise ValueError("oracle summary disagrees with the complete fixture results")

    gate = promoted_result(report, args.manifest, root, require_blocking=True)
    if report.get("promoted_gate") != gate:
        raise ValueError("oracle report is missing its complete promoted fixture checks or results disagree")
    expected_status = oracle_status(report)
    if args.exit_code != expected_status:
        raise ValueError(f"oracle exit {args.exit_code} disagrees with validated report status {expected_status}")

    values = {
        "report_valid": "true",
        "exit_code": args.exit_code,
        "match_pct": match_percentage(summary),
        "jar_version": version,
        **summary,
    }
    if args.github_output:
        with args.github_output.open("a", encoding="utf-8") as stream:
            stream.writelines(f"{key}={value}\n" for key, value in values.items())
    print(f"[oracle] verified complete report with {summary['total']} fixtures and {gate['total']} promoted checks")
    if expected_status == 1:
        print("[oracle] WARN: match percentage is 50–79%")
    elif expected_status == 2:
        print("[oracle] HARD FAIL: match percentage is below 50%", file=sys.stderr)
    elif expected_status == 3:
        print("[oracle] HARD FAIL: promoted oracle fixture gate failed", file=sys.stderr)
    return 0 if expected_status == 1 else expected_status


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    listing = commands.add_parser("discover")
    listing.add_argument("directories", type=Path, nargs="+")
    fixture = commands.add_parser("fixture")
    fixture.add_argument("--fixture", required=True)
    fixture.add_argument("--ours", type=Path)
    fixture.add_argument("--reference", type=Path)
    final = commands.add_parser("finish")
    final.add_argument("--repo-root", type=Path, required=True)
    final.add_argument("--fixture-list", type=Path, required=True)
    final.add_argument("--results", type=Path, required=True)
    final.add_argument("--report", type=Path, required=True)
    final.add_argument("--manifest", required=True)
    final.add_argument("--jar-version", required=True)
    validation = commands.add_parser("validate-ci")
    validation.add_argument("--repo-root", type=Path, required=True)
    validation.add_argument("--report", type=Path, required=True)
    validation.add_argument("--manifest", type=Path, required=True)
    validation.add_argument("--jar-version", required=True)
    validation.add_argument("--started-at", required=True)
    validation.add_argument("--exit-code", type=int, required=True)
    validation.add_argument("--github-output", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "discover":
            for path in discover(args.directories):
                sys.stdout.buffer.write(os.fsencode(path) + b"\0")
            return 0
        if args.command == "fixture":
            return fixture_report(args)
        if args.command == "finish":
            return finish(args)
        return validate_ci(args)
    except (OSError, KeyError, TypeError, ValueError, InvalidOperation) as exc:
        print(f"[oracle] ERROR: {exc}", file=sys.stderr)
        return TECHNICAL_ERROR


if __name__ == "__main__":
    sys.exit(main())
