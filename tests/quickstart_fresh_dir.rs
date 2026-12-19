//! Runs the first two sections of docs/quickstart.md in an empty directory (#1694).
#![cfg(unix)]

use assert_cmd::cargo::cargo_bin;
use std::{env, fs, path::Path, process::Command};

#[test]
fn quickstart_write_and_render_steps_work_in_an_empty_directory() {
    let doc = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/quickstart.md"))
        .expect("read quickstart");
    let sections = doc
        .split_once("## 1. Write a diagram")
        .and_then(|(_, rest)| rest.split_once("## 3. Render other formats"))
        .expect("quickstart sections 1 and 2")
        .0;
    let script: String = sections
        .split("```bash\n")
        .skip(1)
        .map(|block| block.split_once("```").expect("closed fence").0)
        .collect();

    let dir = tempfile::tempdir().expect("tempdir");
    let bin_dir = cargo_bin("puml").parent().expect("bin dir").to_path_buf();
    let path = env::join_paths(
        std::iter::once(bin_dir).chain(env::split_paths(&env::var_os("PATH").expect("PATH"))),
    )
    .expect("join PATH");

    let output = Command::new("sh")
        .args(["-e", "-c", &script])
        .current_dir(dir.path())
        .env("PATH", path)
        .output()
        .expect("run quickstart");
    assert!(
        output.status.success(),
        "quickstart failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    for svg in ["hello.svg", "diagrams/login.svg"] {
        let content = fs::read_to_string(dir.path().join(svg)).expect(svg);
        assert!(content.starts_with("<svg"), "{svg} is not an SVG");
    }
}

#[test]
fn missing_output_directory_reports_an_actionable_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(
        dir.path().join("hello.puml"),
        "@startuml\nA -> B\n@enduml\n",
    )
    .expect("write source");

    let output = Command::new(cargo_bin("puml"))
        .args(["hello.puml", "-o", "missing/login.svg"])
        .current_dir(dir.path())
        .output()
        .expect("run puml");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("mkdir -p 'missing'"), "{stderr}");
}
