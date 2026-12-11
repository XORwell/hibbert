//! `hibbert remedy`: the operator's command for a diagnosed cause.
//!
//! Nothing runs unless the operator wrote a remedy for the cause into a
//! configuration file, and unless `--run` is given: without it the answer
//! says what would run. No remedy exists for `unknown`.
//!
//! Configuration (JSON):
//!
//! ```json
//! {"version": 1,
//!  "remedies": {
//!    "missing_secret": {"run": "ops/put-secret.sh",
//!                       "description": "Set BILLING_API_KEY from the vault.",
//!                       "tell": "BILLING_API_KEY is now set; read it from the environment.",
//!                       "timeout_s": 120},
//!    "no_network": "ops/fetch-data.sh"}}
//! ```

use crate::causes::{self, Diagnosis, UNKNOWN};
use crate::record::Record;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const CONFIG_VERSION: i64 = 1;
pub const DEFAULT_CONFIG: &str = ".hibbert.json";
const DEFAULT_TIMEOUT_S: u64 = 300;

#[derive(Debug, Clone, PartialEq)]
pub struct Remedy {
    pub cause: String,
    pub run: String,
    pub description: String,
    pub tell: String,
    pub timeout_s: u64,
}

/// The remedies of a configuration text. A cause that is not in the list, a
/// remedy for `unknown` or an entry without a command is an error: a
/// misspelt cause would otherwise never run without a word.
pub fn parse_config(text: &str) -> Result<Vec<Remedy>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let o = v.as_object().ok_or("not a JSON object")?;
    match o.get("version").and_then(Value::as_i64) {
        Some(CONFIG_VERSION) => {}
        _ => return Err(format!("`version` has to be {CONFIG_VERSION}")),
    }
    for k in o.keys() {
        if k != "version" && k != "remedies" {
            return Err(format!("unknown key `{k}`"));
        }
    }
    let Some(remedies) = o.get("remedies") else {
        return Ok(Vec::new());
    };
    let remedies = remedies.as_object().ok_or("`remedies` is not an object")?;
    let mut out = Vec::new();
    for (cause, r) in remedies {
        if causes::cause(cause).is_none() {
            let known: Vec<&str> = causes::CAUSES.iter().map(|c| c.id).collect();
            return Err(format!(
                "`{cause}` is not a cause a remedy can be written for (causes: {})",
                known.join(", ")
            ));
        }
        let text = |k: &str| {
            r.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let (run, description, tell, timeout_s) = match r {
            Value::String(s) => (s.clone(), String::new(), String::new(), DEFAULT_TIMEOUT_S),
            Value::Object(m) => {
                for k in m.keys() {
                    if !["run", "description", "tell", "timeout_s"].contains(&k.as_str()) {
                        return Err(format!("remedy `{cause}`: unknown key `{k}`"));
                    }
                }
                let timeout = match m.get("timeout_s") {
                    None => DEFAULT_TIMEOUT_S,
                    Some(t) => t.as_u64().filter(|t| *t > 0).ok_or(format!(
                        "remedy `{cause}`: `timeout_s` is not a positive number"
                    ))?,
                };
                (text("run"), text("description"), text("tell"), timeout)
            }
            _ => {
                return Err(format!(
                    "remedy `{cause}` is neither a command nor an object"
                ))
            }
        };
        if run.trim().is_empty() {
            return Err(format!("remedy `{cause}` has no `run` command"));
        }
        out.push(Remedy {
            cause: cause.clone(),
            run,
            description,
            tell,
            timeout_s,
        });
    }
    Ok(out)
}

/// What the resumed loop is told after a remedy ran.
pub fn note(r: &Remedy) -> String {
    let did = if r.description.is_empty() {
        format!("ran the remedy for the cause `{}`.", r.cause)
    } else {
        r.description.clone()
    };
    let tell = if r.tell.is_empty() {
        String::new()
    } else {
        format!(" {}", r.tell)
    };
    format!(
        "An earlier run of this loop was stopped because it made no progress. Since then the operator of the loop has done this: {did}{tell}\n\nContinue with the task; do not repeat what led to the stop."
    )
}

fn tail_chars(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}

pub struct Ran {
    pub exit: i32,
    pub timed_out: bool,
    pub duration_ms: u128,
    pub output_tail: String,
}

/// Run a remedy with `sh -c` in `workdir`, the break record on stdin.
pub fn run(r: &Remedy, workdir: &Path, record_text: &str, env: &[(&str, String)]) -> Ran {
    let start = Instant::now();
    let failed = |m: String| Ran {
        exit: 127,
        timed_out: false,
        duration_ms: 0,
        output_tail: m,
    };
    let mut cmd = Command::new("sh");
    // stderr joins stdout, so the tail is in the order the command wrote it
    cmd.arg("-c")
        .arg(format!("exec 2>&1\n{}", r.run))
        .current_dir(workdir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return failed(format!("the remedy could not be started: {e}")),
    };
    if let Some(mut stdin) = child.stdin.take() {
        // A remedy that does not read its stdin closes the pipe: not an error.
        let _ = stdin.write_all(record_text.as_bytes());
    }
    let (tx, rx) = mpsc::channel();
    if let Some(mut out) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
        });
    }
    let limit = Duration::from_secs(r.timeout_s);
    let (exit, timed_out) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (status.code().unwrap_or(1), false),
            Ok(None) if start.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                break (124, true);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break (1, false),
        }
    };
    // After a kill a grandchild may still hold the pipe: do not wait for it.
    let wait = if timed_out {
        Duration::from_millis(200)
    } else {
        Duration::from_secs(5)
    };
    let output = rx.recv_timeout(wait).unwrap_or_default();
    Ran {
        exit,
        timed_out,
        duration_ms: start.elapsed().as_millis(),
        output_tail: tail_chars(output.trim_end(), 2000),
    }
}

pub struct Options {
    pub config: PathBuf,
    pub workdir: PathBuf,
    /// Run the remedy; without it only say what would run.
    pub run: bool,
    /// The operator names the cause; the diagnosis is reported, not used.
    pub cause: Option<String>,
    pub even_in_shadow: bool,
    /// Path of the record when it was read from a file.
    pub record_path: Option<String>,
}

pub struct Outcome {
    pub json: Value,
    pub text: Vec<String>,
    /// 0 a remedy ran and succeeded (or, dry, would run); 1 nothing to run;
    /// 3 the remedy failed.
    pub status: u8,
}

pub fn act(
    record: &Record,
    record_text: &str,
    d: &Diagnosis,
    remedies: &[Remedy],
    opt: &Options,
) -> Outcome {
    let cause = opt.cause.as_deref().unwrap_or(d.cause);
    let remedy = remedies.iter().find(|r| r.cause == cause);
    let shadow = record.mode == "shadow" && !opt.even_in_shadow;
    let skipped = if cause == UNKNOWN {
        Some("unknown_cause")
    } else if remedy.is_none() {
        Some("no_remedy")
    } else if opt.run && shadow {
        Some("shadow")
    } else {
        None
    };
    let mut text = causes::to_text(d);
    if let Some(c) = &opt.cause {
        text.push(format!("cause given by the operator: {c}"));
    }
    let mut ran = None;
    if let (Some(r), None, true) = (remedy, skipped, opt.run) {
        let mut env = vec![
            ("HIBBERT_CAUSE", cause.to_string()),
            ("HIBBERT_DIAGNOSED", d.cause.to_string()),
            (
                "HIBBERT_BASIS",
                d.basis.map_or(String::new(), |b| b.name().to_string()),
            ),
        ];
        if let Some(p) = &opt.record_path {
            env.push(("HIBBERT_RECORD", p.clone()));
        }
        ran = Some(run(r, &opt.workdir, record_text, &env));
    }
    let applied = ran.as_ref().is_some_and(|r| r.exit == 0);
    match (remedy, skipped) {
        (_, Some("unknown_cause")) => {
            text.push("REMEDY none: no remedy is run for an unknown cause".into())
        }
        (_, Some("no_remedy")) => text.push(format!(
            "REMEDY none: {} holds no remedy for `{cause}`",
            opt.config.display()
        )),
        (Some(r), Some(_)) => text.push(format!(
            "REMEDY not run: the record is of shadow mode, the loop was not stopped (would run: {})",
            r.run
        )),
        (Some(r), None) => match &ran {
            None => text.push(format!(
                "REMEDY for `{cause}` (not run, --run runs it): {}",
                r.run
            )),
            Some(x) => {
                text.push(format!(
                    "REMEDY for `{cause}` {}: {}",
                    if x.timed_out {
                        format!("cut off after {} s", r.timeout_s)
                    } else if x.exit == 0 {
                        "ran".to_string()
                    } else {
                        format!("failed with exit status {}", x.exit)
                    },
                    r.run
                ));
                if !x.output_tail.is_empty() {
                    text.extend(x.output_tail.lines().map(|l| format!("  | {l}")));
                }
            }
        },
        // without a remedy one of the first two arms holds
        (None, _) => {}
    }
    let status = if skipped.is_some() {
        1
    } else if opt.run && !applied {
        3
    } else {
        0
    };
    let json = json!({
        "hibbert": env!("CARGO_PKG_VERSION"),
        "diagnosed": d.cause,
        "cause": cause,
        "given": opt.cause.is_some(),
        "configured": remedy.is_some(),
        "dry_run": !opt.run,
        "skipped": skipped,
        "applied": applied,
        "remedy": remedy.map(|r| json!({
            "run": r.run, "description": r.description, "tell": r.tell, "timeout_s": r.timeout_s,
        })),
        "ran": ran.as_ref().map(|x| json!({
            "exit": x.exit, "timed_out": x.timed_out, "duration_ms": x.duration_ms as u64,
            "output_tail": x.output_tail,
        })),
        "note": remedy.filter(|_| applied).map(note),
        "diagnosis": causes::to_json(record, d),
    });
    Outcome { json, text, status }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_forms() {
        let r = parse_config(
            r#"{"version": 1, "remedies": {
                "missing_secret": {"run": "a.sh", "description": "D.", "tell": "T.", "timeout_s": 5},
                "no_network": "b.sh"}}"#,
        )
        .unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].run.as_str(), r[0].timeout_s), ("a.sh", 5));
        assert_eq!(
            (r[1].cause.as_str(), r[1].run.as_str(), r[1].timeout_s),
            ("no_network", "b.sh", DEFAULT_TIMEOUT_S)
        );
        assert_eq!(parse_config(r#"{"version": 1}"#).unwrap(), Vec::new());
    }

    #[test]
    fn config_errors() {
        for (text, want) in [
            ("{", "not JSON"),
            (r#"{"remedies": {}}"#, "`version`"),
            (r#"{"version": 1, "remedy": {}}"#, "unknown key"),
            (
                r#"{"version": 1, "remedies": {"mising_secret": "x"}}"#,
                "not a cause",
            ),
            (
                r#"{"version": 1, "remedies": {"unknown": "x"}}"#,
                "not a cause",
            ),
            (
                r#"{"version": 1, "remedies": {"no_network": {"description": "x"}}}"#,
                "no `run`",
            ),
            (
                r#"{"version": 1, "remedies": {"no_network": {"run": "x", "runs": 1}}}"#,
                "unknown key",
            ),
            (
                r#"{"version": 1, "remedies": {"no_network": {"run": "x", "timeout_s": 0}}}"#,
                "timeout_s",
            ),
        ] {
            let e = parse_config(text).unwrap_err();
            assert!(e.contains(want), "{text}: {e}");
        }
    }

    #[test]
    fn note_text() {
        let r = Remedy {
            cause: "no_network".into(),
            run: "x".into(),
            description: "Put the file in place.".into(),
            tell: "It is in data/.".into(),
            timeout_s: 1,
        };
        assert!(note(&r).contains("has done this: Put the file in place. It is in data/.\n\n"));
    }

    #[test]
    fn run_reports_exit_output_and_timeout() {
        let dir = std::env::temp_dir();
        let mut r = Remedy {
            cause: "no_network".into(),
            run: "cat; echo to-stderr >&2; echo $HIBBERT_CAUSE; exit 4".into(),
            description: String::new(),
            tell: String::new(),
            timeout_s: 10,
        };
        let x = run(
            &r,
            &dir,
            "RECORD\n",
            &[("HIBBERT_CAUSE", "no_network".into())],
        );
        assert_eq!((x.exit, x.timed_out), (4, false));
        assert_eq!(x.output_tail, "RECORD\nto-stderr\nno_network");
        r.run = "sleep 5".into();
        r.timeout_s = 1;
        let x = run(&r, &dir, "", &[]);
        assert_eq!((x.exit, x.timed_out), (124, true));
    }
}
