use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

pub struct Suite {
    _temp: TempDir,
    pub root: PathBuf,
}

impl Suite {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::create_dir(root.join("home")).unwrap();
        fs::create_dir(root.join("tmp")).unwrap();
        Self { _temp: temp, root }
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_oddexec"));
        command
            .current_dir(&self.root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root.join("home"))
            .env("TMPDIR", self.root.join("tmp"))
            .env("LANG", "C.UTF-8")
            .env("EXTRA_FOR_TEST", "present");
        command
    }

    pub fn check(&self, options: &[&str], script: &str) -> Output {
        self.command()
            .args(["check", "--format", "json"])
            .args(options)
            .args(["--", "/bin/sh", "-c", script])
            .output()
            .unwrap()
    }

    pub fn fixture(&self) -> PathBuf {
        let fixture = self.root.join("fixture");
        fs::create_dir_all(fixture.join("nested")).unwrap();
        fs::write(fixture.join("nested/input.txt"), "fixture input\n").unwrap();
        fixture
    }
}

pub fn code(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub fn report(output: &Output, expected: i32) -> Value {
    code(output, expected);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["schema_version"], "1");
    assert_eq!(report["exit_code"], expected);
    assert!(output.stderr.is_empty());
    report
}

pub fn trial<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|trial| trial["id"] == id)
        .unwrap_or_else(|| panic!("missing scenario {id}: {report}"))
}

pub fn example(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(path)
}
