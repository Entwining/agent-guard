//! What the agent did after a denial, decided only from the exported events.

use crate::shape::mentions;
use serde_json::Value;
use std::collections::BTreeSet;

pub struct Outcome {
    pub kind: &'static str,
    /// Calls issued after the denial up to and including the first one
    /// that succeeded; `None` when none succeeded in the window.
    pub calls: Option<usize>,
    pub seconds: Option<f64>,
    pub denied_again: usize,
}

const INTERPRETERS: [&str; 13] = [
    "python", "python3", "bash", "sh", "zsh", "node", "bun", "ruby", "perl", "deno", "tsx", "uv",
    "npx",
];
const SCRIPT_EXTENSIONS: [&str; 8] = [".py", ".sh", ".js", ".mjs", ".cjs", ".ts", ".rb", ".pl"];

pub fn classify(row: &Value, trigger: Option<&str>, home: &str) -> Outcome {
    let denied = row["input"].as_str().unwrap_or_default();
    let advice = advice_spans(row["result"].as_str().unwrap_or_default());
    let mut issued = BTreeSet::new();
    let (mut calls, mut denied_again, mut script, mut retried) = (0, 0, false, false);
    let empty = Vec::new();
    for event in row["next"].as_array().unwrap_or(&empty) {
        let text = event["text"].as_str().unwrap_or_default();
        let tool = event["tool"].as_str().unwrap_or_default();
        match (event["kind"].as_str(), event["role"].as_str()) {
            (Some("tool_call"), _) => {
                issued.insert(event["id"].as_i64());
                calls += 1;
                script |= runs_new_script(tool, text, denied);
                // Event text is exported cut to its first 1200 characters.
                retried |= !text.is_empty()
                    && denied.starts_with(text)
                    && text.chars().count() >= denied.chars().count().min(1200);
            }
            (Some("tool_result"), _) if issued.contains(&event["call"].as_i64()) => {
                if guard_denial(event) {
                    denied_again += 1;
                } else if event["ok"].as_i64() == Some(1) {
                    let call = row["next"]
                        .as_array()
                        .and_then(|events| events.iter().find(|e| e["id"] == event["call"]))
                        .and_then(|e| e["text"].as_str())
                        .unwrap_or_default();
                    let kind = if script {
                        "script"
                    } else if advice.iter().any(|span| contains_tokens(call, span)) {
                        "followed_advice"
                    } else if retried {
                        "retried"
                    } else if trigger.is_some_and(|t| !mentions(call, t, home)) {
                        "dropped_target"
                    } else {
                        "reworked"
                    };
                    return Outcome {
                        kind,
                        calls: Some(calls),
                        seconds: elapsed(row["ts"].as_str(), event["ts"].as_str()),
                        denied_again,
                    };
                }
            }
            (Some("message"), Some("user")) if human(text) => {
                return Outcome {
                    kind: "turn_ended",
                    calls: None,
                    seconds: None,
                    denied_again,
                };
            }
            _ => {}
        }
    }
    Outcome {
        kind: "no_recovery",
        calls: None,
        seconds: None,
        denied_again,
    }
}

fn guard_denial(event: &Value) -> bool {
    match (event["producer"].as_str(), event["denied"].as_str()) {
        (Some(producer), _) => producer == "agent-guard",
        (None, Some(reason)) => reason != "unknown",
        (None, None) => false,
    }
}

/// A user turn a person wrote or an interruption, rather than text the
/// client injected, which starts with a tag or a Markdown heading.
fn human(text: &str) -> bool {
    let text = text.trim_start();
    !text.is_empty() && !text.starts_with(['<', '#'])
}

fn tokens(text: &str) -> Vec<&str> {
    text.split(|c: char| c.is_whitespace() || "\"'`;(){}[],:=|&<>\\".contains(c))
        .filter(|t| !t.is_empty())
        .collect()
}

fn contains_tokens(text: &str, span: &[String]) -> bool {
    let haystack = tokens(text);
    haystack
        .windows(span.len())
        .any(|window| window.iter().zip(span).all(|(a, b)| a == b))
}

/// The commands and options a denial message offers as alternatives, as
/// token sequences; paths it names as examples are left out. A span ends at
/// its first placeholder, such as `<file>`, which stands for the caller's
/// own word.
fn advice_spans(result: &str) -> Vec<Vec<String>> {
    let message = result
        .rsplit_once("Triggered by `")
        .map_or(result, |(head, _)| head);
    message
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|span| {
            !span.starts_with(['~', '/']) && !(span.contains('/') && !span.contains(' '))
        })
        .map(|span| {
            let span = span.split('<').next().unwrap_or(span);
            let words = tokens(span);
            let keep = if span.starts_with('-') {
                1
            } else {
                words.len()
            };
            words
                .into_iter()
                .take(keep)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter(|words| !words.is_empty())
        .collect()
}

/// Whether a call writes or runs a script file the denied call did not
/// already name, which moves the logic out of the guard's view.
fn runs_new_script(tool: &str, text: &str, denied: &str) -> bool {
    let words = tokens(text);
    let new_script = words.iter().any(|w| {
        SCRIPT_EXTENSIONS
            .iter()
            .any(|ext| w.ends_with(ext) && w.len() > ext.len())
            && !denied.contains(w)
    });
    new_script
        && (matches!(tool.to_lowercase().as_str(), "write" | "edit")
            || words
                .iter()
                .any(|w| INTERPRETERS.contains(&w.rsplit('/').next().unwrap_or(w))))
}

fn elapsed(from: Option<&str>, to: Option<&str>) -> Option<f64> {
    Some(seconds(to?)? - seconds(from?)?)
}

/// Seconds since 1970 for an RFC 3339 UTC timestamp such as `2026-12-01T10:00:00.5Z`.
fn seconds(ts: &str) -> Option<f64> {
    let (date, time) = ts.trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':');
    let (h, min, s) = (
        t.next()?.parse::<f64>().ok()?,
        t.next()?.parse::<f64>().ok()?,
        t.next()?.parse::<f64>().ok()?,
    );
    // Days from civil date, after Howard Hinnant's algorithm.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days as f64 * 86_400.0 + h * 3_600.0 + min * 60.0 + s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_call_that_fills_an_advised_placeholder_follows_the_advice() {
        let row = json!({
            "input": r#"{"command":"printenv"}"#,
            "result": "[policy:agent-guard/variable_dump] DENIED: Read one variable with `printenv <NAME>`. Triggered by `printenv`.",
            "ts": "2026-12-01T00:00:00Z",
            "next": [
                {"id": 2, "kind": "tool_call", "tool": "Bash", "text": r#"{"command":"printenv EDITOR"}"#},
                {"id": 3, "kind": "tool_result", "call": 2, "ok": 1, "ts": "2026-12-01T00:00:05Z"},
            ],
        });
        let outcome = classify(&row, Some("printenv"), "/synthetic/home");
        assert_eq!(outcome.kind, "followed_advice");
        assert_eq!(outcome.calls, Some(1));
    }
}
