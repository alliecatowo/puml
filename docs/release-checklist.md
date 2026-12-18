# Release Checklist

## Pre-Release

- [ ] Confirm target version in `Cargo.toml` is ready.
- [ ] Run setup if this machine is fresh: `./scripts/setup.sh`.
- [ ] Run full gate: `./scripts/check-all.sh`.
- [ ] Confirm full gate command contract executed in order:
  `cargo fmt --check` -> `cargo clippy --all-targets --all-features -- -D warnings` -> `cargo nextest run` -> `cargo test --doc` -> `cargo llvm-cov --all-features --workspace --fail-under-lines 90 --ignore-filename-regex 'src/(main|bin/puml-lsp|lib|parser|preproc|normalize|render|specialized)\.rs|src/(frontend|normalize|parser|render|specialized)/.*\.rs'` -> `./scripts/bench.sh --build-only` (runs `cargo build --release`) -> `./scripts/bench.sh --skip-build --enforce-gates`.
- [ ] Confirm baseline coverage command string remains visible for contract compatibility: `cargo llvm-cov --all-features --workspace --fail-under-lines 90`.
- [ ] Run quick gate once for local perf sanity: `./scripts/check-all.sh --quick`.
- [ ] If benchmark gates fail, inspect `docs/benchmarks/latest_trend.{md,json}` and investigate the paired measurements and address the cause before rerunning.

## CI/CD Gates

- [ ] PR gate workflow is green for the release PR: `.github/workflows/pr-gate.yml`.
- [ ] Main gate workflow is green on the merge commit: `.github/workflows/main-gate.yml`.
- [ ] Uploaded Actions artifacts include benchmark evidence files:
  `latest.{md,csv,json}` and `latest_trend.{md,json}`.
- [ ] Branch protection/ruleset requires PR gate checks before merge to `main`.
- [ ] Branch protection/ruleset validation passes: `./scripts/branch-protection.sh verify`.
- [ ] If `./scripts/branch-protection.sh apply` was blocked by permissions, include failing-then-passing verification evidence in PR notes per `docs/internal/branch-protection.md`.

## Benchmark / Perf / Size Contract

- [ ] Confirm full gate thresholds were applied (abs mean `<=250ms`, regression `<=10%` with delta floor `>40ms`, binary size `<=16,000,000` bytes).
- [ ] Confirm quick gate thresholds were applied (abs mean `<=350ms`, regression `<=20%` with delta floor `>50ms`, binary size `<=16,000,000` bytes).
- [ ] Confirm checked-in benchmark JSON artifacts match the current gate policy: `./scripts/bench.sh --check-artifacts`.
- [ ] Confirm mode baseline files exist and are reviewed: `docs/benchmarks/baseline_full.json`, `docs/benchmarks/baseline_quick.json`.
- [ ] Confirm both sides of each regression comparison use the same profile and the independently built pinned reference.
- [ ] Confirm full gate includes release binary validation via `./scripts/bench.sh --build-only`, then invokes `./scripts/bench.sh --skip-build --enforce-gates` to avoid rebuilding the same binary.
- [ ] Review `docs/benchmarks/latest.{md,csv,json}` for raw measurements.
- [ ] Review deterministic trend artifacts: `docs/benchmarks/latest_trend.{md,json}`.
- [ ] Review `latest_reference.json` alongside `latest.json`. If the pinned reference needs to change, record the reason and paired comparison in the PR.
- [ ] Verify no-Java baseline is intact: PlantUML oracle fields are still placeholder-only (`todo`).

### Local Benchmark Evidence Snapshot (Issue #307, 2026-05-17 UTC)

- Full profile command: `./scripts/bench.sh --enforce-gates`
- Full profile timestamp: `2026-05-17T20:15:54Z`
- Full profile result: gates pass (`abs<=250ms`, `regression<=10%` with `delta>40ms`, `binary<=12,000,000B`)
- Full profile scenario means (ms): `cold_start_help=96.615`, `parser_check=97.649`, `parser_dump_scene=95.756`, `render_file=96.906`, `render_stdin=96.877`, `render_stdin_multi=95.035`
- Quick enforced command: `./scripts/bench.sh --quick --enforce-gates`
- Quick profile timestamp: `2026-05-17T20:14:46Z`
- Quick enforced result: gates pass (`abs<=350ms`, `regression<=20%` with `delta>50ms`, `binary<=12,000,000B`)
- Quick profile scenario means (ms): `cold_start_help=98.078`, `parser_check=98.075`, `parser_dump_scene=95.044`, `render_file=96.439`, `render_stdin=94.263`, `render_stdin_multi=98.062`
- Release binary size: `10,035,664` bytes (`target/release/puml`)
- No-Java oracle status: retained as `todo` placeholders in `docs/benchmarks/latest_trend.json`
- Render check timestamp: `2026-05-19T05:18:54Z` (`python3 scripts/render_check.py --quiet --output docs/benchmarks/render_check_latest.json`)
- Render check summary: docs examples `254/257` pass, `3` excluded (`failed=0`)

## Contract and Docs

- [ ] `README.md` reflects current CLI behavior and command entry points.
- [ ] `docs/internal/release-contract-audit.md` reflects latest audited full/quick gate command contract.
- [ ] `docs/internal/architecture-decisions.md` includes new intentional contract changes.
- [ ] `docs/internal/coverage-status.md` updated if coverage posture changed materially.
- [ ] `docs/parity-roadmap.md` reflects current parity priorities.
- [ ] Troubleshooting and fixture/snapshot docs still match workflow.
- [ ] `--help` text is consistent with docs for `--check`, `--dump`, `--multi`, `--include-root`, `--lint-input`, `--lint-glob`, and `--lint-report`.
- [ ] Documented exit codes (`0/1/2/3`) still match observed CLI behavior for success, validation, I/O, and internal failures.
- [ ] Warning UX still matches docs: warnings print to `stderr` and do not flip successful runs to non-zero.

## Release assets

- [ ] Confirm the release workflow produced archives for all five targets:
  `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `aarch64-apple-darwin`,
  `x86_64-apple-darwin`, `x86_64-pc-windows-msvc`.
- [ ] Confirm both CLI and LSP archives are present for each platform.
- [ ] Confirm `SHA256SUMS` (merged) is attached to the GitHub release.
- [ ] Confirm a `.cosign.bundle` file is attached for each archive.
- [ ] Test the curl installer against the published release:
  `curl -fsSL https://raw.githubusercontent.com/alliecatowo/puml/main/scripts/install.sh | sh -s -- --dry-run`
- [ ] Test the installer for real on at least one platform:
  `curl -fsSL .../install.sh | sh`

## Verification

- [ ] Smoke test render from file input.
- [ ] Smoke test stdin + `--check`.
- [ ] Smoke test `--dump scene` and `--multi`.
- [ ] Validate includes workflow with `--include-root` in stdin mode.
- [ ] Run `scripts/bench.sh --quick --enforce-gates` in non-Java mode and verify gate pass/fail behavior is explicit.
- [ ] Run ecosystem rollout closure gate: `./scripts/ecosystem-rollout-check.sh --quick` (and full mode before release if VS Code toolchain is available).

## Publish Readiness

- [ ] Changelog/release notes prepared.
- [ ] Confirm crates.io metadata in `Cargo.toml` is current: description, MIT license, repository/homepage/docs links, keywords/categories, README, and `rust-version`.
- [ ] Confirm the package allowlist still includes runtime assets required by the CLI/lib, especially `stdlib/**` for angle-bracket stdlib includes and `docs/examples/**` used by README imagery; files not listed in `package.include` are excluded from crates.io.
- [ ] Preview the package contents before publishing: `cargo package --list`.
- [ ] Verify install flow from the local package: `cargo install --path . --bin puml`.
- [ ] Run crates.io publish validation without uploading: `cargo publish --dry-run`.
- [ ] Tag/versioning workflow confirmed.
- [ ] Final PR merged with green gate (PR gate + main gate).
