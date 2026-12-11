//! The input of a diagnosis: a break record, or an event log that holds a
//! break.
//!
//! The break record is the contract with the supervisor that stopped the
//! loop (BREAK-RECORD.md, schema/break-record.schema.json). Only the fields
//! named there as used are read; every other field is ignored, and a missing
//! field is an absent piece of evidence, not an error.

use serde_json::Value;

/// The record version this build reads.
pub const VERSION: i64 = 1;

/// What a diagnosis reads of one break.
#[derive(Debug, Default, Clone)]
pub struct Record {
    pub run_id: Option<String>,
    pub iteration: Option<i64>,
    /// `enforce` (the loop was stopped) or `shadow` (it went on).
    pub mode: String,
    pub guard: String,
    /// The ids of every rule that fired, the guard included.
    pub fired: Vec<String>,
    pub unchanged_workspace_streak: Option<i64>,
    pub same_check_output_streak: Option<i64>,
    pub check_passed: Option<bool>,
    /// The end of the output of the last check.
    pub check_output: String,
    /// The end of the agent's last message.
    pub message: String,
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

fn opt_text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn fired_ids(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|f| f.get("guard").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

impl Record {
    /// A break record as the supervisor wrote it.
    pub fn from_record(v: &Value) -> Result<Record, String> {
        let Some(o) = v.as_object() else {
            return Err("the break record is not a JSON object".into());
        };
        match o.get("version") {
            None => {}
            Some(n) if n.as_i64() == Some(VERSION) => {}
            Some(n) => {
                return Err(format!(
                    "break record version {n} is not supported (this build reads version {VERSION})"
                ))
            }
        }
        let signal = |k: &str| v.pointer(&format!("/signals/{k}")).and_then(Value::as_i64);
        let guard = text(o.get("guard"));
        let mut fired = fired_ids(o.get("fired"));
        if !guard.is_empty() && !fired.contains(&guard) {
            fired.push(guard.clone());
        }
        Ok(Record {
            run_id: opt_text(o.get("run_id")),
            iteration: o.get("iteration").and_then(Value::as_i64),
            mode: text(o.get("mode")),
            guard,
            fired,
            unchanged_workspace_streak: signal("unchanged_workspace_streak"),
            same_check_output_streak: signal("same_check_output_streak"),
            check_passed: v.pointer("/check/passed").and_then(Value::as_bool),
            check_output: text(v.pointer("/check/output_tail")),
            message: text(v.pointer("/agent/message_tail")),
        })
    }

    /// The last break of an event log: the `wiggum.break` event and the
    /// check and message of its iteration. A log without a break has
    /// nothing to diagnose.
    pub fn from_log(events: &[Value]) -> Result<Record, String> {
        let typ = |e: &Value| e.get("type").and_then(Value::as_str).map(str::to_string);
        let brk = events
            .iter()
            .rfind(|e| typ(e).as_deref() == Some("wiggum.break"))
            .ok_or("the event log holds no wiggum.break event: nothing to diagnose")?;
        let data = brk.get("data").cloned().unwrap_or(Value::Null);
        let iteration = data.get("iteration").and_then(Value::as_i64);
        let at = |t: &str| {
            events
                .iter()
                .rfind(|e| {
                    typ(e).as_deref() == Some(t)
                        && e.pointer("/data/iteration").and_then(Value::as_i64) == iteration
                })
                .and_then(|e| e.get("data"))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let (check, agent) = (at("check.result"), at("agent.complete"));
        let signal = |k: &str| {
            data.pointer(&format!("/signals/{k}"))
                .and_then(Value::as_i64)
        };
        let guard = text(data.get("guard"));
        let mut fired = fired_ids(data.get("fired"));
        if !guard.is_empty() && !fired.contains(&guard) {
            fired.push(guard.clone());
        }
        Ok(Record {
            run_id: events.first().and_then(|e| opt_text(e.get("run_id"))),
            iteration,
            mode: text(data.get("mode")),
            guard,
            fired,
            unchanged_workspace_streak: signal("unchanged_workspace_streak"),
            same_check_output_streak: signal("same_check_output_streak"),
            check_passed: check.get("passed").and_then(Value::as_bool),
            check_output: text(check.get("output_tail")),
            message: text(agent.get("message_tail")),
        })
    }

    /// One input text: a break record (one JSON object) or an event log
    /// (JSON lines, each with a `type`).
    pub fn parse(input: &str) -> Result<Record, String> {
        if let Ok(v) = serde_json::from_str::<Value>(input) {
            if v.get("type").is_some() && v.get("data").is_some() {
                return Record::from_log(&[v]);
            }
            return Record::from_record(&v);
        }
        let mut events = Vec::new();
        for (n, line) in input.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(line)
                .map_err(|e| format!("line {}: neither a break record nor an event: {e}", n + 1))?;
            if v.get("type").is_none() {
                return Err(format!("line {}: an event needs a `type`", n + 1));
            }
            events.push(v);
        }
        if events.is_empty() {
            return Err("empty input".into());
        }
        Record::from_log(&events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn record_fields() {
        let r = Record::from_record(&json!({
            "version": 1, "run_id": "a", "iteration": 3, "mode": "enforce",
            "guard": "wiggum:same_failure",
            "fired": [{"guard": "wiggum:same_failure", "message": "x"}],
            "signals": {"unchanged_workspace_streak": 0, "same_check_output_streak": 3},
            "check": {"passed": false, "output_tail": "FAILED"},
            "agent": {"message_tail": "hello"}
        }))
        .unwrap();
        assert_eq!(r.iteration, Some(3));
        assert_eq!(r.fired, vec!["wiggum:same_failure"]);
        assert_eq!(r.unchanged_workspace_streak, Some(0));
        assert_eq!(r.check_output, "FAILED");
        assert_eq!(r.message, "hello");
    }

    #[test]
    fn other_version_is_refused() {
        let e = Record::from_record(&json!({"version": 2})).unwrap_err();
        assert!(e.contains("not supported"), "{e}");
    }

    #[test]
    fn missing_fields_are_no_error() {
        let r = Record::from_record(&json!({})).unwrap();
        assert_eq!(r.check_output, "");
        assert_eq!(r.check_passed, None);
    }

    #[test]
    fn log_takes_the_iteration_of_the_break() {
        let log = [
            json!({"type": "run.start", "run_id": "L", "data": {}}),
            json!({"type": "agent.complete", "data": {"iteration": 1, "message_tail": "one"}}),
            json!({"type": "check.result", "data": {"iteration": 1, "passed": false, "output_tail": "o1"}}),
            json!({"type": "agent.complete", "data": {"iteration": 2, "message_tail": "two"}}),
            json!({"type": "check.result", "data": {"iteration": 2, "passed": false, "output_tail": "o2"}}),
            json!({"type": "wiggum.break", "data": {"iteration": 2, "mode": "enforce",
                "guard": "wiggum:no_progress", "fired": [{"guard": "wiggum:no_progress"}],
                "signals": {"unchanged_workspace_streak": 2}}}),
        ];
        let r = Record::from_log(&log).unwrap();
        assert_eq!(r.run_id.as_deref(), Some("L"));
        assert_eq!((r.message.as_str(), r.check_output.as_str()), ("two", "o2"));
        assert_eq!(r.unchanged_workspace_streak, Some(2));
    }

    #[test]
    fn log_without_a_break() {
        let e =
            Record::parse("{\"type\":\"run.start\",\"data\":{}}\n{\"type\":\"x\",\"data\":{}}\n")
                .unwrap_err();
        assert!(e.contains("no wiggum.break"), "{e}");
    }
}
