// oracle_smoke.rs — Deterministic sentinel tests + env-gated JAR integration test.

use std::path::PathBuf;
use std::process::Command;

fn oracle_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/oracle.sh")
}

fn differential_oracle_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/differential_oracle_smoke.py")
}

fn oracle_report_summary_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/oracle_report_summary.py")
}

fn oracle_promoted_gate_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/oracle_promoted_gate.py")
}

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn ensure_target_dir() {
    std::fs::create_dir_all(repo_path("target")).expect("target dir should be creatable");
}

// ---------------------------------------------------------------------------
// oracle_skip_sentinel
// ---------------------------------------------------------------------------

/// When `PUML_ORACLE_JAR` is not set the script must exit 0 and emit a JSON
/// object with `"skipped": true` and a `"reason"` that mentions `PUML_ORACLE_JAR`.
/// This test is always deterministic regardless of environment.
#[test]
fn oracle_skip_sentinel() {
    let output = Command::new("bash")
        .arg(oracle_script())
        .arg("--report-file")
        .arg(repo_path("target/oracle_skip_sentinel_report.json"))
        .env_remove("PUML_ORACLE_JAR")
        .env_remove("PUML_ORACLE_REQUIRE_JAR")
        .output()
        .expect("failed to invoke oracle.sh");

    assert!(
        output.status.success(),
        "oracle.sh should exit 0 when PUML_ORACLE_JAR is unset; status: {}",
        output.status
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stdout = stdout.trim();

    // Must be valid JSON.
    let v: serde_json::Value =
        serde_json::from_str(stdout).expect("oracle.sh output must be valid JSON");

    assert_eq!(
        v["skipped"].as_bool(),
        Some(true),
        "expected skipped=true, got: {stdout}"
    );

    let reason = v["reason"].as_str().unwrap_or("");
    assert!(
        reason.contains("PUML_ORACLE_JAR"),
        "reason should mention PUML_ORACLE_JAR, got: {reason}"
    );

    assert_eq!(
        v["comparison_only"].as_bool(),
        Some(true),
        "oracle sentinel must identify comparison-only tooling"
    );
    assert_eq!(
        v["runtime_dependency"].as_bool(),
        Some(false),
        "oracle sentinel must not describe a runtime dependency"
    );
    assert_eq!(
        v["build_dependency"].as_bool(),
        Some(false),
        "oracle sentinel must not describe a build dependency"
    );
    assert_eq!(
        v["java_attempted"].as_bool(),
        Some(false),
        "PUML_ORACLE_JAR-unset sentinel must not attempt java"
    );
    assert_eq!(
        v["status"].as_str(),
        Some("skipped"),
        "oracle skip sentinel must expose status=\"skipped\""
    );
    assert_eq!(
        v["verified"].as_bool(),
        Some(false),
        "oracle skip sentinel must mark verified=false"
    );
    assert_eq!(
        v["fixture_count"].as_u64(),
        Some(0),
        "oracle skip sentinel must record fixture_count=0"
    );
}

#[test]
fn oracle_explicit_require_jar_fails_without_verifying_empty_corpus() {
    ensure_target_dir();
    let report_file = repo_path("target/oracle_require_jar_untouched_report.json");
    let github_output = repo_path("target/oracle_require_jar_github_output.txt");
    let sentinel_bytes = "{\"sentinel\":\"must-not-be-clobbered\"}\n";
    std::fs::write(&report_file, sentinel_bytes).expect("seed report should be writable");
    let _ = std::fs::remove_file(&github_output);

    let cases: &[(&str, &[&str], Option<&str>, Option<&str>)] = &[
        (
            "--require-jar with unset jar",
            &["--require-jar"],
            None,
            None,
        ),
        (
            "--require-jar with empty jar",
            &["--require-jar"],
            Some(""),
            None,
        ),
        (
            "PUML_ORACLE_REQUIRE_JAR=1 with unset jar",
            &[],
            None,
            Some("1"),
        ),
    ];

    for (label, extra_args, jar_env, require_env) in cases {
        let mut cmd = Command::new("bash");
        cmd.arg(oracle_script())
            .args(*extra_args)
            .arg("--report-file")
            .arg(&report_file)
            .env_remove("PUML_ORACLE_JAR")
            .env_remove("PUML_ORACLE_REQUIRE_JAR");
        if let Some(jar) = jar_env {
            cmd.env("PUML_ORACLE_JAR", jar);
        }
        if let Some(req) = require_env {
            cmd.env("PUML_ORACLE_REQUIRE_JAR", req);
        }
        let output = cmd.output().expect("failed to invoke oracle.sh");

        assert_eq!(
            output.status.code(),
            Some(4),
            "{label}: expected exit 4 (unavailable JAR), got {:?}",
            output.status.code()
        );
        assert!(
            output.stdout.is_empty(),
            "{label}: expected empty stdout, got: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("PUML_ORACLE_JAR") && stderr.contains("--require-jar"),
            "{label}: stderr should explain missing PUML_ORACLE_JAR for --require-jar, got: {stderr}"
        );
        let after = std::fs::read_to_string(&report_file)
            .expect("existing report file must remain readable");
        assert_eq!(
            after, sentinel_bytes,
            "{label}: --require-jar failure must not write or clobber --report-file"
        );
    }

    let validate = Command::new("python3")
        .args(["-E", "-B"])
        .arg(repo_path("scripts/oracle_report_gate.py"))
        .args([
            "validate-ci",
            "--repo-root",
            env!("CARGO_MANIFEST_DIR"),
            "--report",
        ])
        .arg(&report_file)
        .arg("--manifest")
        .arg(repo_path("tests/oracle_promoted_fixtures.json"))
        .args([
            "--jar-version",
            "1.2026.3",
            "--started-at",
            "2026-01-01T00:00:00Z",
            "--exit-code",
            "4",
            "--github-output",
        ])
        .arg(&github_output)
        .output()
        .expect("failed to invoke oracle_report_gate.py validate-ci");

    assert_eq!(
        validate.status.code(),
        Some(4),
        "validate-ci must reject exit 4 runner/JAR errors"
    );
    assert!(
        !github_output.exists(),
        "validate-ci must not publish report_valid outputs on exit 4"
    );
}

#[test]
fn full_oracle_report_contracts_without_java() {
    let output = Command::new("python3")
        .args(["-E", "-B"])
        .arg(repo_path("tests/oracle_report_contracts.py"))
        .output()
        .expect("failed to run the oracle report contracts");
    assert!(
        output.status.success(),
        "oracle report contracts failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// ---------------------------------------------------------------------------
// oracle_report_schema_is_stable
// ---------------------------------------------------------------------------

/// When `PUML_ORACLE_JAR` is set and valid, the report JSON must contain all
/// required top-level fields matching schema_version "1.0".
///
/// Gated with `#[ignore]` — run with:
///   PUML_ORACLE_JAR=/path/to/plantuml.jar cargo test -- --ignored oracle_report_schema_is_stable
#[test]
#[ignore]
fn oracle_report_schema_is_stable() {
    let jar = match std::env::var("PUML_ORACLE_JAR") {
        Ok(v) if !v.is_empty() => v,
        _ => {
            panic!(
                "oracle_report_schema_is_stable was explicitly requested (--ignored), \
                 but PUML_ORACLE_JAR is unset or empty; set PUML_ORACLE_JAR=/path/to/plantuml.jar \
                 to run Java parity verification"
            );
        }
    };

    let fixtures_dir = repo_path("tests/fixtures");
    let report_file = repo_path("target/oracle_report_schema_test.json");

    let output = Command::new("bash")
        .arg(oracle_script())
        .arg("--require-jar")
        .arg("--corpus-dir")
        .arg(&fixtures_dir)
        .arg("--report-file")
        .arg(&report_file)
        .env("PUML_ORACLE_JAR", &jar)
        .output()
        .expect("failed to invoke oracle.sh with JAR");

    // Exit 4 is an unavailable JAR/runner error (distinct from conformance outcomes 0..=3).
    let code = output.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(
        code, 4,
        "oracle.sh failed with unavailable JAR/runner error (exit 4), not a conformance outcome; stderr: {stderr}"
    );
    assert!(
        matches!(code, 0..=3),
        "oracle.sh must exit 0, 1, 2, or 3 for a completed conformance run (got {code}); stderr: {stderr}"
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
        panic!("oracle.sh output must be valid JSON; err={e}; stdout={stdout}")
    });

    assert_ne!(
        v["skipped"].as_bool(),
        Some(true),
        "explicit JAR parity run must not emit a skip sentinel"
    );

    // schema_version must be "1.0"
    assert_eq!(
        v["schema_version"].as_str(),
        Some("1.0"),
        "report must have schema_version=\"1.0\""
    );

    // timestamp must be present and look like an ISO-8601 UTC string
    let timestamp = v["timestamp"].as_str().unwrap_or("");
    assert!(
        timestamp.contains('T') && timestamp.ends_with('Z'),
        "timestamp should be ISO-8601 UTC, got: {timestamp}"
    );

    // jar_version must be present
    assert!(
        v["jar_version"].is_string(),
        "report must have string 'jar_version'"
    );

    // summary must contain all expected fields and cover a positive fixture corpus
    let summary = &v["summary"];
    for field in &[
        "total",
        "match",
        "drift",
        "puml_only",
        "jar_only",
        "both_fail",
    ] {
        assert!(
            summary[field].is_number(),
            "summary must have numeric '{field}'"
        );
    }
    assert!(
        summary["total"].as_u64().unwrap_or(0) > 0,
        "explicit JAR parity run must verify a positive fixture corpus (summary.total > 0)"
    );

    // promoted_gate must be an object
    assert!(
        v["promoted_gate"].is_object(),
        "report must have 'promoted_gate' object"
    );

    // fixtures must be an array
    assert!(
        v["fixtures"].is_array(),
        "report must have 'fixtures' array"
    );

    // Each fixture entry must have path, category, and metrics
    if let Some(entries) = v["fixtures"].as_array() {
        for entry in entries {
            let path = entry["path"].as_str().unwrap_or("");
            assert!(!path.is_empty(), "fixture entry must have non-empty 'path'");

            let category = entry["category"].as_str().unwrap_or("");
            assert!(
                matches!(
                    category,
                    "match" | "drift" | "puml-only" | "jar-only" | "both-fail"
                ),
                "fixture category must be one of the five valid values, got: {category} (path={path})"
            );

            assert!(
                entry["metrics"].is_object(),
                "fixture entry must have 'metrics' object (path={path})"
            );
        }
    }

    // The written report file must also be valid JSON and agree on total.
    if report_file.exists() {
        let written =
            std::fs::read_to_string(&report_file).expect("oracle report file must be readable");
        let vr: serde_json::Value =
            serde_json::from_str(written.trim()).expect("oracle report file must be valid JSON");
        assert_eq!(
            v["summary"]["total"], vr["summary"]["total"],
            "stdout and report file must agree on summary.total"
        );
    }

    // Soft-assert: exit code must be 0, 1, 2, or 3
    assert!(
        matches!(code, 0..=3),
        "oracle.sh must exit 0, 1, 2, or 3 (got {code}); stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn oracle_promoted_fixture_gate_blocks_unexpected_regressions() {
    ensure_target_dir();
    let report_file = repo_path("target/oracle_promoted_gate_report.json");
    let manifest_file = repo_path("target/oracle_promoted_gate_manifest.json");

    let report = serde_json::json!({
        "schema_version": "1.0",
        "timestamp": "2026-05-17T23:45:00Z",
        "jar_version": "PlantUML version 1.2024.7",
        "summary": {
            "total": 4,
            "match": 1,
            "drift": 1,
            "puml_only": 1,
            "jar_only": 1,
            "both_fail": 0
        },
        "fixtures": [
            {"path": "tests/fixtures/basic/hello.puml", "category": "match", "metrics": {}},
            {"path": "tests/fixtures/basic/regressed-drift.puml", "category": "drift", "metrics": {}},
            {"path": "tests/fixtures/basic/expected-drift.puml", "category": "drift", "metrics": {}},
            {"path": "tests/fixtures/basic/regressed-jar-only.puml", "category": "jar-only", "metrics": {}}
        ]
    });
    let manifest = serde_json::json!({
        "schema_version": "1.0",
        "name": "test promoted fixtures",
        "promoted_fixtures": [
            {"path": "tests/fixtures/basic/hello.puml"},
            {"path": "tests/fixtures/basic/regressed-drift.puml"},
            {"path": "tests/fixtures/basic/expected-drift.puml", "allowed_categories": ["match", "drift"]},
            {"path": "tests/fixtures/basic/regressed-jar-only.puml"}
        ]
    });
    std::fs::write(
        &report_file,
        serde_json::to_string_pretty(&report).expect("sample report should serialize"),
    )
    .expect("sample report should be writable");
    std::fs::write(
        &manifest_file,
        serde_json::to_string_pretty(&manifest).expect("sample manifest should serialize"),
    )
    .expect("sample manifest should be writable");

    let output = Command::new("python3")
        .arg(oracle_promoted_gate_script())
        .arg("--report")
        .arg(&report_file)
        .arg("--manifest")
        .arg(&manifest_file)
        .arg("--write")
        .output()
        .expect("failed to invoke oracle_promoted_gate.py");

    assert_eq!(
        output.status.code(),
        Some(3),
        "promoted gate should fail on unexpected drift and jar-only regressions"
    );

    let written = std::fs::read_to_string(&report_file)
        .expect("annotated promoted gate report should be readable");
    let annotated: serde_json::Value =
        serde_json::from_str(&written).expect("annotated promoted gate report should parse");
    let gate = &annotated["promoted_gate"];
    assert_eq!(gate["status"].as_str(), Some("fail"));
    assert_eq!(gate["total"].as_u64(), Some(4));
    assert_eq!(gate["passed"].as_u64(), Some(2));

    let violations = gate["violations"]
        .as_array()
        .expect("promoted gate should report violation rows");
    assert_eq!(violations.len(), 2);
    assert!(violations.iter().any(|violation| {
        violation["path"].as_str() == Some("tests/fixtures/basic/regressed-drift.puml")
            && violation["regression_kind"].as_str() == Some("drift")
    }));
    assert!(violations.iter().any(|violation| {
        violation["path"].as_str() == Some("tests/fixtures/basic/regressed-jar-only.puml")
            && violation["regression_kind"].as_str() == Some("jar-only")
    }));
}

#[test]
fn oracle_promoted_fixture_gate_blocks_missing_and_unknown_report_categories() {
    ensure_target_dir();
    let report_file = repo_path("target/oracle_promoted_gate_malformed_report.json");
    let manifest_file = repo_path("target/oracle_promoted_gate_malformed_manifest.json");

    let report = serde_json::json!({
        "schema_version": "1.0",
        "timestamp": "2026-05-25T00:00:00Z",
        "jar_version": "PlantUML version 1.2026.3",
        "summary": {
            "total": 1,
            "match": 0,
            "drift": 0,
            "puml_only": 0,
            "jar_only": 0,
            "both_fail": 0
        },
        "fixtures": [
            {"path": "tests/fixtures/basic/unknown-category.puml", "category": "weird", "metrics": {}}
        ]
    });
    let manifest = serde_json::json!({
        "schema_version": "1.0",
        "name": "malformed promoted fixtures",
        "promoted_fixtures": [
            {"path": "tests/fixtures/basic/unknown-category.puml"},
            {"path": "tests/fixtures/basic/missing-from-report.puml"}
        ]
    });

    std::fs::write(
        &report_file,
        serde_json::to_string_pretty(&report).expect("sample report should serialize"),
    )
    .expect("sample report should be writable");
    std::fs::write(
        &manifest_file,
        serde_json::to_string_pretty(&manifest).expect("sample manifest should serialize"),
    )
    .expect("sample manifest should be writable");

    let output = Command::new("python3")
        .arg(oracle_promoted_gate_script())
        .arg("--report")
        .arg(&report_file)
        .arg("--manifest")
        .arg(&manifest_file)
        .arg("--write")
        .output()
        .expect("failed to invoke oracle_promoted_gate.py");

    assert_eq!(
        output.status.code(),
        Some(3),
        "promoted gate should fail on unknown categories and missing rows"
    );

    let written = std::fs::read_to_string(&report_file)
        .expect("annotated promoted gate report should be readable");
    let annotated: serde_json::Value =
        serde_json::from_str(&written).expect("annotated promoted gate report should parse");
    let violations = annotated["promoted_gate"]["violations"]
        .as_array()
        .expect("promoted gate should report violation rows");

    assert!(violations.iter().any(|violation| {
        violation["path"].as_str() == Some("tests/fixtures/basic/unknown-category.puml")
            && violation["regression_kind"].as_str() == Some("unknown-category")
    }));
    assert!(violations.iter().any(|violation| {
        violation["path"].as_str() == Some("tests/fixtures/basic/missing-from-report.puml")
            && violation["regression_kind"].as_str() == Some("missing")
    }));
}

#[test]
fn oracle_promoted_fixture_gate_reports_non_blocking_matrix_debt() {
    ensure_target_dir();
    let report_file = repo_path("target/oracle_promoted_gate_report_only_report.json");
    let manifest_file = repo_path("target/oracle_promoted_gate_report_only_manifest.json");

    let report = serde_json::json!({
        "schema_version": "1.0",
        "timestamp": "2026-05-25T00:00:00Z",
        "jar_version": "PlantUML version 1.2026.3",
        "summary": {
            "total": 2,
            "match": 1,
            "drift": 1,
            "puml_only": 0,
            "jar_only": 0,
            "both_fail": 0
        },
        "fixtures": [
            {"path": "tests/fixtures/basic/hello.puml", "category": "match", "metrics": {}},
            {"path": "docs/examples/component/07_ports_lollipop_interfaces.puml", "category": "drift", "metrics": {}}
        ]
    });
    let manifest = serde_json::json!({
        "schema_version": "1.1",
        "name": "report-only visual matrix sample",
        "coverage_goals": ["visual report mode"],
        "promoted_fixtures": [
            {
                "path": "tests/fixtures/basic/hello.puml",
                "gate": "blocking",
                "allowed_categories": ["match"],
                "family": "sequence",
                "matrix_tags": ["oracle"],
                "evidence": {"visual_gate": "semantic-svg"}
            },
            {
                "path": "docs/examples/component/07_ports_lollipop_interfaces.puml",
                "gate": "report",
                "allowed_categories": ["match"],
                "family": "component",
                "matrix_tags": ["oracle", "visual-semantic"],
                "evidence": {"visual_gate": "typed-or-fallback-invariants"},
                "issue": 594,
                "reason": "known visual debt should be visible without blocking the first matrix expansion"
            }
        ]
    });
    std::fs::write(
        &report_file,
        serde_json::to_string_pretty(&report).expect("sample report should serialize"),
    )
    .expect("sample report should be writable");
    std::fs::write(
        &manifest_file,
        serde_json::to_string_pretty(&manifest).expect("sample manifest should serialize"),
    )
    .expect("sample manifest should be writable");

    let output = Command::new("python3")
        .arg(oracle_promoted_gate_script())
        .arg("--report")
        .arg(&report_file)
        .arg("--manifest")
        .arg(&manifest_file)
        .arg("--write")
        .output()
        .expect("failed to invoke oracle_promoted_gate.py");

    assert!(
        output.status.success(),
        "report-mode oracle drift should be advisory, not blocking; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let written = std::fs::read_to_string(&report_file)
        .expect("annotated promoted gate report should be readable");
    let annotated: serde_json::Value =
        serde_json::from_str(&written).expect("annotated promoted gate report should parse");
    let gate = &annotated["promoted_gate"];
    assert_eq!(gate["status"].as_str(), Some("pass"));
    assert_eq!(gate["blocking_total"].as_u64(), Some(1));
    assert_eq!(gate["blocking_passed"].as_u64(), Some(1));
    assert_eq!(gate["report_total"].as_u64(), Some(1));
    assert_eq!(gate["report_passed"].as_u64(), Some(0));
    assert_eq!(gate["advisory_count"].as_u64(), Some(1));
    assert_eq!(
        gate["advisories"][0]["regression_kind"].as_str(),
        Some("drift")
    );
}

#[test]
fn oracle_promoted_fixture_manifest_validates_without_jar_or_report() {
    let output = Command::new("python3")
        .arg(oracle_promoted_gate_script())
        .arg("--manifest")
        .arg(repo_path("tests/oracle_promoted_fixtures.json"))
        .arg("--validate-manifest-only")
        .arg("--repo-root")
        .arg(repo_path(""))
        .output()
        .expect("failed to validate promoted oracle manifest");

    assert!(
        output.status.success(),
        "promoted manifest validation should succeed without Java/JAR/report; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let v: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("validation output should be JSON");
    assert_eq!(v["status"].as_str(), Some("pass"));
    assert!(
        v["total"].as_u64().unwrap_or(0) >= 20,
        "expected checked-in promoted fixture manifest to contain a broad parity matrix"
    );
    assert!(
        v["matrix_summary"]["by_gate"]["report"]
            .as_u64()
            .unwrap_or(0)
            >= 18,
        "expected most expanded matrix rows to start in report mode"
    );
    for family in [
        "sequence",
        "class",
        "component",
        "deployment",
        "state",
        "activity",
        "timing",
        "gantt",
        "chronology",
        "salt",
        "nwdiag",
        "json",
        "yaml",
        "chart",
        "stdlib",
        "sprites",
        "preprocessor",
        "style",
        "skinparam",
        "cli",
    ] {
        assert!(
            v["matrix_summary"]["by_family"][family]
                .as_u64()
                .unwrap_or(0)
                >= 1,
            "promoted oracle matrix should include family/category {family}"
        );
    }
}

// ---------------------------------------------------------------------------
// differential_oracle_dry_run_schema_lists_fixture_categories
// ---------------------------------------------------------------------------

/// The Python smoke harness must be usable as Java-free, comparison-only
/// metadata tooling. Dry run mode should not invoke cargo rendering, PlantUML,
/// Java, or a JAR; it should still publish the fixture-backed drift categories
/// that explain known partial PlantUML gaps.
#[test]
fn differential_oracle_dry_run_schema_lists_fixture_categories() {
    let report_file = repo_path("target/oracle_smoke_dry_test_report.json");
    let output = Command::new("python3")
        .arg(differential_oracle_script())
        .arg("--dry-run")
        .arg("--quiet")
        .arg("--output")
        .arg(&report_file)
        .output()
        .expect("failed to invoke differential_oracle_smoke.py");

    assert!(
        output.status.success(),
        "dry-run oracle smoke should succeed without Java/JAR; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let written =
        std::fs::read_to_string(&report_file).expect("dry-run oracle report must be readable");
    let v: serde_json::Value =
        serde_json::from_str(written.trim()).expect("dry-run oracle report must be valid JSON");

    assert_eq!(
        v["schema_version"].as_str(),
        Some("1.2.0"),
        "dry-run schema version should capture fixture category metadata"
    );
    assert_eq!(v["generated_at_utc"].as_str(), Some("1970-01-01T00:00:00Z"));
    assert_eq!(v["tool"]["cwd"].as_str(), Some("repo-root"));
    assert_eq!(v["tool"]["dry_run"].as_bool(), Some(true));
    assert_eq!(v["oracle"]["enabled"].as_bool(), Some(false));
    assert_eq!(v["oracle"]["comparison_only"].as_bool(), Some(true));
    assert_eq!(v["oracle"]["runtime_dependency"].as_bool(), Some(false));
    assert_eq!(v["oracle"]["build_dependency"].as_bool(), Some(false));
    assert_eq!(
        v["oracle"]["normal_cargo_test_uses_oracle"].as_bool(),
        Some(false)
    );

    let total = v["summary"]["total"].as_u64().unwrap_or(0);
    assert!(total >= 8, "expected expanded oracle fixture corpus");
    assert_eq!(v["summary"]["not_run"].as_u64(), Some(total));
    assert_eq!(v["summary"]["failed"].as_u64(), Some(0));
    assert!(
        v["summary"]["by_expected_oracle_category"]["drift"]
            .as_u64()
            .unwrap_or(0)
            >= 3,
        "expected partial PlantUML gaps to be represented as drift fixtures"
    );
    assert!(
        v["summary"]["by_expected_oracle_category"]["jar-only"]
            .as_u64()
            .unwrap_or(0)
            >= 1,
        "expected unsupported advanced preprocessor gap to be fixture-backed"
    );
    let top_categories = v["summary"]["top_expected_drift_categories"]
        .as_array()
        .expect("dry-run report should rank expected drift categories");
    assert!(
        top_categories.iter().any(|category| {
            category["category"].as_str() == Some("family-partial")
                && category["fixture_count"].as_u64().unwrap_or(0) >= 3
        }),
        "expected family partials to rank as a top drift category"
    );
    let top_areas = v["summary"]["top_expected_drift_areas"]
        .as_array()
        .expect("dry-run report should rank expected drift areas");
    for expected_area in [
        "Salt widget breadth",
        "Salt widget/layout depth",
        "Gantt calendar and resource layout",
        "chart axis legend style",
        "dynamic preprocessor invocation",
        "mindmap orientation layout",
        "unsupported skinparam styling",
    ] {
        assert!(
            top_areas
                .iter()
                .any(|area| area["drift_area"].as_str() == Some(expected_area)),
            "expected drift area should be listed in dry-run top drift areas: {expected_area}"
        );
    }

    let fixtures = v["fixtures"]
        .as_array()
        .expect("dry-run report should contain fixture array");
    let mut saw_gantt = false;
    let mut saw_salt = false;
    let mut saw_salt_depth = false;
    let mut saw_preproc = false;
    let mut saw_component_style = false;
    for fixture in fixtures {
        assert_eq!(fixture["local"]["attempted"].as_bool(), Some(false));
        assert_eq!(fixture["oracle"]["attempted"].as_bool(), Some(false));
        assert_eq!(fixture["comparison"]["state"].as_str(), Some("not-run"));

        let rel = fixture["fixture"]
            .as_str()
            .expect("fixture entries should include relative paths");
        assert!(
            repo_path(&format!("tests/fixtures/{rel}")).exists(),
            "dry-run fixture path should exist: {rel}"
        );

        if rel == "families/valid_salt_login_form.puml" {
            saw_salt = true;
            assert_eq!(
                fixture["classification"]["support_status"].as_str(),
                Some("partial")
            );
            assert_eq!(
                fixture["classification"]["expected_oracle_category"].as_str(),
                Some("drift")
            );
        }
        if rel == "families/valid_salt_layout_depth.puml" {
            saw_salt_depth = true;
            assert_eq!(
                fixture["classification"]["drift_area"].as_str(),
                Some("Salt widget/layout depth")
            );
            assert_eq!(
                fixture["classification"]["expected_oracle_category"].as_str(),
                Some("drift")
            );
        }
        if rel == "families/valid_gantt_calendar_resource_scale.puml" {
            saw_gantt = true;
            assert_eq!(
                fixture["classification"]["drift_area"].as_str(),
                Some("Gantt calendar and resource layout")
            );
            assert_eq!(
                fixture["classification"]["expected_oracle_category"].as_str(),
                Some("drift")
            );
        }
        if rel == "errors/invalid_preproc_dynamic_invoke.puml" {
            saw_preproc = true;
            assert_eq!(
                fixture["classification"]["expected_oracle_category"].as_str(),
                Some("jar-only")
            );
        }
        if rel == "families/valid_component_style_oracle_slice.puml" {
            saw_component_style = true;
            assert_eq!(
                fixture["classification"]["support_status"].as_str(),
                Some("implemented")
            );
            assert_eq!(
                fixture["classification"]["expected_oracle_category"].as_str(),
                Some("match")
            );
        }
    }

    assert!(
        saw_gantt,
        "Gantt calendar/resource fixture should be in dry-run corpus"
    );
    assert!(saw_salt, "Salt partial fixture should be in dry-run corpus");
    assert!(
        saw_salt_depth,
        "Salt layout depth fixture should be in dry-run corpus"
    );
    assert!(
        saw_preproc,
        "advanced preprocessor partial fixture should be in dry-run corpus"
    );
    assert!(
        saw_component_style,
        "component style oracle slice should be in dry-run corpus"
    );
}

// ---------------------------------------------------------------------------
// oracle_report_summary_publishes_top_drift_families
// ---------------------------------------------------------------------------

/// The JAR-backed shell oracle writes raw comparison JSON. The publisher script
/// must convert that into durable Markdown/JSON/static outputs with enough
/// triage data for CI and Pages artifacts, without presenting layout drift as
/// pixel-perfect parity evidence.
#[test]
fn oracle_report_summary_publishes_top_drift_families() {
    let input = repo_path("target/oracle_report_summary_sample.json");
    let markdown = repo_path("target/oracle_report_summary_sample.md");
    let summary_json = repo_path("target/oracle_report_summary_sample.summary.json");
    let pages_dir = repo_path("target/oracle-report-summary-pages");

    let sample = serde_json::json!({
        "schema_version": "1.0",
        "timestamp": "2026-05-17T23:45:00Z",
        "jar_version": "PlantUML version 1.2024.7",
        "summary": {
            "total": 5,
            "match": 2,
            "drift": 2,
            "puml_only": 0,
            "jar_only": 1,
            "both_fail": 0
        },
        "fixtures": [
            {"path": "tests/fixtures/basic/hello.puml", "category": "match", "metrics": {}},
            {"path": "docs/examples/sequence/01_basic.puml", "category": "match", "metrics": {}},
            {"path": "tests/fixtures/families/valid_salt_login_form.puml", "category": "drift", "metrics": {}},
            {"path": "tests/fixtures/families/valid_chart_bar_quarterly.puml", "category": "drift", "metrics": {}},
            {"path": "tests/fixtures/errors/invalid_preproc_dynamic_invoke.puml", "category": "jar-only", "metrics": {}}
        ],
        "promoted_gate": {
            "schema_version": "1.0",
            "status": "fail",
            "total": 2,
            "passed": 1,
            "violations": [
                {
                    "path": "tests/fixtures/families/valid_salt_login_form.puml",
                    "actual_category": "drift",
                    "allowed_categories": ["match"],
                    "passed": false,
                    "regression_kind": "drift"
                }
            ]
        }
    });
    std::fs::write(
        &input,
        serde_json::to_string_pretty(&sample).expect("sample JSON should serialize"),
    )
    .expect("sample report should be writable");

    let output = Command::new("python3")
        .arg(oracle_report_summary_script())
        .arg("--input")
        .arg(&input)
        .arg("--markdown")
        .arg(&markdown)
        .arg("--json")
        .arg(&summary_json)
        .arg("--pages-dir")
        .arg(&pages_dir)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to invoke oracle_report_summary.py");

    assert!(
        output.status.success(),
        "oracle report summary should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let summary_raw =
        std::fs::read_to_string(&summary_json).expect("summary JSON should be readable");
    let summary: serde_json::Value =
        serde_json::from_str(&summary_raw).expect("summary JSON should parse");

    assert_eq!(summary["schema_version"].as_str(), Some("1.0"));
    assert_eq!(summary["verified"].as_bool(), Some(true));
    assert_eq!(
        summary["jar_version"].as_str(),
        Some("PlantUML version 1.2024.7")
    );
    assert_eq!(summary["fixture_count"].as_u64(), Some(5));
    assert_eq!(summary["match_pct"].as_u64(), Some(40));
    assert_eq!(summary["gate_status"].as_str(), Some("fail"));
    assert_eq!(summary["promoted_gate"]["status"].as_str(), Some("fail"));
    assert_eq!(summary["outcome_counts"]["pass"].as_u64(), Some(2));
    assert_eq!(summary["outcome_counts"]["advisory"].as_u64(), Some(2));
    assert_eq!(summary["outcome_counts"]["fail"].as_u64(), Some(1));

    let top = summary["top_drift_families"]
        .as_array()
        .expect("top drift families should be an array");
    assert_eq!(top[0]["family"].as_str(), Some("families"));
    assert_eq!(top[0]["count"].as_u64(), Some(2));
    assert_eq!(top[1]["family"].as_str(), Some("errors"));
    assert_eq!(top[1]["count"].as_u64(), Some(1));

    let markdown_raw = std::fs::read_to_string(&markdown).expect("markdown should be readable");
    assert!(markdown_raw.contains("PlantUML JAR: PlantUML version 1.2024.7"));
    assert!(markdown_raw.contains("It is conformance evidence, not a pixel-perfect parity claim."));
    assert!(markdown_raw.contains("- Promoted fixture gate: fail"));
    assert!(markdown_raw.contains("## Promoted Fixture Violations"));
    assert!(markdown_raw.contains("| families | 2 | drift: 2 |"));

    assert!(
        pages_dir.join("index.html").exists(),
        "publisher should create a static Pages entry point"
    );
    assert!(
        pages_dir.join("oracle_report.json").exists(),
        "publisher should copy the raw report into the static artifact"
    );
}

#[test]
fn oracle_report_summary_marks_skipped_and_empty_reports_unverified() {
    ensure_target_dir();

    // 1. Skipped sentinel report
    let skipped_input = repo_path("target/oracle_report_summary_skipped.json");
    let skipped_md = repo_path("target/oracle_report_summary_skipped.md");
    let skipped_summary_json = repo_path("target/oracle_report_summary_skipped.summary.json");
    let skipped_report = serde_json::json!({
        "schema_version": "1.0",
        "skipped": true,
        "status": "skipped",
        "verified": false,
        "fixture_count": 0,
        "reason": "PUML_ORACLE_JAR not set",
        "comparison_only": true,
        "runtime_dependency": false,
        "build_dependency": false,
        "java_attempted": false
    });
    std::fs::write(
        &skipped_input,
        serde_json::to_string_pretty(&skipped_report).expect("skipped report should serialize"),
    )
    .expect("skipped report should be writable");

    let skipped_out = Command::new("python3")
        .arg(oracle_report_summary_script())
        .arg("--input")
        .arg(&skipped_input)
        .arg("--markdown")
        .arg(&skipped_md)
        .arg("--json")
        .arg(&skipped_summary_json)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to invoke oracle_report_summary.py on skipped report");
    assert!(
        skipped_out.status.success(),
        "oracle_report_summary.py should succeed on skipped report; stderr: {}",
        String::from_utf8_lossy(&skipped_out.stderr)
    );
    let skipped_summary: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&skipped_summary_json)
            .expect("skipped summary JSON should be readable"),
    )
    .expect("skipped summary JSON should parse");
    assert_eq!(skipped_summary["skipped"].as_bool(), Some(true));
    assert_eq!(skipped_summary["verified"].as_bool(), Some(false));
    assert_eq!(skipped_summary["gate_status"].as_str(), Some("skipped"));
    assert_eq!(skipped_summary["fixture_count"].as_u64(), Some(0));
    let skipped_md_raw =
        std::fs::read_to_string(&skipped_md).expect("skipped markdown should be readable");
    assert!(skipped_md_raw.contains("Status: skipped"));
    assert!(skipped_md_raw.contains("Verified: false"));
    assert!(skipped_md_raw.contains("A skipped report is not parity evidence."));

    // 2. Non-skipped zero-fixture report must be marked unavailable + unverified
    let empty_input = repo_path("target/oracle_report_summary_empty.json");
    let empty_md = repo_path("target/oracle_report_summary_empty.md");
    let empty_summary_json = repo_path("target/oracle_report_summary_empty.summary.json");
    let empty_report = serde_json::json!({
        "schema_version": "1.0",
        "timestamp": "2026-05-25T00:00:00Z",
        "jar_version": "PlantUML version 1.2026.3",
        "summary": {
            "total": 0,
            "match": 0,
            "drift": 0,
            "puml_only": 0,
            "jar_only": 0,
            "both_fail": 0
        },
        "fixtures": []
    });
    std::fs::write(
        &empty_input,
        serde_json::to_string_pretty(&empty_report).expect("empty report should serialize"),
    )
    .expect("empty report should be writable");

    let empty_out = Command::new("python3")
        .arg(oracle_report_summary_script())
        .arg("--input")
        .arg(&empty_input)
        .arg("--markdown")
        .arg(&empty_md)
        .arg("--json")
        .arg(&empty_summary_json)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("failed to invoke oracle_report_summary.py on empty report");
    assert!(
        empty_out.status.success(),
        "oracle_report_summary.py should succeed on empty report; stderr: {}",
        String::from_utf8_lossy(&empty_out.stderr)
    );
    let empty_summary: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&empty_summary_json)
            .expect("empty summary JSON should be readable"),
    )
    .expect("empty summary JSON should parse");
    assert_eq!(empty_summary["skipped"].as_bool(), Some(false));
    assert_eq!(empty_summary["verified"].as_bool(), Some(false));
    assert_eq!(empty_summary["gate_status"].as_str(), Some("unavailable"));
    assert_eq!(empty_summary["fixture_count"].as_u64(), Some(0));
    let empty_md_raw =
        std::fs::read_to_string(&empty_md).expect("empty markdown should be readable");
    assert!(empty_md_raw.contains("Status: unavailable"));
    assert!(empty_md_raw.contains("Verified: false"));
    assert!(empty_md_raw.contains("No fixtures were verified."));
}

// ---------------------------------------------------------------------------
// oracle_drift_threshold_documented
// ---------------------------------------------------------------------------

/// Verify that `docs/internal/oracle-thresholds.md` exists and documents both the 80%
/// and 50% exit-code thresholds so the semantics are always discoverable.
#[test]
fn oracle_drift_threshold_documented() {
    let doc = repo_path("docs/internal/oracle-thresholds.md");

    assert!(
        doc.exists(),
        "docs/internal/oracle-thresholds.md must exist (see issue #212)"
    );

    let contents =
        std::fs::read_to_string(&doc).expect("docs/internal/oracle-thresholds.md must be readable");

    assert!(
        contents.contains("80"),
        "docs/internal/oracle-thresholds.md must document the 80% match threshold"
    );

    assert!(
        contents.contains("50"),
        "docs/internal/oracle-thresholds.md must document the 50% match threshold"
    );

    // Verify the exit codes are documented
    assert!(
        contents.contains("exit"),
        "docs/internal/oracle-thresholds.md must document exit codes"
    );
    assert!(
        contents.contains("comparison-only"),
        "docs/internal/oracle-thresholds.md must document comparison-only oracle usage"
    );
    assert!(
        contents.contains("dry-run"),
        "docs/internal/oracle-thresholds.md must document the Java-free dry-run schema"
    );
    assert!(
        contents.contains("oracle_report_summary.json"),
        "docs/internal/oracle-thresholds.md must document the durable summary artifact"
    );
    assert!(
        contents.contains("not a pixel-perfect parity claim"),
        "docs/internal/oracle-thresholds.md must avoid overclaiming pixel-perfect parity"
    );

    // Verify the script actually encodes these thresholds too
    let script = repo_path("scripts/oracle.sh");
    assert!(script.exists(), "scripts/oracle.sh must exist");

    let script_contents =
        std::fs::read_to_string(&script).expect("scripts/oracle.sh must be readable");

    assert!(
        script_contents.contains("80"),
        "scripts/oracle.sh must encode the 80% threshold"
    );

    assert!(
        script_contents.contains("50"),
        "scripts/oracle.sh must encode the 50% threshold"
    );
}

#[test]
fn oracle_evidence_refresh_documents_live_vs_sentinel_evidence() {
    let doc = repo_path("docs/benchmarks/oracle_evidence_refresh.md");
    assert!(doc.exists(), "oracle evidence refresh summary should exist");

    let contents =
        std::fs::read_to_string(&doc).expect("oracle evidence refresh summary must be readable");

    for needle in [
        "Java PlantUML actually ran",
        "plantuml-1.2024.7.jar",
        "comparison-only evidence",
        "not a runtime",
        "skip sentinels",
        "not conformance evidence",
        "Top Drift Buckets",
        "strict shell metrics",
    ] {
        assert!(
            contents.contains(needle),
            "oracle evidence refresh summary should document: {needle}"
        );
    }

    assert!(
        contents.contains("5 passed and 8 failed"),
        "live smoke result should remain explicit until the next intentional refresh"
    );
    assert!(
        contents.contains("0 match, 50 drift, 1 `puml-only`, 1 `jar-only`, 0 `both-fail`"),
        "focused shell-oracle result should remain explicit until the next intentional refresh"
    );
}

#[test]
fn oracle_script_renders_ours_to_temp_outputs_without_overwrite() {
    let script = repo_path("scripts/oracle.sh");
    let script_contents =
        std::fs::read_to_string(&script).expect("scripts/oracle.sh must be readable");

    assert!(
        script_contents.contains("--output - > \"${OUR_SVG}\""),
        "oracle.sh must stream puml SVG output via `--output -` into its temp oracle path"
    );
    assert!(
        !script_contents.contains("--overwrite"),
        "oracle.sh must not mutate checked-in fixture/example SVGs with --overwrite"
    );
    assert!(
        !script_contents.contains("CANDIDATE_SVG=\"${F%.puml}.svg\""),
        "oracle.sh must not read renderer output back from fixture-adjacent SVG files"
    );
}
