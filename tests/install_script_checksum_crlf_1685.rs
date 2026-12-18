#![cfg(unix)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ARCHIVE: &str = "puml-x86_64-pc-windows-msvc.zip";

fn script_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/install.sh")
}

fn lookup(tag: &str, contents: &[u8], name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("puml-install-1685-{}-{tag}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let sums = dir.join("SHA256SUMS");
    fs::write(&sums, contents).unwrap();
    let out = Command::new("sh")
        .arg("-c")
        .arg(". \"$1\"; expected_hash_for \"$2\" \"$3\"")
        .arg("sh")
        .arg(script_path())
        .arg(&sums)
        .arg(name)
        .env("PUML_INSTALL_SOURCE_ONLY", "1")
        .output()
        .expect("run sh");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn manifest(eol: &str) -> Vec<u8> {
    format!("{OTHER}  {ARCHIVE}.sig{eol}{OTHER}  x-{ARCHIVE}{eol}{HASH}  {ARCHIVE}{eol}")
        .into_bytes()
}

#[test]
fn lf_manifest_matches_exact_archive() {
    assert_eq!(lookup("lf", &manifest("\n"), ARCHIVE), HASH);
}

#[test]
fn crlf_manifest_matches_exact_archive() {
    assert_eq!(lookup("crlf", &manifest("\r\n"), ARCHIVE), HASH);
}

#[test]
fn crlf_manifest_without_trailing_newline_matches() {
    let m = format!("{OTHER}  other.zip\r\n{HASH}  {ARCHIVE}");
    assert_eq!(lookup("nonl", m.as_bytes(), ARCHIVE), HASH);
}

#[test]
fn binary_marker_entry_matches() {
    let m = format!("{HASH} *{ARCHIVE}\r\n");
    assert_eq!(lookup("star", m.as_bytes(), ARCHIVE), HASH);
}

#[test]
fn utf8_bom_on_first_line_is_tolerated() {
    let mut m = vec![0xEF, 0xBB, 0xBF];
    m.extend_from_slice(format!("{HASH}  {ARCHIVE}\r\n").as_bytes());
    assert_eq!(lookup("bom", &m, ARCHIVE), HASH);
}

#[test]
fn near_matching_names_are_rejected() {
    // Includes a decoy where the "." in the name is replaced by another char.
    let decoy = ARCHIVE.replace(".zip", "Xzip");
    for (tag, eol) in [("nm-lf", "\n"), ("nm-crlf", "\r\n")] {
        let m =
            format!("{OTHER}  {ARCHIVE}.sig{eol}{OTHER}  x-{ARCHIVE}{eol}{OTHER}  {decoy}{eol}");
        assert_eq!(lookup(tag, m.as_bytes(), ARCHIVE), "");
    }
}

#[test]
fn duplicate_entries_use_first_match() {
    let m = format!("{HASH}  {ARCHIVE}\r\n{OTHER}  {ARCHIVE}\r\n");
    assert_eq!(lookup("dup", m.as_bytes(), ARCHIVE), HASH);
}

#[test]
fn wrong_entry_hash_is_returned_verbatim_for_later_mismatch() {
    let m = format!("{OTHER}  {ARCHIVE}\r\n");
    let got = lookup("wrong", m.as_bytes(), ARCHIVE);
    assert_eq!(got, OTHER);
    assert_ne!(got, HASH);
}

#[test]
fn main_flow_uses_helper_and_keeps_missing_entry_error() {
    let src = fs::read_to_string(script_path()).unwrap();
    assert!(
        src.contains(
            "EXPECTED_HASH=\"$(expected_hash_for \"${TMP_DIR}/SHA256SUMS\" \"${ARCHIVE_NAME}\")\""
        ),
        "main must look up the hash via expected_hash_for"
    );
    assert!(
        src.contains(
            "[ -n \"$EXPECTED_HASH\" ] || err \"checksum entry for ${ARCHIVE_NAME} not found in SHA256SUMS\""
        ),
        "missing-entry guard must remain"
    );
    assert!(
        src.contains("if [ \"$EXPECTED_HASH\" != \"$ACTUAL_HASH\" ]"),
        "hash mismatch comparison must remain"
    );
}
