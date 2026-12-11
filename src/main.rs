//! hibbert: what is wrong with a stopped agent loop, and what the operator
//! wrote down to do about it.
//!
//!   hibbert diagnose [--json] [--jsonl] [RECORD|LOG|-]
//!   hibbert remedy [--config FILE] [--run] [--cause CAUSE] [--workdir DIR]
//!                  [--even-in-shadow] [--json] [RECORD|LOG|-]
//!   hibbert causes [--json]
//!
//! A supervisor ends a loop that makes no progress and writes a break
//! record (BREAK-RECORD.md). hibbert reads that record. It does not watch
//! loops and it stops none.

mod causes;
mod record;
mod remedy;

use record::Record;
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
usage: hibbert diagnose [--json] [--jsonl] [RECORD|LOG|-]
       hibbert remedy [--config FILE] [--run] [--cause CAUSE] [--workdir DIR]
                      [--even-in-shadow] [--json] [RECORD|LOG|-]
       hibbert causes [--json]
       hibbert --version

diagnose  names the cause of a break from a break record (one JSON object,
          BREAK-RECORD.md) or from an event log that holds a break (JSON
          lines); stdin when no file or `-` is given. The cause is one of a
          fixed list (hibbert causes) or `unknown`, with the lines that
          support it. Fixed patterns, no model: the same record gives the
          same answer
          --json    one JSON object instead of text
          --jsonl   the input holds one break record per line; one JSON
                    object per record is printed (always exit status 0)
remedy    diagnoses, then looks up the command the operator wrote down for
          that cause. Without --run it only says what would run. No remedy
          exists for `unknown`, and none runs for a record of shadow mode
          --config FILE     the remedies (default: $HIBBERT_CONFIG, else
                            .hibbert.json in the working directory)
          --run             run the remedy (sh -c, in the working directory,
                            the record on stdin)
          --cause CAUSE     the operator names the cause; the diagnosis is
                            reported and not used
          --workdir DIR     where the remedy runs (default: the current
                            directory)
          --even-in-shadow  run for a shadow-mode record too
          --json            one JSON object instead of text
causes    the list of causes and how each is recognised

exit status
  diagnose  0 a cause is named, 1 unknown, 2 usage error or unreadable input
  remedy    0 the remedy ran and succeeded (without --run: one is configured
            for the cause), 1 nothing to run (unknown cause, no remedy for
            it, shadow mode), 2 usage or configuration error, 3 the remedy
            failed or ran into its time limit";

fn usage(m: &str) -> ExitCode {
    eprintln!("hibbert: {m}\n\n{USAGE}");
    ExitCode::from(2)
}

fn fail(m: &str) -> ExitCode {
    eprintln!("hibbert: {m}");
    ExitCode::from(2)
}

fn read_input(file: Option<&str>) -> Result<String, String> {
    match file {
        None | Some("-") => {
            let mut s = String::new();
            io::stdin()
                .read_to_string(&mut s)
                .map_err(|e| format!("stdin: {e}"))?;
            Ok(s)
        }
        Some(f) => std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}")),
    }
}

fn print_lines(lines: &[String]) {
    let mut out = io::stdout().lock();
    for l in lines {
        let _ = writeln!(out, "{l}");
    }
}

fn cmd_diagnose(args: impl Iterator<Item = String>) -> ExitCode {
    let (mut json, mut jsonl, mut file) = (false, false, None);
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            "--jsonl" => jsonl = true,
            "-" => file = Some(a),
            s if s.starts_with('-') => return usage(&format!("unknown option: {s}")),
            _ if file.is_some() => return usage("more than one input"),
            _ => file = Some(a),
        }
    }
    let input = match read_input(file.as_deref()) {
        Ok(t) => t,
        Err(e) => return fail(&e),
    };
    if jsonl {
        let mut out = io::stdout().lock();
        for (n, line) in input.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let record = serde_json::from_str::<Value>(line)
                .map_err(|e| e.to_string())
                .and_then(|v| Record::from_record(&v));
            match record {
                Ok(r) => {
                    let _ = writeln!(out, "{}", causes::to_json(&r, &causes::diagnose(&r)));
                }
                Err(e) => return fail(&format!("line {}: {e}", n + 1)),
            }
        }
        return ExitCode::SUCCESS;
    }
    let record = match Record::parse(&input) {
        Ok(r) => r,
        Err(e) => return fail(&e),
    };
    let d = causes::diagnose(&record);
    if json {
        println!("{}", causes::to_json(&record, &d));
    } else {
        print_lines(&causes::to_text(&d));
    }
    ExitCode::from(u8::from(d.cause == causes::UNKNOWN))
}

fn cmd_remedy(mut args: impl Iterator<Item = String>) -> ExitCode {
    let (mut json, mut run, mut even_in_shadow) = (false, false, false);
    let (mut config, mut workdir, mut cause, mut file) = (None, None, None, None);
    while let Some(a) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--json" => json = true,
            "--run" => run = true,
            "--even-in-shadow" => even_in_shadow = true,
            "--config" => match value("--config") {
                Ok(v) => config = Some(PathBuf::from(v)),
                Err(e) => return usage(&e),
            },
            "--workdir" => match value("--workdir") {
                Ok(v) => workdir = Some(PathBuf::from(v)),
                Err(e) => return usage(&e),
            },
            "--cause" => match value("--cause") {
                Ok(v) => cause = Some(v),
                Err(e) => return usage(&e),
            },
            "-" => file = Some(a),
            s if s.starts_with('-') => return usage(&format!("unknown option: {s}")),
            _ if file.is_some() => return usage("more than one input"),
            _ => file = Some(a),
        }
    }
    if let Some(c) = &cause {
        if causes::cause(c).is_none() {
            return usage(&format!(
                "--cause: `{c}` is not in the list (hibbert causes)"
            ));
        }
    }
    let workdir = workdir.unwrap_or_else(|| PathBuf::from("."));
    if !workdir.is_dir() {
        return fail(&format!(
            "--workdir: {} is not a directory",
            workdir.display()
        ));
    }
    let explicit = config.is_some() || std::env::var_os("HIBBERT_CONFIG").is_some();
    let config = config
        .or_else(|| std::env::var_os("HIBBERT_CONFIG").map(PathBuf::from))
        .unwrap_or_else(|| workdir.join(remedy::DEFAULT_CONFIG));
    // No configuration at the default place means: nothing is configured.
    let remedies = match std::fs::read_to_string(&config) {
        Ok(t) => match remedy::parse_config(&t) {
            Ok(r) => r,
            Err(e) => return fail(&format!("{}: {e}", config.display())),
        },
        Err(e) if explicit => return fail(&format!("{}: {e}", config.display())),
        Err(_) => Vec::new(),
    };
    let input = match read_input(file.as_deref()) {
        Ok(t) => t,
        Err(e) => return fail(&e),
    };
    let record = match Record::parse(&input) {
        Ok(r) => r,
        Err(e) => return fail(&e),
    };
    let d = causes::diagnose(&record);
    let opt = remedy::Options {
        config,
        workdir,
        run,
        cause,
        even_in_shadow,
        record_path: file.filter(|f| f != "-").and_then(|f| {
            std::fs::canonicalize(&f)
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        }),
    };
    let outcome = remedy::act(&record, &input, &d, &remedies, &opt);
    if json {
        println!("{}", outcome.json);
    } else {
        print_lines(&outcome.text);
    }
    ExitCode::from(outcome.status)
}

fn cmd_causes(args: impl Iterator<Item = String>) -> ExitCode {
    let mut json = false;
    for a in args {
        match a.as_str() {
            "--json" => json = true,
            s => return usage(&format!("unknown option: {s}")),
        }
    }
    if json {
        let list: Vec<Value> = causes::CAUSES
            .iter()
            .map(|c| {
                json!({"cause": c.id, "description": c.description,
                       "recognised_by": c.recognised_by, "helps": c.helps})
            })
            .collect();
        println!(
            "{}",
            json!({"hibbert": env!("CARGO_PKG_VERSION"),
                   "causes_version": causes::CAUSES_VERSION, "causes": list})
        );
    } else {
        let mut lines = vec![format!("causes, version {}:", causes::CAUSES_VERSION)];
        for c in causes::CAUSES {
            lines.push(format!("{}: {}", c.id, c.description));
            lines.push(format!("  recognised by: {}", c.recognised_by));
            lines.push(format!("  what helps: {}", c.helps));
        }
        lines.push(
            "unknown: none of these is shown, or more than one is. No remedy runs.".to_string(),
        );
        print_lines(&lines);
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("diagnose") => cmd_diagnose(args),
        Some("remedy") => cmd_remedy(args),
        Some("causes") => cmd_causes(args),
        Some("--version" | "-V") => {
            println!(
                "hibbert {} (causes {}, break record {})",
                env!("CARGO_PKG_VERSION"),
                causes::CAUSES_VERSION,
                record::VERSION
            );
            ExitCode::SUCCESS
        }
        Some("--help" | "-h" | "help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => usage(&format!("unknown command: {other}")),
        None => usage("no command given"),
    }
}
