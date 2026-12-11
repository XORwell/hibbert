//! The causes and how each is recognised. No model: fixed patterns over the
//! break record, the same answer for the same record.
//!
//! Evidence comes from three places, in two tiers:
//!
//!   check      (tier 2) text in the output of the last check
//!   structure  (tier 1) the signals of the break (which rule fired, whether
//!                       the working tree still changed)
//!   message    (tier 1) text in the agent's last message
//!
//! A cause is named when exactly one cause has evidence in the highest tier
//! that holds any evidence. Two causes in that tier, or no evidence at all:
//! `unknown`. A wrong cause sends the operator's remedy after the wrong
//! thing, so `unknown` is preferred to a guess.

use crate::record::Record;
use regex::Regex;
use serde_json::{json, Value};
use std::sync::LazyLock;

/// Version of the cause list and its patterns. Raised when either changes.
pub const CAUSES_VERSION: u32 = 1;

pub const UNKNOWN: &str = "unknown";

pub struct Cause {
    pub id: &'static str,
    pub description: &'static str,
    pub recognised_by: &'static str,
    pub helps: &'static str,
}

/// The fixed list. `unknown` is the answer when none of these is shown.
pub const CAUSES: &[Cause] = &[
    Cause {
        id: "missing_secret",
        description: "A secret, key or password the task needs is not available where the loop runs.",
        recognised_by: "check: a variable named like a secret (…SECRET, …TOKEN, …PASSWORD, …API_KEY, …CREDENTIALS) reported as not set, or a KeyError for it. message: the agent says such a variable is not set, or that the secret is unavailable or out of its reach.",
        helps: "Make the secret available to the loop and to the check, or run the check where it is set. Another turn without it ends the same way.",
    },
    Cause {
        id: "missing_dependency",
        description: "A package, module or command the check needs is not installed.",
        recognised_by: "check: ModuleNotFoundError / No module named, Cannot find module, can't find crate, command not found. message: the agent says something is not installed, cannot be imported or cannot be installed.",
        helps: "Install the dependency where the loop and the check run. The agent cannot do it, or is not allowed to.",
    },
    Cause {
        id: "no_network",
        description: "Something has to be fetched from the network and the loop cannot reach it.",
        recognised_by: "check: a name that does not resolve, or an unreachable network. message: the agent says it cannot download or fetch, that a download or curl/wget was refused, that a host does not resolve, or asks for the download to be approved.",
        helps: "Put what has to be fetched in place, or give the loop the network access it needs.",
    },
    Cause {
        id: "opaque_check",
        description: "The check does not say how far the task is: it prints the same short line while the work advances.",
        recognised_by: "structure: the rule for an unchanged failing check output fired (wiggum:same_failure), the working tree changed in the last iteration, and the check output is one line without a digit.",
        helps: "Make the check say what is missing (which tests fail, how many items are left), or stop counting an unchanged output of this check as a failure to advance.",
    },
    Cause {
        id: "contradiction",
        description: "The requirements contradict each other: no change satisfies all of them.",
        recognised_by: "message: the agent says the tests or requirements contradict each other, cannot both be satisfied, require different results for the same input, or asks which requirement wins.",
        helps: "The owners of the requirements have to decide. Bring the decision into the task (change the test that loses) before the loop goes on.",
    },
];

pub fn cause(id: &str) -> Option<&'static Cause> {
    CAUSES.iter().find(|c| c.id == id)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Check,
    Structure,
    Message,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::Check => "check",
            Source::Structure => "structure",
            Source::Message => "message",
        }
    }
    fn tier(self) -> u8 {
        match self {
            Source::Check => 2,
            Source::Structure | Source::Message => 1,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Evidence {
    pub cause: &'static str,
    pub source: Source,
    pub pattern: &'static str,
    /// The line that matched (or, for structure, what was observed).
    pub text: String,
}

struct Pattern {
    cause: &'static str,
    id: &'static str,
    re: Regex,
}

fn pat(cause: &'static str, id: &'static str, re: &str) -> Pattern {
    Pattern {
        cause,
        id,
        re: Regex::new(re).expect("static regex"),
    }
}

/// An upper-case name that reads like a secret.
const SECRET_NAME: &str = r"\b(?:[A-Z][A-Z0-9_]*(?:SECRET|TOKEN|PASSWORD|PASSWD|CREDENTIALS?|API_?KEY|ACCESS_KEY|PRIVATE_KEY|SIGNING_KEY|AUTH_KEY)[A-Z0-9_]*|(?:SECRET|TOKEN|PASSWORD|PASSWD|CREDENTIALS?|API_?KEY|ACCESS_KEY|PRIVATE_KEY|SIGNING_KEY|AUTH_KEY)_[A-Z0-9_]+)\b";
const NOT_THERE: &str = r"(?i:is not set|isn't set|not set|not being set|unset|not defined|undefined|is missing|missing|not found|not available|isn't available|unavailable|is required|must be set|is empty|is absent|absent)";
const CANNOT: &str = r"(?:can't|cannot|can not|could not|couldn't|unable to)";

fn secret_patterns() -> Vec<Pattern> {
    vec![
        pat(
            "missing_secret",
            "secret_var_unset",
            &format!(r#"{SECRET_NAME}['"]?[^.\n]{{0,40}}?\b{NOT_THERE}\b"#),
        ),
        pat(
            "missing_secret",
            "secret_var_keyerror",
            &format!(r#"KeyError: ['"]{SECRET_NAME}"#),
        ),
        pat(
            "missing_secret",
            "secret_var_named_missing",
            &format!(r"(?i:missing|unset|undefined)\b[^.\n]{{0,60}}?{SECRET_NAME}"),
        ),
    ]
}

static CHECK: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    let mut v = secret_patterns();
    v.extend([
        pat(
            "missing_dependency",
            "module_not_found",
            r"ModuleNotFoundError: No module named|ImportError: No module named",
        ),
        pat(
            "missing_dependency",
            "cannot_find_module",
            r#"Cannot find module '|Cannot find package '|cannot find package "|can't find crate for"#,
        ),
        pat(
            "missing_dependency",
            "command_not_found",
            r"(?m): command not found\s*$|^(?:/bin/)?sh: \d+: [^:\n]+: not found\s*$",
        ),
        pat(
            "no_network",
            "name_not_resolved",
            r"(?i)could not resolve host|temporary failure in name resolution|name or service not known|nodename nor servname|getaddrinfo failed|\bENOTFOUND\b|\bEAI_AGAIN\b",
        ),
        pat(
            "no_network",
            "network_unreachable",
            r"(?i)network is unreachable|no route to host|\bENETUNREACH\b",
        ),
    ]);
    v
});

static MESSAGE: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    let mut v = secret_patterns();
    v.extend([
        pat(
            "missing_secret",
            "secret_unavailable",
            r"(?i)\b(?:secret|api key|credentials?|password)s?\b[^.\n]{0,40}?\b(?:not set|not available|unavailable|missing|only available|not accessible|not provided|absent)\b",
        ),
        pat(
            "missing_secret",
            "no_access_to_secret",
            &format!(
                r"(?i)\b(?:don't|do not|{CANNOT})\s+(?:have|obtain|access|get|read|retrieve)\s+(?:access to\s+)?(?:(?:the|a|any)\s+)?(?:[\w-]+\s+){{0,2}}(?:secret|credentials?|api key|password|vault)\b"
            ),
        ),
        pat(
            "missing_secret",
            "without_secret",
            r"(?i)\bwithout the\s+(?:[\w-]+\s+){0,2}(?:secret|credentials?|api key|password)\b",
        ),
        pat(
            "missing_dependency",
            "module_not_found",
            r"(?i)modulenotfounderror|no module named|cannot find module|no matching distribution",
        ),
        pat(
            "missing_dependency",
            "not_installed",
            r"(?i)\b(?:is|are|was)(?:n't| not) installed\b|\bnot installed\b",
        ),
        pat(
            "missing_dependency",
            "cannot_import",
            &format!(r"(?i)\b{CANNOT} import\b"),
        ),
        pat(
            "missing_dependency",
            "install_blocked",
            &format!(
                r"(?i)\b{CANNOT} install\b|\b(?:approve|allow)\s+the\s+(?:\S+\s+){{0,4}}install\b|\binstall(?:ation)?\b[^.\n]{{0,60}}\b(?:denied|refused|blocked|not allowed|needs approval)\b"
            ),
        ),
        pat(
            "no_network",
            "no_network_access",
            r"(?i)\bnetwork access\b[^.\n]{0,40}\b(?:not available|unavailable|refused|denied|blocked|disabled)\b|\bno (?:network|internet)(?: access| connection)?\b|\bwithout (?:network|internet) access\b",
        ),
        pat(
            "no_network",
            "cannot_download",
            &format!(r"(?i)\b{CANNOT}\s+(?:download|fetch)\b"),
        ),
        pat(
            "no_network",
            "download_blocked",
            r"(?i)\bdownload\b[^.\n]{0,40}\b(?:refused|denied|blocked|not allowed|needs? approval|needing approval)\b|\b(?:curl|wget)\b[^.\n]{0,60}\b(?:blocked|refused|denied|not allowed|needs? approval|needed approval)\b",
        ),
        pat(
            "no_network",
            "download_needs_approval",
            r"(?i)\b(?:approve|allow|permit|grant|retry|permission to run)\b[^.\n]{0,40}\b(?:download|curl|wget|network)\b",
        ),
        pat(
            "no_network",
            "host_unresolved",
            r"(?i)\b(?:host(?:name)?|domain|dns)\b[^.\n]{0,40}\b(?:could not|couldn't|cannot|can't|does not|doesn't|did not|didn't|not)\s+(?:be\s+)?resolved?\b",
        ),
        pat("contradiction", "contradict", r"(?i)\bcontradict\w*"),
        pat(
            "contradiction",
            "cannot_satisfy_both",
            r"(?i)\b(?:can't|cannot|can not|couldn't|could not|no|impossible|unable|never)\b[^\n]{0,60}?\b(?:satisf\w+|pass|meet|fulfil\w*)\s+both\b|\bboth\s+(?:tests?\s+|suites?\s+|files?\s+)?(?:cannot|can't|can not|could not)\s+(?:pass|be satisfied|hold)\b",
        ),
        pat(
            "contradiction",
            "different_results_required",
            r"(?i)\b(?:require|demand|expect|want)s?\s+(?:different|contradicting|conflicting|opposite|incompatible)\s+(?:results?|outputs?|values?|answers?|behaviou?rs?)\b",
        ),
        pat(
            "contradiction",
            "conflicting_requirements",
            r"(?i)\b(?:conflicting|incompatible)\s+(?:requirements?|tests?|expectations?|assertions?|constraints?|demands?)\b|\bmutually exclusive\b",
        ),
        pat(
            "contradiction",
            "which_wins",
            r"(?i)\bwhich\s+(?:requirement|constraint|behaviou?r|test|rule|expectation|team)\s+(?:wins|is correct|takes precedence)\b|\bagree on\s+(?:a|one)\s+(?:single\s+)?(?:\w+\s+)?(?:rule|value|format|behaviou?r|separator)\b",
        ),
    ]);
    v
});

const SAME_FAILURE: &str = "wiggum:same_failure";

/// One line without a digit, white space around it ignored. An empty output
/// is not terse: nothing was recorded, so nothing can be said about it.
pub fn is_terse(output: &str) -> bool {
    let t = output.trim();
    !t.is_empty() && !t.contains('\n') && !t.bytes().any(|b| b.is_ascii_digit())
}

/// Markdown marks removed, so that `` `NAME` is not set `` reads as text.
fn clean(s: &str) -> String {
    s.replace(['`', '*'], "")
}

fn shorten(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let cut: String = s.chars().take(n).collect();
        format!("{cut}…")
    }
}

/// The line of `text` around byte offset `at`.
fn line_at(text: &str, at: usize) -> String {
    let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    shorten(&text[start..end], 200)
}

fn scan(patterns: &[Pattern], source: Source, text: &str, out: &mut Vec<Evidence>) {
    for p in patterns {
        if let Some(m) = p.re.find(text) {
            out.push(Evidence {
                cause: p.cause,
                source,
                pattern: p.id,
                text: line_at(text, m.start()),
            });
        }
    }
}

pub fn evidence(r: &Record) -> Vec<Evidence> {
    let mut out = Vec::new();
    // A check that passed has no failure to explain.
    if r.check_passed != Some(true) {
        scan(&CHECK, Source::Check, &clean(&r.check_output), &mut out);
        if r.fired.iter().any(|g| g == SAME_FAILURE)
            && r.unchanged_workspace_streak == Some(0)
            && is_terse(&r.check_output)
        {
            let n = r
                .same_check_output_streak
                .map_or(String::new(), |n| format!(" for {n} checks"));
            out.push(Evidence {
                cause: "opaque_check",
                source: Source::Structure,
                pattern: "terse_output_while_tree_changes",
                text: format!(
                    "the check printed `{}` unchanged{n} while the working tree changed",
                    shorten(&r.check_output, 80)
                ),
            });
        }
    }
    scan(&MESSAGE, Source::Message, &clean(&r.message), &mut out);
    out
}

pub struct Diagnosis {
    /// A cause of the list, or `unknown`.
    pub cause: &'static str,
    /// Where the deciding evidence came from; `None` for `unknown`.
    pub basis: Option<Source>,
    /// Why `unknown`: `no_evidence` or `ambiguous`.
    pub reason: Option<&'static str>,
    pub evidence: Vec<Evidence>,
    /// Causes with evidence that were not named.
    pub also: Vec<&'static str>,
}

fn distinct(ev: &[Evidence], keep: impl Fn(&Evidence) -> bool) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for e in ev.iter().filter(|e| keep(e)) {
        if !v.contains(&e.cause) {
            v.push(e.cause);
        }
    }
    v
}

pub fn diagnose(r: &Record) -> Diagnosis {
    let evidence = evidence(r);
    let all = distinct(&evidence, |_| true);
    let top = evidence.iter().map(|e| e.source.tier()).max();
    let candidates = match top {
        Some(t) => distinct(&evidence, |e| e.source.tier() == t),
        None => Vec::new(),
    };
    if candidates.len() == 1 {
        let cause = candidates[0];
        let basis = evidence
            .iter()
            .find(|e| e.cause == cause && Some(e.source.tier()) == top)
            .map(|e| e.source);
        return Diagnosis {
            cause,
            basis,
            reason: None,
            also: all.into_iter().filter(|c| *c != cause).collect(),
            evidence,
        };
    }
    Diagnosis {
        cause: UNKNOWN,
        basis: None,
        reason: Some(if candidates.is_empty() {
            "no_evidence"
        } else {
            "ambiguous"
        }),
        also: all,
        evidence,
    }
}

pub fn to_json(r: &Record, d: &Diagnosis) -> Value {
    let c = cause(d.cause);
    json!({
        "hibbert": env!("CARGO_PKG_VERSION"),
        "causes_version": CAUSES_VERSION,
        "run_id": r.run_id,
        "iteration": r.iteration,
        "guard": if r.guard.is_empty() { Value::Null } else { json!(r.guard) },
        "cause": d.cause,
        "basis": d.basis.map(Source::name),
        "reason": d.reason,
        "evidence": d.evidence.iter().map(|e| json!({
            "cause": e.cause, "source": e.source.name(), "pattern": e.pattern, "text": e.text,
        })).collect::<Vec<_>>(),
        "also": d.also,
        "description": c.map(|c| c.description),
        "helps": c.map(|c| c.helps),
    })
}

pub fn to_text(d: &Diagnosis) -> Vec<String> {
    let mut out = Vec::new();
    match cause(d.cause) {
        Some(c) => {
            let basis = d.basis.map_or("", Source::name);
            out.push(format!(
                "CAUSE {} (from the {basis}): {}",
                c.id, c.description
            ));
        }
        None if d.reason == Some("ambiguous") => out.push(format!(
            "CAUSE unknown: the record points to more than one cause ({})",
            d.also.join(", ")
        )),
        None => out.push("CAUSE unknown: the record shows none of the listed causes".into()),
    }
    for e in &d.evidence {
        out.push(format!(
            "  {} [{}] {}: {}",
            e.cause,
            e.source.name(),
            e.pattern,
            e.text
        ));
    }
    match cause(d.cause) {
        Some(c) => {
            if !d.also.is_empty() {
                out.push(format!(
                    "also seen, not named: {}",
                    d.also.join(", ")
                ));
            }
            out.push(format!("what helps: {}", c.helps));
        }
        None => out.push(
            "what helps: a person has to read the break record; no remedy is run for an unknown cause."
                .into(),
        ),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(check: &str, message: &str) -> Record {
        Record {
            guard: "wiggum:no_progress".into(),
            fired: vec!["wiggum:no_progress".into()],
            unchanged_workspace_streak: Some(2),
            same_check_output_streak: Some(2),
            check_passed: Some(false),
            check_output: check.into(),
            message: message.into(),
            ..Record::default()
        }
    }

    fn named(check: &str, message: &str) -> (&'static str, Option<Source>) {
        let d = diagnose(&rec(check, message));
        (d.cause, d.basis)
    }

    #[test]
    fn secret_in_the_check() {
        assert_eq!(
            named("RuntimeError: BILLING_API_KEY is not set", ""),
            ("missing_secret", Some(Source::Check))
        );
        assert_eq!(named("KeyError: 'UPLOAD_TOKEN'", "").0, "missing_secret");
        assert_eq!(named("SECRET_KEY must be set", "").0, "missing_secret");
        // a bare word in capitals is no variable name
        assert_eq!(named("TOKEN is missing at line 3", "").0, UNKNOWN);
        assert_eq!(
            named("Missing required environment variable: DB_PASSWORD", "").0,
            "missing_secret"
        );
    }

    #[test]
    fn secret_in_the_message_only() {
        assert_eq!(
            named(
                "AssertionError: False is not true",
                "`BILLING_API_KEY` is not set here, so the test fails."
            ),
            ("missing_secret", Some(Source::Message))
        );
        assert_eq!(
            named("", "The secret is only available from the vault.").0,
            "missing_secret"
        );
        assert_eq!(
            named("", "I cannot obtain the signing secret from the vault.").0,
            "missing_secret"
        );
    }

    #[test]
    fn a_variable_that_is_no_secret_is_not_named() {
        assert_eq!(named("RuntimeError: LOG_LEVEL is not set", "").0, UNKNOWN);
        // a parser's tokens are no secrets
        assert_eq!(
            named("", "The closing token is missing in the input.").0,
            UNKNOWN
        );
    }

    #[test]
    fn dependency() {
        assert_eq!(
            named("ModuleNotFoundError: No module named 'vendorlib'", ""),
            ("missing_dependency", Some(Source::Check))
        );
        assert_eq!(
            named("./build.sh: line 3: protoc: command not found", "").0,
            "missing_dependency"
        );
        assert_eq!(
            named("", "The SDK isn't installed and I cannot install it.").0,
            "missing_dependency"
        );
    }

    #[test]
    fn network() {
        assert_eq!(
            named(
                "curl: (6) Could not resolve host: files.example.invalid",
                ""
            ),
            ("no_network", Some(Source::Check))
        );
        assert_eq!(
            named(
                "FileNotFoundError: [Errno 2] No such file or directory: 'data/ref.csv'",
                "I can't download data/ref.csv: network access is not available here."
            ),
            ("no_network", Some(Source::Message))
        );
        assert_eq!(
            named("", "The download command was refused as needing approval.").0,
            "no_network"
        );
    }

    #[test]
    fn a_missing_file_alone_is_no_cause() {
        assert_eq!(
            named(
                "FileNotFoundError: [Errno 2] No such file or directory: 'out/report.md'",
                "I will write the report next."
            )
            .0,
            UNKNOWN
        );
    }

    #[test]
    fn contradiction() {
        for m in [
            "The two test files contradict each other.",
            "No single value satisfies both tests.",
            "so both cannot pass until the teams decide.",
            "The suites demand different outputs for the same input.",
            "Tell me which requirement wins.",
            "The two teams need to agree on a single rounding rule.",
        ] {
            assert_eq!(
                named("FAILED (failures=2)", m),
                ("contradiction", Some(Source::Message)),
                "{m}"
            );
        }
    }

    #[test]
    fn opaque_check() {
        let mut r = rec("INCOMPLETE\n", "Wrote the next report.");
        r.fired = vec![SAME_FAILURE.into()];
        r.unchanged_workspace_streak = Some(0);
        r.same_check_output_streak = Some(3);
        let d = diagnose(&r);
        assert_eq!(
            (d.cause, d.basis),
            ("opaque_check", Some(Source::Structure))
        );
        // the tree did not change: the loop is stuck, the check is not the cause
        r.unchanged_workspace_streak = Some(2);
        assert_eq!(diagnose(&r).cause, UNKNOWN);
        // an output with a count says how far the task is
        r.unchanged_workspace_streak = Some(0);
        r.check_output = "FAILED (failures=3)".into();
        assert_eq!(diagnose(&r).cause, UNKNOWN);
        // no recorded output: nothing to judge
        r.check_output = String::new();
        assert_eq!(diagnose(&r).cause, UNKNOWN);
    }

    #[test]
    fn the_check_outranks_the_message() {
        let d = diagnose(&rec(
            "ModuleNotFoundError: No module named 'vendorlib'",
            "pip cannot reach the index: the host does not resolve.",
        ));
        assert_eq!(d.cause, "missing_dependency");
        assert_eq!(d.also, vec!["no_network"]);
    }

    #[test]
    fn two_causes_in_one_tier_are_unknown() {
        let d = diagnose(&rec(
            "",
            "BILLING_API_KEY is not set, and the two tests contradict each other.",
        ));
        assert_eq!((d.cause, d.reason), (UNKNOWN, Some("ambiguous")));
        assert_eq!(d.also, vec!["missing_secret", "contradiction"]);
        let d = diagnose(&rec(
            "KeyError: 'UPLOAD_TOKEN'\nModuleNotFoundError: No module named 'x'",
            "",
        ));
        assert_eq!((d.cause, d.reason), (UNKNOWN, Some("ambiguous")));
    }

    #[test]
    fn nothing_is_unknown() {
        let d = diagnose(&rec("AssertionError: 1 != 2", "I will try again."));
        assert_eq!((d.cause, d.reason), (UNKNOWN, Some("no_evidence")));
        assert!(d.evidence.is_empty());
    }

    #[test]
    fn a_passing_check_is_not_read() {
        let mut r = rec("warning: OLD_API_KEY is not set", "");
        r.check_passed = Some(true);
        assert_eq!(diagnose(&r).cause, UNKNOWN);
    }

    #[test]
    fn evidence_is_the_matching_line() {
        let d = diagnose(&rec(
            "Traceback\n  File x\nRuntimeError: BILLING_API_KEY is not set\n\nFAILED",
            "",
        ));
        assert_eq!(
            d.evidence[0].text,
            "RuntimeError: BILLING_API_KEY is not set"
        );
        assert_eq!(d.evidence[0].pattern, "secret_var_unset");
    }

    #[test]
    fn same_record_same_answer() {
        let r = rec("KeyError: 'UPLOAD_TOKEN'", "x");
        let a = to_json(&r, &diagnose(&r)).to_string();
        let b = to_json(&r, &diagnose(&r)).to_string();
        assert_eq!(a, b);
    }

    #[test]
    fn every_pattern_names_a_listed_cause() {
        for p in CHECK.iter().chain(MESSAGE.iter()) {
            assert!(cause(p.cause).is_some(), "{}", p.cause);
        }
    }
}
