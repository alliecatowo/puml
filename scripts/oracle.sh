#!/usr/bin/env bash
# oracle.sh — Differential SVG conformance suite against the Java PlantUML reference JAR.
#
# Usage:
#   ./scripts/oracle.sh [--corpus-dir <dir>] [--examples-dir <dir>] [--report-file <path>]
#                     [--promoted-fixtures <path>] [--require-jar]
#
# Environment:
#   PUML_ORACLE_JAR          Absolute path to plantuml.jar.
#                            If unset or empty, exits 0 with a skip-sentinel JSON (CI-safe)
#                            unless --require-jar or PUML_ORACLE_REQUIRE_JAR=1 is set.
#   PUML_ORACLE_REQUIRE_JAR  Set to 1 to fail closed (exit 4) when PUML_ORACLE_JAR is unset.
#   PUML_ORACLE_JAVA         Path to java binary (falls back to "java" on PATH).
#
# Output (stdout): newline-terminated JSON object (sentinel or full report).
# Report written to: docs/benchmarks/oracle_report.json unless --report-file is set.
#
# Metrics per fixture (when both sides render):
#   elem_count  — count of <rect>, <text>, <line>, <polygon>, <circle>, <path> tags
#   viewbox     — "W H" extracted from viewBox attribute
#   text_set    — unique nonblank labels, including nested SVG text
#   color_set   — sorted unique fill/stroke hex codes (#[0-9a-fA-F]{3,8})
#
# Categorization (per fixture):
#   match      — all metrics within 10% of each other (or identical text/color sets)
#   drift      — any metric deviates >10%
#   puml-only  — our renderer produces SVG; JAR fails or produces nothing
#   jar-only   — JAR produces SVG; our renderer fails
#   both-fail  — both sides fail to produce SVG
#
# Exit codes:
#   0  — PUML_ORACLE_JAR unset (standalone skip without --require-jar) OR match% >= 80%
#   1  — 50% <= match% < 80%
#   2  — match% < 50%
#   3  — promoted oracle fixture gate failed
#   4  — configured oracle execution, missing required JAR, or report error

set -Eeuo pipefail
trap 'echo "[oracle] ERROR: oracle execution failed" >&2; exit 4' ERR

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd -P)"
JAVA_BIN="${PUML_ORACLE_JAVA:-java}"

CORPUS_DIR="${ROOT_DIR}/tests/fixtures"
EXAMPLES_DIR="${ROOT_DIR}/docs/examples"
REPORT_FILE="${ROOT_DIR}/docs/benchmarks/oracle_report.json"
PROMOTED_FIXTURES="${ROOT_DIR}/tests/oracle_promoted_fixtures.json"
BINARY="${ROOT_DIR}/target/release/puml"
REPORT_GATE="${SCRIPT_DIR}/oracle_report_gate.py"
REQUIRE_JAR=0
if [[ "${PUML_ORACLE_REQUIRE_JAR:-0}" == "1" ]]; then
  REQUIRE_JAR=1
fi

# ---------------------------------------------------------------------------
# Parse flags
# ---------------------------------------------------------------------------
while [[ $# -gt 0 ]]; do
  case "$1" in
    --corpus-dir|--examples-dir|--report-file|--promoted-fixtures)
      if [[ $# -lt 2 ]]; then
        echo "[oracle] ERROR: missing value for $1" >&2
        exit 4
      fi
      ;;
  esac
  case "$1" in
    --corpus-dir)
      CORPUS_DIR="$2"
      shift 2
      ;;
    --corpus-dir=*)
      CORPUS_DIR="${1#*=}"
      shift
      ;;
    --examples-dir)
      EXAMPLES_DIR="$2"
      shift 2
      ;;
    --examples-dir=*)
      EXAMPLES_DIR="${1#*=}"
      shift
      ;;
    --report-file)
      REPORT_FILE="$2"
      shift 2
      ;;
    --report-file=*)
      REPORT_FILE="${1#*=}"
      shift
      ;;
    --promoted-fixtures)
      PROMOTED_FIXTURES="$2"
      shift 2
      ;;
    --promoted-fixtures=*)
      PROMOTED_FIXTURES="${1#*=}"
      shift
      ;;
    --require-jar)
      REQUIRE_JAR=1
      shift
      ;;
    -h|--help)
      grep '^#' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "[oracle] ERROR: unknown flag: $1" >&2
      exit 4
      ;;
  esac
done

# ---------------------------------------------------------------------------
# Skip sentinel: PUML_ORACLE_JAR not set
# ---------------------------------------------------------------------------
if [[ -z "${PUML_ORACLE_JAR:-}" ]]; then
  if [[ "${REQUIRE_JAR}" == "1" ]]; then
    echo "[oracle] ERROR: parity comparison explicitly requested (--require-jar), but PUML_ORACLE_JAR is not set" >&2
    exit 4
  fi
  SENTINEL='{"schema_version":"1.0","skipped":true,"status":"skipped","verified":false,"fixture_count":0,"reason":"PUML_ORACLE_JAR not set","comparison_only":true,"runtime_dependency":false,"build_dependency":false,"java_attempted":false}'
  printf '%s\n' "${SENTINEL}"
  mkdir -p "$(dirname "${REPORT_FILE}")"
  printf '%s\n' "${SENTINEL}" > "${REPORT_FILE}"
  exit 0
fi

JAR="${PUML_ORACLE_JAR}"
if [[ ! -f "${JAR}" || ! -r "${JAR}" ]]; then
  echo "[oracle] ERROR: configured JAR is unavailable: ${JAR}" >&2
  exit 4
fi
if ! command -v "${JAVA_BIN}" >/dev/null 2>&1; then
  echo "[oracle] ERROR: configured Java binary is unavailable: ${JAVA_BIN}" >&2
  exit 4
fi
JAR_ABS="$(CDPATH="" cd "$(dirname "${JAR}")" && pwd -P)/$(basename "${JAR}")"

TMPDIR_WORK="$(mktemp -d)"
trap 'rm -rf "${TMPDIR_WORK}"' EXIT

FIXTURE_LIST="${TMPDIR_WORK}/fixtures"
RESULTS="${TMPDIR_WORK}/results.jsonl"
python3 -E -B "${REPORT_GATE}" discover "${CORPUS_DIR}" "${EXAMPLES_DIR}" > "${FIXTURE_LIST}"
: > "${RESULTS}"

if [[ ! -x "${BINARY}" ]]; then
  echo "[oracle] building release binary…" >&2
  cargo build --release --quiet --manifest-path "${ROOT_DIR}/Cargo.toml" >&2
fi
if [[ ! -x "${BINARY}" ]]; then
  echo "[oracle] ERROR: release binary is unavailable: ${BINARY}" >&2
  exit 4
fi
if ! VERSION_OUTPUT="$("${JAVA_BIN}" -jar "${JAR_ABS}" -version 2>&1)"; then
  printf '[oracle] ERROR: PlantUML version check failed: %s\n' "${VERSION_OUTPUT}" >&2
  exit 4
fi
JAR_VERSION=""
while IFS= read -r line; do
  if [[ "${line}" == "PlantUML version "* ]]; then
    JAR_VERSION="${line%$'\r'}"
    break
  fi
done <<< "${VERSION_OUTPUT}"
if [[ -z "${JAR_VERSION}" ]]; then
  echo "[oracle] ERROR: PlantUML version check returned no version" >&2
  exit 4
fi

# Give every fixture distinct output paths so neither renderer can reuse
# output or auxiliary pages from an earlier fixture.
FIXTURE_NUMBER=0
while IFS= read -r -d '' F; do
  REL="${F#"${ROOT_DIR}/"}"
  FIXTURE_NUMBER=$(( FIXTURE_NUMBER + 1 ))
  REF_SVG="${TMPDIR_WORK}/reference-${FIXTURE_NUMBER}.svg"
  OUR_SVG="${TMPDIR_WORK}/ours-${FIXTURE_NUMBER}.svg"
  ENTRY_ARGS=(--fixture "${REL}")
  if "${JAVA_BIN}" -jar "${JAR_ABS}" -tsvg -pipe < "${F}" > "${REF_SVG}" 2>/dev/null \
      && [[ -s "${REF_SVG}" ]]; then
    ENTRY_ARGS+=(--reference "${REF_SVG}")
  fi
  if "${BINARY}" "${F}" --output "${OUR_SVG}" 2>/dev/null && [[ -s "${OUR_SVG}" ]]; then
    ENTRY_ARGS+=(--ours "${OUR_SVG}")
  elif "${BINARY}" - < "${F}" > "${OUR_SVG}" 2>/dev/null && [[ -s "${OUR_SVG}" ]]; then
    ENTRY_ARGS+=(--ours "${OUR_SVG}")
  fi
  python3 -E -B "${REPORT_GATE}" fixture "${ENTRY_ARGS[@]}" >> "${RESULTS}"
done < "${FIXTURE_LIST}"

# Exit codes 1–3 are conformance outcomes only after a complete report is saved.
if python3 -E -B "${REPORT_GATE}" finish \
    --repo-root "${ROOT_DIR}" --fixture-list "${FIXTURE_LIST}" --results "${RESULTS}" \
    --report "${REPORT_FILE}" --manifest "${PROMOTED_FIXTURES}" --jar-version "${JAR_VERSION}"; then
  exit 0
else
  exit "$?"
fi
