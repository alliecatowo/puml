use assert_cmd::Command;
use predicates::str::contains;
use std::fs;
use tempfile::tempdir;

#[test]
fn second_page_directory_collision_leaves_no_partial_export_and_can_recover() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("input.puml"),
        "@startuml\nclass First\nnewpage\nclass Second\n@enduml\n",
    )
    .unwrap();
    let first = root.join("output-1.svg");
    let second = root.join("output-2.svg");
    fs::write(&first, "previous export").unwrap();
    fs::create_dir(&second).unwrap();
    let mut command = Command::cargo_bin("puml").unwrap();
    command
        .current_dir(root)
        .args(["input.puml", "-o", "output.svg"]);
    command
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains("output-2.svg"))
        .stderr(contains("target is a directory"));
    assert_eq!(fs::read_to_string(&first).unwrap(), "previous export");
    assert!(second.is_dir());
    assert_eq!(
        fs::read_dir(root).unwrap().count(),
        3,
        "staged output leaked"
    );
    fs::remove_dir(&second).unwrap();
    command.assert().success();
    for (file, name) in [(first, "First"), (second, "Second")] {
        let svg = fs::read_to_string(file).unwrap();
        let doc = roxmltree::Document::parse(&svg).unwrap();
        assert!(doc
            .descendants()
            .any(|n| n.is_text() && n.text() == Some(name)));
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 3, "backup leaked");
}

#[test]
fn png_stdout_is_decodable_and_invalid_input_never_emits_an_image() {
    let dir = tempdir().unwrap();
    let mut cmd = Command::cargo_bin("puml").unwrap();
    cmd.current_dir(dir.path())
        .args(["-", "--format", "png", "-o", "-"]);
    let ok = cmd
        .write_stdin("\u{feff}@startuml\nAlice -> Bob: hello\n@enduml\n")
        .assert()
        .success();
    let image =
        image::load_from_memory_with_format(&ok.get_output().stdout, image::ImageFormat::Png)
            .unwrap();
    assert!(image.width() > 0 && image.height() > 0);
    cmd.write_stdin(vec![0xff, 0xfe])
        .assert()
        .code(2)
        .stdout("")
        .stderr(contains("failed to read stdin"));
    cmd.write_stdin("@startuml\n!!!invalid syntax!!!\n@enduml\n")
        .assert()
        .code(1)
        .stdout("");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}
