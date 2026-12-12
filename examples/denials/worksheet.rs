//! The private labeling worksheet: the skeletons, ledger notes and sample
//! commands behind the measurement.

use crate::report::{Group, OUTCOMES};
use serde_json::Value;
use std::{collections::BTreeMap, fmt::Write as _};

const SAMPLES: usize = 3;

pub fn render<'a>(
    policy: &[&Value],
    groups: &BTreeMap<&str, Group<'a>>,
    ledger: &BTreeMap<String, Value>,
    label: &dyn Fn(&str) -> Option<&'a str>,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Agent Guard denial labeling worksheet\n\nPrivate: this file quotes session commands, paths and ledger notes. {} skeletons.\n",
        groups.len()
    );
    excluded(&mut out, policy);
    false_positives(&mut out, groups, ledger, label);
    skeletons(&mut out, groups, label);
    unlabeled(&mut out, groups, label);
    out
}

fn excluded(out: &mut String, rows: &[&Value]) {
    let mut sessions = BTreeMap::<(&str, &str), usize>::new();
    for row in rows.iter().filter(|r| !r["excluded"].is_null()) {
        *sessions
            .entry((
                row["excluded"].as_str().unwrap_or_default(),
                row["cwd"].as_str().unwrap_or_default(),
            ))
            .or_default() += 1;
    }
    let _ = writeln!(
        out,
        "## Excluded sessions\n\n| rule | cwd | denials |\n|---|---|---|"
    );
    for ((rule, cwd), n) in sessions {
        let _ = writeln!(out, "| {rule} | `{cwd}` | {n} |");
    }
    out.push('\n');
}

fn false_positives<'a>(
    out: &mut String,
    groups: &BTreeMap<&str, Group<'a>>,
    ledger: &BTreeMap<String, Value>,
    label: &dyn Fn(&str) -> Option<&'a str>,
) {
    let mut ranked: Vec<_> = groups
        .iter()
        .filter(|(k, _)| label(k) == Some("false_positive"))
        .collect();
    // Retired rules no longer deny, so their rows rank last.
    let retired = |key: &str| ledger.get(key).is_some_and(|e| e["kind"] == "retired");
    ranked.sort_by_key(|(k, g)| (retired(k), std::cmp::Reverse(g.denials.len()), **k));
    let _ = writeln!(
        out,
        "## False-positive skeletons\n\n| denials | kind | skeleton | current build | extra calls | denied again | median seconds | turn ended | script | reason |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    for (key, group) in ranked {
        let field = |name: &str| {
            ledger
                .get(*key)
                .and_then(|e| e[name].as_str())
                .unwrap_or_default()
        };
        let _ = writeln!(
            out,
            "| {} | {} | `{}` | {} | {} | {} | {} | {} | {} | {} |",
            group.denials.len(),
            field("kind"),
            key.replace('|', "\\|"),
            group.verdicts(),
            group.extra_calls(),
            group.denied_again(),
            group.median_seconds(),
            group.count("turn_ended"),
            group.count("script"),
            field("reason"),
        );
    }
    out.push('\n');
}

fn skeletons<'a>(
    out: &mut String,
    groups: &BTreeMap<&str, Group<'a>>,
    label: &dyn Fn(&str) -> Option<&'a str>,
) {
    let _ = writeln!(
        out,
        "## Skeletons\n\nA skeleton whose current verdicts differ holds more than one shape.\n\n| denials | label | skeleton | current build | outcomes |\n|---|---|---|---|---|"
    );
    for (key, group) in groups {
        let outcomes: Vec<_> = OUTCOMES
            .iter()
            .filter(|k| group.count(k) > 0)
            .map(|k| format!("{k}×{}", group.count(k)))
            .collect();
        let _ = writeln!(
            out,
            "| {} | {} | `{}` | {} | {} |",
            group.denials.len(),
            label(key).unwrap_or("-"),
            key.replace('|', "\\|"),
            group.verdicts(),
            outcomes.join(", ")
        );
    }
    out.push('\n');
}

fn unlabeled<'a>(
    out: &mut String,
    groups: &BTreeMap<&str, Group<'a>>,
    label: &dyn Fn(&str) -> Option<&'a str>,
) {
    let _ = writeln!(out, "## Unlabeled skeletons\n");
    for (key, group) in groups.iter().filter(|(k, _)| label(k).is_none()) {
        let _ = writeln!(
            out,
            "### `{key}`\n\n{} denials; current build {}.\n",
            group.denials.len(),
            group.verdicts()
        );
        let mut seen = Vec::new();
        for denial in &group.denials {
            let text = excerpt(&denial.shape.command, denial.shape.trigger.as_deref());
            if seen.len() < SAMPLES && !seen.contains(&text) {
                let _ = writeln!(
                    out,
                    "- {} `{}` {}: trigger `{}`, outcome {}\n  ```\n  {}\n  ```",
                    denial.row["agent"].as_str().unwrap_or_default(),
                    denial.row["path"].as_str().unwrap_or_default(),
                    denial.row["line"],
                    denial.shape.trigger.as_deref().unwrap_or("-"),
                    denial.outcome.kind,
                    text.replace('\n', "\n  ")
                );
                seen.push(text);
            }
        }
        let _ = writeln!(
            out,
            "\n```json\n{}: {{\"label\": \"\", \"kind\": \"\", \"reason\": \"\", \"by\": \"\"}}\n```\n",
            Value::from(*key)
        );
    }
}

/// Up to 400 characters of a command, around the trigger's last path
/// component when the command names it.
fn excerpt(command: &str, trigger: Option<&str>) -> String {
    let needle = trigger
        .map(|t| t.trim_end_matches('/').rsplit('/').next().unwrap_or(t))
        .filter(|n| !n.is_empty());
    let at = needle.and_then(|n| command.find(n)).unwrap_or(0);
    let start = command[..at]
        .char_indices()
        .rev()
        .nth(150)
        .map_or(0, |(i, _)| i);
    command[start..].chars().take(400).collect()
}
