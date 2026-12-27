use super::mentions;
use agent_guard_rust::{record::HostFacts, shell};
use serde_json::Value;

pub(super) fn choose(
    calls: &[(String, Value, String, Option<String>)],
    reason: &str,
    recorded: Option<&str>,
    cwd: &str,
    home: &str,
) -> Option<usize> {
    if calls.len() <= 1 {
        return calls.first().map(|_| 0);
    }
    let rule = format!("deny:{reason}");
    if let Some(path) = recorded.filter(|p| p.starts_with('/')) {
        // A different call in the batch may still have the old reason ID.
        if let Some((i, _)) = calls
            .iter()
            .enumerate()
            .filter(|(_, (.., trigger))| trigger.as_deref() == Some(path))
            .min_by_key(|(_, (.., verdict, _))| verdict != &rule)
        {
            return Some(i);
        }
        // A direct read can replace the filter trigger on replay.
        let host = HostFacts {
            home,
            user: None,
            config_dirs: &[],
        };
        if let Some((i, _)) = calls
            .iter()
            .enumerate()
            .filter(|(_, (_, input, ..))| {
                input["cmd"].as_str().is_some_and(|cmd| {
                    shell::observe(cmd, home, cwd, true)
                        .and_then(|obs| obs.script.names_read(path, host))
                        .unwrap_or(false)
                })
            })
            .min_by_key(|(_, (.., verdict, _))| !verdict.starts_with("deny:"))
        {
            return Some(i);
        }
    }
    calls
        .iter()
        .position(|(.., verdict, _)| verdict == &rule)
        .or_else(|| {
            let trigger = recorded?;
            calls.iter().position(|(_, input, ..)| {
                input["cmd"]
                    .as_str()
                    .is_some_and(|cmd| mentions(cmd, trigger, home))
            })
        })
        .or_else(|| {
            calls
                .iter()
                .position(|(.., verdict, _)| verdict.starts_with("deny:"))
        })
}
