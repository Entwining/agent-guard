use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("lifecycle-{name}-{}", std::process::id()));
        fs::create_dir_all(root.join("home")).unwrap();
        Self { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn fault(&self, mode: &str) -> (Output, Duration) {
        let started = Instant::now();
        let output = Command::new(env!("CARGO_BIN_EXE_agent-guard-rust-fixture-worker"))
            .args([mode])
            .arg(self.root.join("pid"))
            .env("HOME", self.home())
            .output()
            .unwrap();
        (output, started.elapsed())
    }

    fn elapsed_in_child(&self) -> Duration {
        Duration::from_micros(
            fs::read_to_string(self.root.join("pid.elapsed"))
                .unwrap()
                .parse()
                .unwrap(),
        )
    }

    fn entry(&self, home: &str) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_agent-guard"));
        command
            .current_dir(self.home())
            .env_clear()
            .env("HOME", home);
        command
    }

    fn event(&self, consumer: &str, event: &[u8]) -> Output {
        let mut child = self
            .entry(self.home().to_str().unwrap())
            .args(["--runtime", consumer])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let written = child.stdin.take().unwrap().write_all(event);
        let output = child.wait_with_output().unwrap();
        written.unwrap();
        output
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn blocked_by_entry_fault(output: &Output, id: &str) {
    let markers: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/rust-reason-markers.json")).unwrap();
    let detail = markers["entry"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap()["detail"]
        .as_str()
        .unwrap();
    let advice: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/rust-refusal-advice.json")).unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{id}: {stderr}");
    assert!(output.stdout.is_empty(), "{id}");
    assert!(
        stderr.starts_with(&format!("[error:agent-guard/{id}] ")),
        "{id}: {stderr}"
    );
    assert!(stderr.contains(&format!("({detail})")), "{id}: {stderr}");
    for field in ["alternative", "report_step"] {
        assert!(stderr.contains(advice["entry_fault"][field].as_str().unwrap()));
    }
}

#[test]
fn stalled_check_renders_its_own_deadline() {
    let fixture = Fixture::new("check-stall");
    let (output, _) = fixture.fault("check-stall");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("[error:agent-guard/deadline] "),
        "{stderr}"
    );
    assert!(stderr.contains("could not complete this check"));
    assert!(output.stdout.is_empty());
    let elapsed = fixture.elapsed_in_child();
    assert!(
        elapsed >= agent_guard_rust::entry::CHECKER_TIMEOUT
            && elapsed < agent_guard_rust::entry::ENTRY_TIMEOUT,
        "elapsed={elapsed:?}"
    );
}

#[test]
fn entry_deadline_blocks_a_call_the_check_never_finishes() {
    let fixture = Fixture::new("entry-stall");
    let (output, elapsed) = fixture.fault("entry-stall");
    blocked_by_entry_fault(&output, "checker_incomplete");
    // The consumer's own timeout, 4.5 s in the Pi extension, must never decide the call.
    assert!(
        elapsed >= agent_guard_rust::entry::ENTRY_TIMEOUT && elapsed < Duration::from_millis(4500),
        "elapsed={elapsed:?}"
    );
}

#[test]
fn checker_panic_blocks_without_its_report() {
    let fixture = Fixture::new("entry-panic");
    let (output, _) = fixture.fault("entry-panic");
    blocked_by_entry_fault(&output, "checker_incomplete");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("fixture checker panic") && !stderr.contains("panicked"));
}

#[test]
fn relative_home_blocks_before_evaluation() {
    let fixture = Fixture::new("home");
    fs::create_dir_all(fixture.home().join("home")).unwrap();
    // HOME is checked before the event is read, so writing one would race the exit.
    let output = fixture
        .entry("home")
        .args(["--runtime", "claude"])
        .output()
        .unwrap();
    blocked_by_entry_fault(&output, "relative_home");
}

#[test]
fn entry_publishes_each_outcome_on_its_channel() {
    let fixture = Fixture::new("outcomes");
    let malformed = "needs an update for this runtime's hook event";
    for consumer in ["claude", "codex", "pi"] {
        for (event, status, marker, reason) in [
            (br#"{"tool_name":"Bash","tool_input":{"command":"true"}}"#.as_slice(), 0, "", ""),
            (br#"{"tool_name":"Bash","tool_input":{"command":"ls Library/Containers/synthetic"}}"#.as_slice(), 2, "[policy:agent-guard/app_data] ", "protected macOS app-data"),
            (br#"{"tool_name":"Bash","tool_input":{"command":"printenv"}}"#.as_slice(), 2, "[policy:agent-guard/variable_dump] ", "dumps environment"),
            (b"{", 2, "[error:agent-guard/malformed_input] ", malformed),
        ] {
            for trailing_newline in [false, true] {
                let mut bytes = event.to_vec();
                if trailing_newline {
                    bytes.push(b'\n');
                }
                let output = fixture.event(consumer, &bytes);
                assert_eq!(output.status.code(), Some(status), "{consumer} {reason}");
                assert!(output.stdout.is_empty());
                if status == 0 {
                    assert!(output.stderr.is_empty());
                } else {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    assert!(stderr.starts_with(marker), "{consumer}: {stderr}");
                    assert!(stderr.contains(reason));
                }
            }
        }
    }
}
