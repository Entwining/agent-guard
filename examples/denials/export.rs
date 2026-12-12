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
const DENIALS: &str = "SELECT d.id AS denial, e.id AS event, d.class, e.call_event_id AS call, e.file_id AS file, e.line_no AS line, e.ordinal, e.ts, e.agent, d.reason_id AS reason, d.producer, d.source, substr(e.text, 1, 4000) AS result FROM denials d JOIN events e ON e.id = d.event_id WHERE e.canonical = 1 AND e.ts >= '{since}' AND e.ts < '{until}' AND (d.producer = 'agent-guard' OR (d.producer IS NULL AND d.reason_id <> 'unknown') OR (d.source = 'hook' AND d.reason_id = 'unknown' AND instr(e.text, 'agent-guard') > 0)) ORDER BY e.ts, d.id";

const SESSIONS: &str = "SELECT file_id AS file, session_id, parent_id, session_kind, cwd, path FROM sessions WHERE file_id IN ({ids})";

const CALLS: &str = "SELECT id AS call, tool, text AS input, text_truncated AS truncated FROM events WHERE id IN ({ids})";

const NEXT: &str = "SELECT e.id, e.line_no AS line, e.ts, e.kind, e.role, e.tool, e.ok, e.call_event_id AS call, substr(e.text, 1, 1200) AS text, d.reason_id AS denied, d.producer FROM events e LEFT JOIN denials d ON d.event_id = e.id WHERE e.file_id = {file} AND e.canonical = 1 AND e.kind IN ('message', 'tool_call', 'tool_result') AND (e.line_no, e.ordinal) > ({line}, {ordinal}) ORDER BY e.line_no, e.ordinal LIMIT {limit}";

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
    let mut rows = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let record: Value =
            serde_json::from_str(line).map_err(|e| format!("sessidx output: {e}"))?;
        match record["type"].as_str() {
            Some("row") => rows.push(record["data"].clone()),
            Some("end") if record["complete"] == json!(true) && record["error"].is_null() => {
                return Ok(rows);
            }
            Some("end") => return Err(format!("sessidx result incomplete: {}", record["error"])),
            _ => {}
        }
    }
    Err(format!(
        "sessidx printed no end record (status {})",
        output.status
    ))
}
