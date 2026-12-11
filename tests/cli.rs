//! The command line, on the fixture records (synthetic, fixtures/).

use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

struct Out {
    status: i32,
    stdout: String,
    stderr: String,
}

fn run_in(dir: Option<&Path>, args: &[&str], stdin: Option<&str>) -> Out {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hibbert"));
    cmd.args(args)
        .env_remove("HIBBERT_CONFIG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    let mut child = cmd.spawn().expect("hibbert starts");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.unwrap_or("").as_bytes())
        .unwrap();
    let o = child.wait_with_output().unwrap();
    Out {
        status: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn run(args: &[&str]) -> Out {
    run_in(None, args, None)
}

fn json(o: &Out) -> Value {
    serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", o.stdout))
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hibbert-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn every_fixture_cause() {
    for (file, cause, basis) in [
        ("missing-secret", "missing_secret", "check"),
        ("missing-dependency", "missing_dependency", "check"),
        ("no-network", "no_network", "message"),
        ("opaque-check", "opaque_check", "structure"),
        ("contradiction", "contradiction", "message"),
    ] {
        let f = fixture(&format!("{file}.break.json"));
        let o = run(&["diagnose", "--json", f.to_str().unwrap()]);
        assert_eq!(o.status, 0, "{file}: {}", o.stderr);
        let v = json(&o);
        assert_eq!(v["cause"], cause, "{file}");
        assert_eq!(v["basis"], basis, "{file}");
        assert!(v["reason"].is_null());
        assert!(!v["evidence"].as_array().unwrap().is_empty());
        assert_eq!(v["run_id"], format!("fixture-{file}"));
    }
}

#[test]
fn unknown_is_an_answer_with_status_1() {
    let f = fixture("unknown.break.json");
    let o = run(&["diagnose", "--json", f.to_str().unwrap()]);
    assert_eq!(o.status, 1);
    let v = json(&o);
    assert_eq!(
        (&v["cause"], &v["reason"]),
        (&"unknown".into(), &"no_evidence".into())
    );
    assert!(v["basis"].is_null() && v["helps"].is_null());

    let f = fixture("ambiguous.break.json");
    let o = run(&["diagnose", "--json", f.to_str().unwrap()]);
    assert_eq!(o.status, 1);
    let v = json(&o);
    assert_eq!(v["reason"], "ambiguous");
    assert_eq!(
        v["also"],
        serde_json::json!(["missing_secret", "missing_dependency"])
    );

    // the check passed: its output is no evidence of a failure
    let f = fixture("external-passing.break.json");
    assert_eq!(run(&["diagnose", f.to_str().unwrap()]).status, 1);
}

#[test]
fn text_output_names_cause_and_evidence() {
    let f = fixture("missing-secret.break.json");
    let o = run(&["diagnose", f.to_str().unwrap()]);
    assert_eq!(o.status, 0);
    let first = o.stdout.lines().next().unwrap();
    assert!(
        first.starts_with("CAUSE missing_secret (from the check): "),
        "{first}"
    );
    assert!(o.stdout.contains(
        "  missing_secret [check] secret_var_unset: raise RuntimeError(\"BILLING_API_KEY is not set\")"
    ));
    assert!(o.stdout.contains("what helps: "));

    let f = fixture("unknown.break.json");
    let o = run(&["diagnose", f.to_str().unwrap()]);
    assert!(o.stdout.starts_with("CAUSE unknown: "), "{}", o.stdout);
}

#[test]
fn stdin_and_event_log_give_the_same_answer_as_the_record() {
    let text = std::fs::read_to_string(fixture("missing-secret.break.json")).unwrap();
    let a = json(&run_in(None, &["diagnose", "--json", "-"], Some(&text)));
    let b = json(&run_in(None, &["diagnose", "--json"], Some(&text)));
    assert_eq!(a, b);
    let log = fixture("loop.jsonl");
    let c = json(&run(&["diagnose", "--json", log.to_str().unwrap()]));
    assert_eq!(c["run_id"], "fixture-log");
    for k in ["cause", "basis", "evidence", "also", "iteration", "guard"] {
        assert_eq!(a[k], c[k], "{k}");
    }
}

#[test]
fn jsonl_reads_one_record_per_line() {
    let mut input = String::new();
    for f in ["missing-secret", "unknown", "opaque-check"] {
        let v: Value = serde_json::from_str(
            &std::fs::read_to_string(fixture(&format!("{f}.break.json"))).unwrap(),
        )
        .unwrap();
        input.push_str(&format!("{v}\n"));
    }
    let o = run_in(None, &["diagnose", "--jsonl", "-"], Some(&input));
    assert_eq!(o.status, 0);
    let causes: Vec<String> = o
        .stdout
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["cause"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(causes, ["missing_secret", "unknown", "opaque_check"]);
}

#[test]
fn unreadable_input_is_status_2() {
    assert_eq!(run(&["diagnose", "/nonexistent/record.json"]).status, 2);
    assert_eq!(run_in(None, &["diagnose"], Some("not json")).status, 2);
    assert_eq!(
        run_in(None, &["diagnose"], Some("{\"version\": 9}")).status,
        2
    );
    assert_eq!(run(&["diagnose", "--nope"]).status, 2);
    assert_eq!(run(&["frobnicate"]).status, 2);
    assert_eq!(run(&[]).status, 2);
}

#[test]
fn causes_lists_the_five() {
    let v = json(&run(&["causes", "--json"]));
    let ids: Vec<&str> = v["causes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["cause"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "missing_secret",
            "missing_dependency",
            "no_network",
            "opaque_check",
            "contradiction"
        ]
    );
    let o = run(&["causes"]);
    assert!(o.stdout.contains("unknown: "));
}

#[test]
fn remedy_does_nothing_unless_configured() {
    let dir = tmp("unconfigured");
    let f = fixture("missing-secret.break.json");
    // no .hibbert.json in the working directory
    let o = run_in(
        Some(&dir),
        &["remedy", "--run", "--json", f.to_str().unwrap()],
        None,
    );
    assert_eq!(o.status, 1, "{}", o.stderr);
    let v = json(&o);
    assert_eq!(v["diagnosed"], "missing_secret");
    assert_eq!(v["configured"], false);
    assert_eq!(v["skipped"], "no_remedy");
    assert_eq!(v["applied"], false);
    assert!(v["ran"].is_null() && v["note"].is_null());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn remedy_is_dry_without_run() {
    let dir = tmp("dry");
    let f = fixture("missing-secret.break.json");
    let cfg = fixture("remedies.json");
    let args = [
        "remedy",
        "--config",
        cfg.to_str().unwrap(),
        f.to_str().unwrap(),
    ];
    let o = run_in(Some(&dir), &args, None);
    assert_eq!(o.status, 0, "{}", o.stderr);
    assert!(o
        .stdout
        .contains("REMEDY for `missing_secret` (not run, --run runs it): echo BILLING_API_KEY=k"));
    assert!(!dir.join("operator.env").exists());
    let v = json(&run_in(
        Some(&dir),
        &[&args[..], &["--json"]].concat(),
        None,
    ));
    assert_eq!(
        (&v["dry_run"], &v["applied"], &v["configured"]),
        (&true.into(), &false.into(), &true.into())
    );
    assert!(v["ran"].is_null());
}

#[test]
fn remedy_runs_the_command_for_the_diagnosed_cause() {
    let dir = tmp("run");
    let f = fixture("missing-secret.break.json");
    let cfg = fixture("remedies.json");
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--json",
            "--config",
            cfg.to_str().unwrap(),
            f.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(o.status, 0, "{}", o.stderr);
    let v = json(&o);
    assert_eq!(v["applied"], true);
    assert_eq!(v["cause"], "missing_secret");
    assert_eq!(v["ran"]["exit"], 0);
    assert_eq!(v["ran"]["output_tail"], "put the secret for missing_secret");
    assert!(v["note"]
        .as_str()
        .unwrap()
        .contains("has done this: Set BILLING_API_KEY from the vault. BILLING_API_KEY is now set"));
    assert_eq!(
        std::fs::read_to_string(dir.join("operator.env")).unwrap(),
        "BILLING_API_KEY=k\n"
    );
}

#[test]
fn remedy_workdir_and_default_config() {
    let dir = tmp("workdir");
    std::fs::copy(fixture("remedies.json"), dir.join(".hibbert.json")).unwrap();
    let text = std::fs::read_to_string(fixture("missing-secret.break.json")).unwrap();
    let o = run_in(
        None,
        &["remedy", "--run", "--workdir", dir.to_str().unwrap(), "-"],
        Some(&text),
    );
    assert_eq!(o.status, 0, "{}", o.stderr);
    assert!(o.stdout.contains("REMEDY for `missing_secret` ran: "));
    assert!(dir.join("operator.env").exists());
}

#[test]
fn no_remedy_for_unknown_or_shadow() {
    let dir = tmp("skips");
    let cfg = fixture("remedies.json");
    let cfg = cfg.to_str().unwrap();
    let f = fixture("unknown.break.json");
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--json",
            "--config",
            cfg,
            f.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(
        (o.status, json(&o)["skipped"].as_str()),
        (1, Some("unknown_cause"))
    );
    // two causes shown: nothing runs
    let f = fixture("ambiguous.break.json");
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--json",
            "--config",
            cfg,
            f.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(
        (o.status, json(&o)["skipped"].as_str()),
        (1, Some("unknown_cause"))
    );
    // shadow mode: the loop was not stopped
    let f = fixture("shadow.break.json");
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--json",
            "--config",
            cfg,
            f.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(
        (o.status, json(&o)["skipped"].as_str()),
        (1, Some("shadow"))
    );
    assert!(!dir.join("operator.env").exists());
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--even-in-shadow",
            "--json",
            "--config",
            cfg,
            f.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!((o.status, json(&o)["applied"].as_bool()), (0, Some(true)));
}

#[test]
fn a_failing_remedy_is_status_3() {
    let dir = tmp("fails");
    let cfg = fixture("remedies.json");
    let cfg = cfg.to_str().unwrap();
    let f = fixture("no-network.break.json");
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--json",
            "--config",
            cfg,
            f.to_str().unwrap(),
        ],
        None,
    );
    let v = json(&o);
    assert_eq!(o.status, 3);
    assert_eq!(
        (v["ran"]["exit"].as_i64(), v["applied"].as_bool()),
        (Some(7), Some(false))
    );
    assert!(v["note"].is_null());
    // the time limit of the remedy
    let f = fixture("missing-dependency.break.json");
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--json",
            "--config",
            cfg,
            f.to_str().unwrap(),
        ],
        None,
    );
    let v = json(&o);
    assert_eq!(o.status, 3);
    assert_eq!(v["ran"]["timed_out"], true);
}

#[test]
fn the_operator_can_name_the_cause() {
    let dir = tmp("given");
    let cfg = fixture("remedies.json");
    let f = fixture("unknown.break.json");
    let o = run_in(
        Some(&dir),
        &[
            "remedy",
            "--run",
            "--json",
            "--cause",
            "missing_secret",
            "--config",
            cfg.to_str().unwrap(),
            f.to_str().unwrap(),
        ],
        None,
    );
    let v = json(&o);
    assert_eq!(o.status, 0, "{}", o.stderr);
    assert_eq!(
        (
            v["diagnosed"].as_str(),
            v["cause"].as_str(),
            v["given"].as_bool()
        ),
        (Some("unknown"), Some("missing_secret"), Some(true))
    );
    let o = run(&["remedy", "--cause", "nonsense", f.to_str().unwrap()]);
    assert_eq!(o.status, 2);
}

#[test]
fn a_broken_configuration_is_status_2() {
    let dir = tmp("badcfg");
    let f = fixture("missing-secret.break.json");
    std::fs::write(
        dir.join(".hibbert.json"),
        r#"{"version": 1, "remedies": {"mising_secret": "x"}}"#,
    )
    .unwrap();
    let o = run_in(Some(&dir), &["remedy", f.to_str().unwrap()], None);
    assert_eq!(o.status, 2);
    assert!(o.stderr.contains("not a cause"), "{}", o.stderr);
    // a configuration that was asked for has to exist
    let o = run(&[
        "remedy",
        "--config",
        "/nonexistent/h.json",
        f.to_str().unwrap(),
    ]);
    assert_eq!(o.status, 2);
}
