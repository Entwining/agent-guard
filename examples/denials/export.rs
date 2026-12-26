//! Reads guard denials, their calls and the events after them from `sessidx`,
//! whose text is already redacted. Nothing here opens a session log or a
//! denied target.

use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, process::Command};

/// Events after a denial kept for its outcome: enough for a few calls and
/// their results, the agent's messages between them, and the next user turn.
const NEXT_EVENTS: usize = 40;

/// Copied history repeats a denial, so only canonical events count. Guard
/// denials carry an `agent-guard` marker or, before markers existed,
/// the guard's frozen wording; a hook failure carries neither, so it is
/// matched by the guard's name in the hook error.
const DENIALS: &str = "SELECT e.id AS event, d.class, e.call_event_id AS call, e.transcript_id AS file, e.line_no AS line, e.ordinal, e.ts, e.agent, d.reason_id AS reason, d.producer, d.source, substr(e.text, 1, 4000) AS result FROM denials d JOIN events e ON e.id = d.event_id WHERE e.canonical = 1 AND e.ts >= '{since}' AND e.ts < '{until}' AND (d.producer = 'agent-guard' OR (d.producer IS NULL AND d.reason_id <> 'unknown') OR (d.source = 'hook' AND d.reason_id = 'unknown' AND instr(e.text, 'agent-guard') > 0)) ORDER BY e.ts, e.id";

const SESSIONS: &str = "SELECT transcript_id AS file, session_id, session_kind, cwd, path FROM sessions WHERE transcript_id IN ({ids})";

const CALLS: &str = "SELECT id AS call, tool, text AS input, text_truncated AS truncated FROM events WHERE id IN ({ids})";

const NEXT: &str = "SELECT e.id, e.line_no AS line, e.ts, e.kind, e.role, e.tool, e.ok, e.call_event_id AS call, substr(e.text, 1, 1200) AS text, d.reason_id AS denied, d.producer FROM events e LEFT JOIN denials d ON d.event_id = e.id WHERE e.transcript_id = {file} AND e.canonical = 1 AND e.kind IN ('message', 'tool_call', 'tool_result') AND (e.line_no, e.ordinal) > ({line}, {ordinal}) ORDER BY e.line_no, e.ordinal LIMIT {limit}";

pub fn run(since: &str, until: &str) -> Result<Vec<Value>, String> {
    for bound in [since, until] {
        if bound.is_empty()
            || !bound
                .bytes()
                .all(|b| b.is_ascii_digit() || b"-:TZ.".contains(&b))
        {
            return Err(format!("{bound:?} is not a UTC date or timestamp"));
        }
    }
    let denials = sql(&DENIALS.replace("{since}", since).replace("{until}", until))?;
    let sessions = keyed(&denials, "file", SESSIONS, "file")?;
    let calls = keyed(&denials, "call", CALLS, "call")?;
    denials
        .into_iter()
        .map(|denial| {
            let mut row = denial.as_object().cloned().unwrap_or_default();
            let session = sessions
                .get(&id(&denial, "file"))
                .cloned()
                .unwrap_or_default();
            let call = calls.get(&id(&denial, "call")).cloned().unwrap_or_default();
            row.insert("excluded".into(), json!(exclusion(&session)));
            for (key, value) in session.into_iter().chain(call) {
                row.entry(key).or_insert(value);
            }
            row.insert("next".into(), Value::Array(next(&denial)?));
            Ok(Value::Object(row))
        })
        .collect()
}

/// This repository's own sessions, in its checkout or a worktree named after
/// it, study the guard; a session in a temporary directory is a harness or
/// probe run, whose targets are synthetic.
fn exclusion(session: &Map<String, Value>) -> Option<&'static str> {
    let cwd = session.get("cwd").and_then(Value::as_str)?;
    if cwd
        .split('/')
        .any(|part| part == "agent-guard" || part.starts_with("agent-guard-"))
    {
        Some("self")
    } else if [
        "/tmp/",
        "/private/tmp/",
        "/var/folders/",
        "/private/var/folders/",
    ]
    .iter()
    .any(|root| cwd.starts_with(root))
    {
        Some("probe")
    } else {
        None
    }
}

fn next(denial: &Value) -> Result<Vec<Value>, String> {
    sql(&NEXT
        .replace("{file}", &id(denial, "file").to_string())
        .replace("{line}", &id(denial, "line").to_string())
        .replace("{ordinal}", &id(denial, "ordinal").to_string())
        .replace("{limit}", &NEXT_EVENTS.to_string()))
}

fn id(row: &Value, key: &str) -> i64 {
    row[key].as_i64().unwrap_or(-1)
}

fn keyed(
    rows: &[Value],
    field: &str,
    query: &str,
    key: &str,
) -> Result<BTreeMap<i64, Map<String, Value>>, String> {
    let mut ids: Vec<i64> = rows
        .iter()
        .map(|row| id(row, field))
        .filter(|id| *id >= 0)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut found = BTreeMap::new();
    for chunk in ids.chunks(100) {
        let list = chunk
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        for row in sql(&query.replace("{ids}", &list))? {
            if let Value::Object(mut fields) = row {
                let id = fields.remove(key).and_then(|v| v.as_i64()).unwrap_or(-1);
                found.insert(id, fields);
            }
        }
    }
    Ok(found)
}

/// Runs one `sessidx sql` query and returns its rows, failing unless the
/// result is complete.
fn sql(query: &str) -> Result<Vec<Value>, String> {
    let output = Command::new("sessidx")
        .args(["sql", query])
        .output()
        .map_err(|e| format!("sessidx: {e}"))?;
    let stdout = str::from_utf8(&output.stdout).map_err(|e| format!("sessidx output: {e}"))?;
    sql_rows(stdout).map_err(|e| format!("{e} ({})", output.status))
}

fn sql_rows(stdout: &str) -> Result<Vec<Value>, String> {
    let mut records = stdout.lines().map(|line| {
        serde_json::from_str::<Value>(line).map_err(|e| format!("sessidx output: {e}"))
    });
    let missing = "sessidx printed no end record";
    let end = records.next_back().transpose()?.ok_or(missing)?;
    // Since 0.0.28, only "sessidx" is reserved. Even {"type":"end"} can be a row.
    let bare = end["sessidx"] == "end";
    if !bare && end["type"] != "end" {
        return Err(missing.into());
    }
    if !end["error"].is_null() {
        return Err(format!("sessidx: {}", end["error"]));
    }
    if end["complete"] != true {
        return Err("sessidx result incomplete".into());
    }
    if bare {
        let begin = records.next().transpose()?;
        if begin.is_none_or(|r| r["sessidx"] != "begin") {
            return Err("sessidx printed no begin record".into());
        }
    }
    let mut rows = Vec::new();
    for record in records {
        let mut record = record?;
        if bare && record.is_object() && record.get("sessidx").is_none() {
            rows.push(record);
        } else if !bare && record["type"] == "row" && record["data"].is_object() {
            rows.push(record["data"].take());
        } else {
            return Err("invalid sessidx sql row".into());
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_preserves_columns_in_bare_and_wrapped_rows() {
        let bare = r#"{"sessidx":"begin","rows":1,"complete":true,"stale":false}
{"event":7,"type":"end"}
{"sessidx":"end","rows":1,"complete":true,"stale":false}"#;
        let wrapped = r#"{"type":"row","data":{"event":7,"type":"end"}}
{"type":"end","complete":true,"stale":false,"searched":{"returned":1}}"#;
        for output in [bare, wrapped] {
            assert_eq!(sql_rows(output).unwrap(), [json!({"event":7,"type":"end"})]);
        }
    }

    #[test]
    fn sql_requires_a_complete_result_even_when_empty() {
        let begin = r#"{"sessidx":"begin","rows":0,"complete":true,"stale":false}"#;
        let end = r#"{"sessidx":"end","rows":0,"complete":true,"stale":false}"#;
        let empty = format!("{begin}\n{end}");
        assert!(sql_rows(&empty).unwrap().is_empty());
        assert!(sql_rows(begin).is_err());
        assert!(sql_rows(end).is_err());
        assert!(sql_rows(&empty.replace("true", "false")).is_err());
        let error =
            r#"{"sessidx":"end","complete":false,"stale":null,"error":"run sessidx index"}"#;
        assert!(sql_rows(error).unwrap_err().contains("run sessidx index"));
    }
}
