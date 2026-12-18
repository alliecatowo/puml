# Release Contract Audit

Audit issue: `#30`  
Audit date: `2026-05-15` (America/Los_Angeles)

## Current gate contract

The [ordered command fixture](../../tests/fixtures/contract/release_gate_full_commands.txt)
tracks the commands in `scripts/check-all.sh`. The full gate runs formatting, strict
Clippy, nextest, doc tests and scoped line coverage at 90% before it builds the
release CLI. The [release checklist](../release-checklist.md) covers the remaining checks.

1. `./scripts/bench.sh --build-only` performs the locked release build and records the
   binary digest, checkout revision, compiler and release settings.
2. `./scripts/bench.sh --skip-build --enforce-gates` verifies that record and builds
   the pinned reference in a separate directory. Both binaries run the same six
   scenarios with the same fixtures, warmups and measurement backend.
3. Both measurements must validate. The [benchmark policy](../benchmarks/README.md#gate-profiles)
   specifies the binary and absolute limits and both parts of the regression test.

Quick mode skips coverage and the separate full release check. It still builds the
two releases needed for the quick comparison. Historical baselines remain available
for reports and require explicit review before any update.

`tests/release_contract_audit.rs` checks command order and documentation.
`tests/bench_gate_audit.rs` runs the Python contracts for scenario validation,
comparable builds, original limits, failure handling and Bash argument forwarding.

## Epic #30 Closure Evidence

- `./scripts/check-all.sh` passed end-to-end at the gate in effect for this
  historical audit (fmt, clippy, tests, scoped coverage gate, release build,
  full benchmark gates).
- `./scripts/check-all.sh --quick` passed end-to-end (fmt, clippy, tests, quick benchmark gates).
- `./scripts/harness-check.sh` passed (agent-pack contracts, MCP smoke checks, render check).
- `tests/svg_bounds_audit.rs` now enforces docs-example render closure with `summary.failed == 0`.
- `scripts/render_check.py` canonicalizes trailing SVG newlines before equality checks, removing false drift from stdin-vs-artifact newline differences.
