mod common;

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::{Suite, code, example, report, trial};
use serde_json::json;

#[test]
fn discovery_and_usage_errors() {
    let suite = Suite::new();
    let list = suite.command().arg("list").output().unwrap();
    code(&list, 0);
    let list = String::from_utf8(list.stdout).unwrap();
    assert_eq!(list.lines().count(), 11);
    for id in [
        "repeat-baseline",
        "path-spaces",
        "path-unicode",
        "empty-home",
        "missing-home",
        "clean-tmp",
        "stdin-eof",
        "locale-c",
        "timezone",
        "no-color",
        "minimal-env",
    ] {
        assert!(list.lines().any(|line| line.starts_with(id)));
        let explanation = suite.command().args(["explain", id]).output().unwrap();
        code(&explanation, 0);
        assert!(
            String::from_utf8(explanation.stdout)
                .unwrap()
                .contains("Invariant")
        );
    }
    let missing_separator = suite
        .command()
        .args(["check", "/usr/bin/true"])
        .output()
        .unwrap();
    code(&missing_separator, 2);
    assert!(missing_separator.stdout.is_empty());
    let unknown = suite
        .command()
        .args(["explain", "bad-id"])
        .output()
        .unwrap();
    code(&unknown, 2);
    assert!(
        String::from_utf8(unknown.stderr)
            .unwrap()
            .contains("oddexec list")
    );
}

#[test]
fn preserves_literal_arguments_and_resolves_relative_path_before_relocation() {
    let suite = Suite::new();
    suite.fixture();
    fs::create_dir(suite.root.join("bin")).unwrap();
    symlink("/usr/bin/printf", suite.root.join("bin/printf")).unwrap();
    let output = suite
        .command()
        .env("PATH", "bin")
        .args([
            "check",
            "--fixture",
            "fixture",
            "--only",
            "path-spaces",
            "--format",
            "json",
            "--show-output",
            "--",
            "printf",
            "%s",
        ])
        .arg(OsString::from_vec(
            b"$(touch unwanted) ' * ;\xff\x1b".to_vec(),
        ))
        .output()
        .unwrap();
    let report = report(&output, 0);
    let path_spaces = trial(&report, "path-spaces");
    assert_eq!(path_spaces["status"], "pass");
    let preview = path_spaces["observation"]["stdout"]["preview"]
        .as_str()
        .unwrap();
    assert!(preview.contains("$(touch unwanted)"));
    assert!(preview.contains("\\xff"));
    assert!(!preview.contains('\x1b'));
    assert!(!suite.root.join("unwanted").exists());
}

#[test]
fn wrong_exit_and_spawn_failure_have_separate_results() {
    let suite = Suite::new();
    let valid = suite.check(
        &["--expect", "exit=7", "--only", "repeat-baseline"],
        "exit 7",
    );
    assert_eq!(
        report(&valid, 0)["baseline"]["observation"]["termination"]["code"],
        7
    );
    let wrong = suite.check(&["--only", "empty-home"], "exit 7");
    let wrong = report(&wrong, 1);
    assert_eq!(wrong["baseline"]["confirmed"], true);
    assert_eq!(
        trial(&wrong, "empty-home")["reason"],
        "baseline_unavailable"
    );
    let missing = suite
        .command()
        .args([
            "check",
            "--format",
            "json",
            "--only",
            "repeat-baseline",
            "--",
            "./missing",
        ])
        .output()
        .unwrap();
    let missing = report(&missing, 2);
    assert_eq!(missing["baseline"]["status"], "error");
    assert!(missing["baseline"]["observation"].is_null());
    assert!(
        missing["baseline"]["detail"]
            .as_str()
            .unwrap()
            .contains("launch executable")
    );

    fs::write(
        suite.root.join("plain-file"),
        "this has no executable format\n",
    )
    .unwrap();
    fs::set_permissions(
        suite.root.join("plain-file"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let unsupported = suite
        .command()
        .args(["check", "--only", "repeat-baseline", "--", "./plain-file"])
        .output()
        .unwrap();
    code(&unsupported, 2);
    assert!(
        String::from_utf8(unsupported.stdout)
            .unwrap()
            .contains("Exec format error")
    );
}

#[test]
fn invalid_request_is_rejected_before_target_executes() {
    let suite = Suite::new();
    for options in [
        vec!["--expect", "exit=256"],
        vec!["--expect", "exit=0,exit=0"],
        vec!["--expect", "stdout=same", "--ignore", "stdout"],
        vec!["--expect", "artifacts=same"],
        vec!["--artifact", "out.txt"],
        vec!["--timeout-ms", "0"],
        vec!["--output-limit", "1048577"],
        vec!["--only", "path-spaces,path-spaces"],
        vec!["--only", "nope"],
    ] {
        let output = suite.check(&options, "touch ran");
        assert_eq!(report(&output, 2)["baseline"]["reason"], "tool_error");
        assert!(!suite.root.join("ran").exists());
    }
}

#[test]
fn unstable_reference_cannot_attribute_a_scenario_failure() {
    let suite = Suite::new();
    let script = example("unstable-output/print-process.sh");
    let output = suite
        .command()
        .args([
            "check",
            "--format",
            "json",
            "--only",
            "empty-home",
            "--",
            "/bin/sh",
        ])
        .arg(&script)
        .output()
        .unwrap();
    let unstable = report(&output, 3);
    assert_eq!(unstable["status"], "unstable");
    assert_eq!(
        trial(&unstable, "repeat-baseline")["changed"],
        json!(["stdout"])
    );
    assert_eq!(
        trial(&unstable, "empty-home")["reason"],
        "baseline_unavailable"
    );
    let output = suite
        .command()
        .args([
            "check",
            "--format",
            "json",
            "--ignore",
            "stdout",
            "--only",
            "empty-home",
            "--",
            "/bin/sh",
        ])
        .arg(&script)
        .output()
        .unwrap();
    assert_eq!(report(&output, 0)["status"], "pass");
}

#[test]
fn one_off_violation_is_inconclusive_and_creates_no_case() {
    let suite = Suite::new();
    let output = suite.check(
        &["--only", "missing-home", "--save-cases", "cases"],
        r#"
        if [ "${HOME+x}" = x ]; then exit 0; fi
        if [ -e already-ran ]; then exit 0; fi
        touch already-ran
        exit 9
    "#,
    );
    let result = report(&output, 3);
    let result = trial(&result, "missing-home");
    assert_eq!(result["reason"], "violation_not_confirmed");
    assert_eq!(result["observation"]["termination"]["code"], 9);
    assert_eq!(result["confirmation"]["termination"]["code"], 0);
    assert_eq!(result["confirmed"], false);
    assert!(!suite.root.join("cases").exists());
}

#[test]
fn compares_entire_dual_streams_even_when_previews_are_truncated() {
    let suite = Suite::new();
    let script = r#"
        head -c 262144 /dev/zero
        head -c 262144 /dev/zero >&2
        if [ "${HOME+x}" = x ]; then printf a; printf b >&2
        else printf x; printf y >&2; fi
    "#;
    let output = suite.check(
        &[
            "--only",
            "missing-home",
            "--output-limit",
            "2",
            "--show-output",
        ],
        script,
    );
    let result = report(&output, 0);
    assert_eq!(result["status"], "diff");
    let change = trial(&result, "missing-home");
    assert_eq!(change["changed"], json!(["stdout", "stderr"]));
    for name in ["stdout", "stderr"] {
        let stream = &change["observation"][name];
        assert_eq!(stream["bytes"], 262145);
        assert_eq!(stream["truncated"], true);
        assert_eq!(stream["preview"], "\\0\\0");
    }
    let output = suite.check(
        &[
            "--only",
            "missing-home",
            "--output-limit",
            "0",
            "--expect",
            "stdout=same,stderr=same",
        ],
        script,
    );
    let result = report(&output, 1);
    let change = trial(&result, "missing-home");
    assert_eq!(change["reason"], "invariant_violated");
    assert_eq!(change["violation"]["changed"], json!(["stdout", "stderr"]));
    assert_eq!(change["confirmed"], true);
    assert!(change["observation"]["stdout"]["preview"].is_null());
}

#[test]
fn timeouts_stop_busy_groups_and_normal_exit_stops_background_children() {
    let suite = Suite::new();
    let started = Instant::now();
    let output = suite.check(
        &[
            "--only",
            "missing-home",
            "--timeout-ms",
            "80",
            "--output-limit",
            "32",
        ],
        r#"
        if [ "${HOME+x}" = x ]; then exit 0; fi
        (while :; do printf 'busy stderr\n' >&2; done) &
        while :; do printf 'busy stdout\n'; done
    "#,
    );
    let result = report(&output, 1);
    let hung = trial(&result, "missing-home");
    assert_eq!(hung["observation"]["termination"]["kind"], "timeout");
    assert_eq!(hung["confirmation"]["termination"]["kind"], "timeout");
    assert!(started.elapsed() < Duration::from_secs(5));

    let output = suite.check(
        &["--only", "repeat-baseline", "--timeout-ms", "500"],
        "(sleep 1; touch leaked) & exit 0",
    );
    assert_eq!(report(&output, 0)["status"], "pass");
    std::thread::sleep(Duration::from_millis(1100));
    assert!(!suite.root.join("leaked").exists());
}

#[test]
fn signal_is_distinct_from_a_normal_exit_code() {
    let suite = Suite::new();
    let output = suite.check(&["--only", "repeat-baseline"], "kill -TERM $$");
    let result = report(&output, 1);
    assert_eq!(
        result["baseline"]["observation"]["termination"],
        json!({"kind": "signal", "signal": 15})
    );
}

#[test]
fn interruption_cleans_up_the_running_group() {
    use rustix::process::{Pid, Signal, kill_process};

    let suite = Suite::new();
    let child = suite
        .command()
        .args([
            "check",
            "--only",
            "repeat-baseline",
            "--timeout-ms",
            "5000",
            "--",
            "/bin/sh",
            "-c",
            "touch ready; sleep 1; touch leaked",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !suite.root.join("ready").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(suite.root.join("ready").exists());
    kill_process(Pid::from_child(&child), Signal::INT).unwrap();
    let output = child.wait_with_output().unwrap();
    code(&output, 2);
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("interrupted")
    );
    std::thread::sleep(Duration::from_millis(1100));
    assert!(!suite.root.join("leaked").exists());
    assert_eq!(fs::read_dir(suite.root.join("tmp")).unwrap().count(), 0);
}

#[test]
fn controlled_home_bug_and_preview_opt_in() {
    let suite = Suite::new();
    fs::write(
        suite.root.join("home/oddexec-example.conf"),
        "private example value\n",
    )
    .unwrap();
    let output = suite
        .command()
        .args([
            "check",
            "--only",
            "empty-home,missing-home",
            "--format",
            "json",
            "--",
            "/bin/sh",
        ])
        .arg(example("home-bug/read-setting.sh"))
        .output()
        .unwrap();
    let result = report(&output, 1);
    for scenario in ["empty-home", "missing-home"] {
        assert_eq!(trial(&result, scenario)["confirmed"], true);
    }
    assert!(
        !String::from_utf8(output.stdout)
            .unwrap()
            .contains("private example value")
    );
    assert_eq!(fs::read_dir(suite.root.join("tmp")).unwrap().count(), 0);
}

#[test]
fn escaped_descendant_pipes_return_a_harness_error_without_hanging() {
    let suite = Suite::new();
    let mut command = Command::new("/usr/bin/setsid");
    // Check this external Linux utility is present before using it in the controlled command.
    assert!(command.arg("--version").output().unwrap().status.success());
    let started = Instant::now();
    let output = suite.check(
        &["--only", "repeat-baseline", "--timeout-ms", "1000"],
        r#"
        setsid sh -c 'touch ready; sleep 2' &
        while [ ! -f ready ]; do sleep 0.01; done
    "#,
    );
    let result = report(&output, 2);
    assert!(
        result["baseline"]["detail"]
            .as_str()
            .unwrap()
            .contains("output pipes stayed open")
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn default_plan_runs_applicable_experiments_and_explicit_selection_explains_skips() {
    let suite = Suite::new();
    let output = suite.check(&[], ":");
    let result = report(&output, 0);
    let ids: Vec<_> = result["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "repeat-baseline",
            "empty-home",
            "missing-home",
            "clean-tmp",
            "locale-c",
            "timezone",
            "no-color",
            "minimal-env",
        ]
    );

    let output = suite.check(&["--only", "path-unicode,stdin-eof"], ":");
    let result = report(&output, 3);
    for id in ["path-unicode", "stdin-eof"] {
        assert_eq!(trial(&result, id)["reason"], "prerequisite_missing");
    }
    let output = suite
        .command()
        .env("NO_COLOR", "configured")
        .args([
            "check",
            "--format",
            "json",
            "--only",
            "no-color",
            "--",
            "/usr/bin/true",
        ])
        .output()
        .unwrap();
    let result = report(&output, 3);
    assert_eq!(
        trial(&result, "no-color")["reason"],
        "condition_already_present"
    );
}

#[test]
fn default_plan_omits_existing_conditions_but_explicit_requests_still_skip() {
    let suite = Suite::new();
    fs::write(suite.root.join("empty-input"), []).unwrap();
    let check = |options: &[&str]| {
        suite
            .command()
            .env_remove("HOME")
            .env("LC_ALL", "C")
            .env("NO_COLOR", "1")
            .env("TZ", "UTC+12")
            .args(["check", "--format", "json", "--stdin", "empty-input"])
            .args(options)
            .args(["--", "/usr/bin/true"])
            .output()
            .unwrap()
    };

    let default = report(&check(&[]), 0);
    let ids: Vec<_> = default["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["repeat-baseline", "empty-home", "clean-tmp", "minimal-env"]
    );

    let selected = report(
        &check(&[
            "--only",
            "missing-home,locale-c,no-color,timezone,stdin-eof",
        ]),
        3,
    );
    for id in ["missing-home", "locale-c", "no-color", "timezone"] {
        assert_eq!(trial(&selected, id)["reason"], "condition_already_present");
    }
    assert_eq!(
        trial(&selected, "stdin-eof")["reason"],
        "prerequisite_missing"
    );
}

#[test]
fn fixture_trials_start_from_identical_data_and_path_variants_only_change_cwd() {
    let suite = Suite::new();
    let fixture = suite.fixture();
    let output = suite.check(
        &[
            "--fixture",
            "fixture",
            "--only",
            "path-spaces,path-unicode",
            "--show-output",
        ],
        r#"
        test -f nested/input.txt || exit 7
        mv nested/input.txt nested/mutated.txt
        printf '%s\n' "${PWD##*/}"
    "#,
    );
    let result = report(&output, 0);
    assert_eq!(
        result["baseline"]["observation"]["stdout"]["preview"],
        "work\\n"
    );
    assert_eq!(
        trial(&result, "repeat-baseline")["observation"]["stdout"]["preview"],
        "work\\n"
    );
    for (id, name) in [
        ("path-spaces", "work space"),
        ("path-unicode", "work-zażółć-東京"),
    ] {
        let scenario = trial(&result, id);
        assert_eq!(scenario["status"], "diff");
        assert_eq!(
            scenario["observation"]["stdout"]["preview"],
            format!("{name}\\n")
        );
    }
    assert!(fixture.join("nested/input.txt").is_file());
    assert!(!fixture.join("nested/mutated.txt").exists());
    assert_eq!(fs::read_dir(suite.root.join("tmp")).unwrap().count(), 0);
}

#[test]
fn unusable_tmpdir_does_not_prevent_staging_or_change_the_reference_environment() {
    let suite = Suite::new();
    let stale = suite.root.join("missing-temp-parent");
    fs::write(suite.root.join("payload"), b"fresh input").unwrap();
    let output = suite
        .command()
        .env("TMPDIR", &stale)
        .args([
            "check",
            "--format",
            "json",
            "--show-output",
            "--only",
            "clean-tmp",
            "--stdin",
            "payload",
            "--",
            "/bin/sh",
            "-c",
            "printf '%s|' \"$TMPDIR\"; cat",
        ])
        .output()
        .unwrap();
    let result = report(&output, 0);
    let baseline = format!("{}|fresh input", stale.display());
    assert_eq!(
        result["baseline"]["observation"]["stdout"]["preview"],
        baseline
    );
    assert_eq!(
        trial(&result, "repeat-baseline")["observation"]["stdout"]["preview"],
        baseline
    );
    let variant = trial(&result, "clean-tmp");
    assert_eq!(variant["status"], "diff");
    assert!(
        variant["observation"]["stdout"]["preview"]
            .as_str()
            .unwrap()
            .ends_with("/trial/tmp|fresh input")
    );
    assert!(!stale.exists());
}

#[test]
fn stdin_eof_uses_fresh_input_on_reference_and_closes_only_the_variant() {
    let suite = Suite::new();
    fs::write(suite.root.join("payload"), b"stdin payload\n").unwrap();
    let output = suite.check(
        &["--only", "stdin-eof", "--stdin", "payload", "--show-output"],
        r#"
        IFS= read -r line || exit 11
        printf '%s' "$line"
    "#,
    );
    let result = report(&output, 1);
    assert_eq!(
        result["baseline"]["observation"]["stdout"]["preview"],
        "stdin payload"
    );
    assert_eq!(
        trial(&result, "repeat-baseline")["observation"]["stdout"]["preview"],
        "stdin payload"
    );
    assert_eq!(
        trial(&result, "stdin-eof")["confirmation"]["termination"]["code"],
        11
    );
    assert_eq!(
        fs::read(suite.root.join("payload")).unwrap(),
        b"stdin payload\n"
    );

    fs::write(suite.root.join("payload"), []).unwrap();
    let output = suite.check(&["--only", "stdin-eof", "--stdin", "payload"], "cat");
    assert_eq!(
        trial(&report(&output, 3), "stdin-eof")["reason"],
        "prerequisite_missing"
    );
}

#[test]
fn environment_scenarios_change_the_declared_condition_independently() {
    let suite = Suite::new();
    let output = suite.check(&["--only", "clean-tmp,locale-c,timezone,no-color,minimal-env", "--show-output"], r#"
        if [ "${TMP:-}" != "" ]; then
            test "$TMPDIR" = "$TMP" && test "$TMP" = "$TEMP" && test -d "$TMP"
            test -z "$(ls -A "$TMP")" || exit 8
            touch "$TMP/staged"
        fi
        printf '%s/%s/%s/%s/%s' "${TMP##*/}" "${LC_ALL:-}" "${TZ:-}" "${NO_COLOR:-}" "${EXTRA_FOR_TEST:-}"
    "#);
    let result = report(&output, 0);
    assert_eq!(
        result["baseline"]["observation"]["stdout"]["preview"],
        "////present"
    );
    for (id, preview) in [
        ("clean-tmp", "tmp////present"),
        ("locale-c", "/C///present"),
        ("timezone", "//UTC+12//present"),
        ("no-color", "///1/present"),
        ("minimal-env", "////"),
    ] {
        let row = trial(&result, id);
        assert_eq!(row["status"], "diff");
        assert_eq!(row["observation"]["stdout"]["preview"], preview);
    }
}

#[test]
fn fixture_rejects_special_files_and_artifacts_cannot_escape() {
    let suite = Suite::new();
    let fixture = suite.fixture();
    let private = suite.root.join("private.txt");
    fs::write(&private, "outside fixture").unwrap();
    symlink(&private, fixture.join("link")).unwrap();
    let output = suite.check(&["--fixture", "fixture", "--only", "repeat-baseline"], ":");
    let result = report(&output, 2);
    assert!(
        result["baseline"]["detail"]
            .as_str()
            .unwrap()
            .contains("must be a regular file or directory")
    );
    fs::remove_file(fixture.join("link")).unwrap();
    let output = suite.check(
        &["--fixture", "fixture", "--artifact", "../private.txt"],
        ":",
    );
    assert_eq!(report(&output, 2)["baseline"]["status"], "error");
    let output = suite
        .command()
        .args([
            "check",
            "--format",
            "json",
            "--fixture",
            "fixture",
            "--only",
            "repeat-baseline",
            "--artifact",
            "output.txt",
            "--",
            "/bin/sh",
            "-c",
            "ln -s \"$1\" output.txt",
            "sh",
        ])
        .arg(&private)
        .output()
        .unwrap();
    let result = report(&output, 2);
    assert!(
        result["baseline"]["detail"]
            .as_str()
            .unwrap()
            .contains("open artifact")
    );
    assert_eq!(fs::read_to_string(private).unwrap(), "outside fixture");
    let output = suite.check(
        &[
            "--fixture",
            "fixture",
            "--artifact",
            "output",
            "--only",
            "repeat-baseline",
        ],
        "mkfifo output",
    );
    assert!(
        report(&output, 2)["baseline"]["detail"]
            .as_str()
            .unwrap()
            .contains("must be a regular file")
    );
}

#[test]
fn artifact_comparison_distinguishes_missing_files_from_empty_files() {
    let suite = Suite::new();
    suite.fixture();
    let output = suite.check(
        &[
            "--fixture",
            "fixture",
            "--artifact",
            "nested/output",
            "--only",
            "missing-home",
            "--expect",
            "artifacts=same",
        ],
        r#"
        if [ "${HOME+x}" = x ]; then : > nested/output; fi
    "#,
    );
    let result = report(&output, 1);
    let variant = trial(&result, "missing-home");
    assert_eq!(
        result["baseline"]["observation"]["artifacts"][0]["file"]["bytes"],
        0
    );
    assert!(variant["observation"]["artifacts"][0]["file"].is_null());
    assert_eq!(variant["violation"]["changed"], json!(["artifacts"]));
    assert!(!suite.root.join("fixture/nested/output").exists());
}

#[test]
fn saves_private_recipes_replays_confirmed_path_bug_and_checks_fixture_identity() {
    let suite = Suite::new();
    let fixture = suite.fixture();
    fs::write(fixture.join("input.txt"), "a private fixture value\n").unwrap();
    let recipe = suite.root.join("cases/path-spaces.json");
    let run_check = || {
        suite
            .command()
            .args([
                "check",
                "--format",
                "json",
                "--fixture",
                "fixture",
                "--only",
                "path-spaces",
                "--save-cases",
                "cases",
                "--",
                "/bin/sh",
            ])
            .arg(example("path-bug/check-input.sh"))
            .output()
            .unwrap()
    };
    let run_replay = || {
        suite
            .command()
            .args(["replay", "--format", "json"])
            .arg(&recipe)
            .output()
            .unwrap()
    };
    let checked = report(&run_check(), 1);
    assert_eq!(checked["cases"], json!(["cases/path-spaces.json"]));
    assert_eq!(
        trial(&checked, "path-spaces")["confirmation"]["termination"]["code"],
        7
    );
    let saved = fs::read(&recipe).unwrap();
    assert_eq!(
        fs::metadata(&recipe).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let contents = String::from_utf8(saved.clone()).unwrap();
    assert!(!contents.contains("private fixture value"));
    assert!(!contents.contains("EXTRA_FOR_TEST"));
    assert_eq!(report(&run_replay(), 1)["replay"], "reproduced");
    assert!(
        report(&run_check(), 2)["errors"][0]
            .as_str()
            .unwrap()
            .contains("save replay recipe")
    );
    assert_eq!(fs::read(&recipe).unwrap(), saved);
    fs::write(fixture.join("input.txt"), "changed\n").unwrap();
    let replayed = report(&run_replay(), 2);
    assert_eq!(replayed["replay"], "inconclusive");
    assert!(
        replayed["baseline"]["detail"]
            .as_str()
            .unwrap()
            .contains("input changed")
    );
}

#[test]
fn reported_case_paths_preserve_non_utf8_bytes_for_replay() {
    let suite = Suite::new();
    let check = |format, directory| {
        suite
            .command()
            .args([
                "check",
                "--format",
                format,
                "--only",
                "missing-home",
                "--save-cases",
            ])
            .arg(OsString::from_vec(directory))
            .args(["--", "/bin/sh", "-c", "test -n \"${HOME:-}\""])
            .output()
            .unwrap()
    };

    let output = check("json", b"cases-\xff".to_vec());
    let record = report(&output, 1);
    assert!(record["cases"].is_null());
    let paths: Vec<Vec<u8>> = serde_json::from_value(record["cases_unix_bytes"].clone()).unwrap();
    assert_eq!(paths, [b"cases-\xff/missing-home.json"]);
    let path = OsString::from_vec(paths.into_iter().next().unwrap());
    let replayed = suite
        .command()
        .args(["replay", "--format", "json"])
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(report(&replayed, 1)["replay"], "reproduced");

    let output = check("text", b"text-cases-\xff".to_vec());
    code(&output, 1);
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains(r"text-cases-\xFF/missing-home.json")
    );
}

#[test]
fn replay_distinguishes_fixed_bug_from_different_violation_and_preserves_native_bytes() {
    let suite = Suite::new();
    fs::write(suite.root.join("mode"), "exit 7").unwrap();
    let native = OsString::from_vec(b"native-\xff".to_vec());
    let output = suite
        .command()
        .args([
            "check",
            "--format",
            "json",
            "--save-cases",
            "cases",
            "--only",
            "missing-home",
            "--",
            "/bin/sh",
            "-c",
            "printf %s \"$1\"; if [ \"${HOME+x}\" != x ]; then . ./mode; fi",
            "sh",
        ])
        .arg(&native)
        .output()
        .unwrap();
    let result = report(&output, 1);
    let hash = result["baseline"]["observation"]["stdout"]["blake3"].clone();
    let replay = || {
        suite
            .command()
            .args(["replay", "--format", "json", "cases/missing-home.json"])
            .output()
            .unwrap()
    };
    assert_eq!(
        report(&replay(), 1)["baseline"]["observation"]["stdout"]["blake3"],
        hash
    );
    fs::write(suite.root.join("mode"), "exit 8").unwrap();
    assert_eq!(report(&replay(), 3)["replay"], "different_violation");
    fs::write(suite.root.join("mode"), "exit 0").unwrap();
    assert_eq!(report(&replay(), 0)["replay"], "not_reproduced");
}

#[test]
fn replay_rejects_unknown_versions_and_reports_strict_output_violations() {
    let suite = Suite::new();
    let output = suite.check(
        &[
            "--only",
            "missing-home",
            "--expect",
            "stdout=same",
            "--save-cases",
            "cases",
        ],
        r#"
        printf '%s' "${HOME+x}"
    "#,
    );
    assert_eq!(
        trial(&report(&output, 1), "missing-home")["violation"]["changed"],
        json!(["stdout"])
    );
    let replay = |recipe| {
        suite
            .command()
            .args(["replay", "--format", "json", recipe])
            .output()
            .unwrap()
    };
    assert_eq!(
        report(&replay("cases/missing-home.json"), 1)["replay"],
        "reproduced"
    );
    fs::write(
        suite.root.join("invalid.json"),
        br#"{"schema_version":"2"}"#,
    )
    .unwrap();
    let result = report(&replay("invalid.json"), 2);
    assert!(
        result["baseline"]["detail"]
            .as_str()
            .unwrap()
            .contains("unsupported replay schema version")
    );
}
