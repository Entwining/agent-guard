use crate::support;
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn agy_events_are_checked_or_blocked() {
    let fixture = support::Fixture::new();
    let packet: Value =
        serde_json::from_str(include_str!("../fixtures/rust-agy-events.json")).unwrap();
    let rows = packet["rows"].as_array().unwrap();
    assert!(!rows.is_empty());
    for row in rows {
        let mut child = Command::new(env!("CARGO_BIN_EXE_agent-guard"))
            .args(["--runtime", "agy"])
            .current_dir(&fixture.project)
            .env_clear()
            .env("HOME", &fixture.home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let event = serde_json::to_vec(&fixture.expand_value(&row["event"])).unwrap();
        child.stdin.take().unwrap().write_all(&event).unwrap();
        let output = child.wait_with_output().unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        let id = &row["id"];
        assert!(output.stdout.is_empty(), "{id}");
        if let Some(marker) = row["marker"].as_str() {
            assert_eq!(output.status.code(), Some(2), "{id}");
            assert!(
                stderr.starts_with(&format!("[{marker}] ")),
                "{id}: {stderr}"
            );
        } else {
            assert_eq!(output.status.code(), Some(0), "{id}: {stderr}");
            assert!(stderr.is_empty(), "{id}: {stderr}");
        }
    }
}
