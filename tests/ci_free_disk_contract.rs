#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

/// Runs scripts/ci-free-disk.sh with stub `df`, `sudo` and `docker` commands and
/// returns its output. `sudo` only echoes its arguments.
fn free_disk(available_kib: &str) -> String {
    let dir = tempfile::tempdir().expect("temp dir");
    let stubs = [
        (
            "df",
            format!("#!/bin/sh\nprintf 'Avail\\n%s\\n' '{available_kib}'\n"),
        ),
        ("sudo", "#!/bin/sh\necho \"sudo $*\"\n".to_string()),
        ("docker", "#!/bin/sh\n".to_string()),
    ];
    for (name, body) in stubs {
        let path = dir.path().join(name);
        fs::write(&path, body).expect("write stub");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod stub");
    }
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts/ci-free-disk.sh");
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").expect("PATH")
    );
    let output = Command::new("bash")
        .arg(script)
        .env("PATH", path)
        .env_remove("CI_FREE_DISK_MIN_KIB")
        .output()
        .expect("run ci-free-disk.sh");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("utf-8")
}

#[test]
fn ample_space_skips_cleanup() {
    let output = free_disk("90177536"); // 86 GiB
    assert!(output.contains("Skipping disk cleanup"), "{output}");
    assert!(!output.contains("sudo"), "{output}");
}

#[test]
fn low_or_unreadable_space_still_reclaims() {
    for available in ["31457280", "67108863", "unknown"] {
        let output = free_disk(available);
        assert!(output.contains("sudo rm -rf"), "{available}: {output}");
        assert!(
            output.contains("sudo apt-get clean"),
            "{available}: {output}"
        );
    }
}
