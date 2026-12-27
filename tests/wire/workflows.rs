use crate::support::Fixture;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Seek, Write},
    path::Path,
    process::{Command, Output},
};

const CHECKER: &str = env!("CARGO_BIN_EXE_agent-guard");

fn run(mut command: Command, bytes: &[u8]) -> Output {
    // Invalid arguments can make the guard exit before it reads stdin.
    let mut input = tempfile::tempfile_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    input.write_all(bytes).unwrap();
    input.rewind().unwrap();
    command.stdin(input).output().unwrap()
}

fn hook(fixture: &Fixture, runtime: &str, source: &str) -> (Output, Value) {
    let event = match runtime {
        "agy" => {
            json!({"cwd": fixture.project, "toolCall":{"name":"run_command","args":{"CommandLine":source}}})
        }
        "codex" => json!({"tool_name":"exec_command","arguments":{"cmd":source}}),
        _ => json!({"tool_name":"Bash","tool_input":{"command":source}}),
    };
    let log = Path::new(&fixture.home).join("decisions");
    let mut command = Command::new("/bin/sh");
    command
        .env_clear()
        .env("HOME", &fixture.home)
        .current_dir(&fixture.project)
        .args([
            "-c",
            r#"exec "$0" --record --runtime "$1" 3>>"$2""#,
            CHECKER,
            runtime,
        ])
        .arg(&log);
    let before = fs::read_to_string(&log).unwrap_or_default();
    let result = run(command, &serde_json::to_vec(&event).unwrap());
    let text = fs::read_to_string(log).unwrap();
    let row = serde_json::from_str(text.strip_prefix(&before).unwrap()).unwrap();
    (result, row)
}

fn rules(fixture: &Fixture, bytes: &[u8]) -> Output {
    let dir = Path::new(&fixture.home).join(".config/agent-guard");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("rules.json"), bytes).unwrap();
    let mut command = Command::new(CHECKER);
    command.arg("--check-rules");
    run(command, bytes)
}

#[test]
fn a_local_rule_only_adds_denials_across_runtimes() {
    let fixture = Fixture::new();
    assert!(
        rules(
            &fixture,
            br#"[{"command":["git","push"],"when":{"prefix":"production"}},{"command":["cat"]}]"#
        )
        .status
        .success()
    );
    for runtime in ["claude", "codex", "pi", "agy"] {
        for (source, reason) in [
            ("git -C . push production-private", Some("workflow")),
            ("git push origin", None),
            ("git stash apply", Some("bare_stash_restore")),
            ("cat .env", Some("credential_file")),
            ("cat .cargo/*.toml", Some("shell_pattern")),
        ] {
            let (result, record) = hook(&fixture, runtime, source);
            assert_eq!(
                result.status.code(),
                Some(if reason.is_some() { 2 } else { 0 }),
                "{runtime} {source}: {:?}",
                result.stderr
            );
            if let Some(id) = reason {
                assert!(
                    String::from_utf8_lossy(&result.stderr)
                        .starts_with(&format!("[policy:agent-guard/{id}] "))
                );
            } else {
                assert!(result.stderr.is_empty());
            }
            assert!(result.stdout.is_empty());
            assert_eq!(record["runtime"], runtime);
            assert_eq!(record["reason"], json!(reason));
            assert_eq!(
                record["decision"],
                if reason.is_some() { "deny" } else { "allow" }
            );
        }
    }
}

#[test]
fn rules_match_program_names_including_launchers_before_normalization() {
    let fixture = Fixture::new();
    assert!(
        rules(
            &fixture,
            br#"[
        {"command":["python3"]}, {"command":["sudo"]}, {"command":["rex","split"]},
        {"command":["git","stash"],"when":"no_operand"}
    ]"#
        )
        .status
        .success()
    );
    for (source, trigger) in [
        ("/usr/bin/python3 -V", "python3"),
        ("perl -e 'exec @ARGV' python3 -V", "python3"),
        ("env sudo true", "sudo"),
        ("sudo -v", "sudo"),
        ("rex split -- true", "rex"),
        ("git stash -q", "git"),
    ] {
        let (result, row) = hook(&fixture, "claude", source);
        assert_eq!(row["reason"], "workflow", "{source}");
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(&format!("Triggered by `{trigger}`."))
        );
    }
    assert!(hook(&fixture, "claude", "python -V").0.status.success());
    assert!(
        rules(&fixture, br#"[{"command":["rex"]},{"command":["sudo"]}]"#)
            .status
            .success()
    );
    assert_eq!(
        hook(&fixture, "claude", "rex --help").1["reason"],
        "workflow"
    );
    assert_eq!(
        hook(&fixture, "claude", "sudo true; rex kill block:first").1["reason"],
        "session_kill_by_block_id"
    );
}

#[test]
fn recording_never_writes_to_a_hook_pipe() {
    let fixture = Fixture::new();
    let mut command = Command::new("/bin/sh");
    command.env_clear().env("HOME", &fixture.home).args([
        "-c",
        r#"exec "$0" --record --runtime claude 3>&1"#,
        CHECKER,
    ]);
    let result = run(
        command,
        br#"{"tool_name":"Bash","tool_input":{"command":"true"}}"#,
    );
    assert!(result.status.success());
    assert!(result.stdout.is_empty());
}

#[test]
fn records_include_gap_categories_without_submitted_values() {
    let fixture = Fixture::new();
    let (error, row) = hook(&fixture, "unsupported", "true");
    assert_eq!(error.status.code(), Some(2));
    assert_eq!(row["decision"], "error");
    assert_eq!(row["reason"], "usage");
    let (result, mut record) = hook(&fixture, "claude", "unmodeled-private argument-private");
    assert!(result.status.success());
    assert!(
        record
            .as_object_mut()
            .unwrap()
            .remove("elapsed_us")
            .unwrap()
            .is_u64()
    );
    assert_eq!(
        record,
        json!({"runtime":"claude","reason":null,"decision":"allow","gaps":["unknown_program"]})
    );
}

#[test]
fn claude_git_writes_keep_their_context_and_other_checks() {
    let fixture = Fixture::new();
    assert!(
        rules(
            &fixture,
            br#"[{"command":["git","push"],"when":{"prefix":"production"}}]"#
        )
        .status
        .success()
    );
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../fixtures/claude-sandbox-git.json")).unwrap();
    for row in cases {
        let event = json!({"tool_name":"Bash","tool_input":row["input"]});
        let mut command = Command::new(CHECKER);
        command
            .env_clear()
            .env("HOME", &fixture.home)
            .current_dir(&fixture.project)
            .args(["--runtime", "claude", "--claude-sandbox-git"]);
        let output = run(command, &serde_json::to_vec(&event).unwrap());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(output.stdout.is_empty(), "{row}");
        if let Some(id) = row["reason"].as_str() {
            assert_eq!(output.status.code(), Some(2), "{row}");
            assert!(
                error.starts_with(&format!("[policy:agent-guard/{id}] ")),
                "{row}: {error}"
            );
            assert_eq!(
                error.contains("dangerouslyDisableSandbox"),
                id == "keep_git_context",
                "{row}"
            );
        } else {
            assert!(
                output.status.success() && error.is_empty(),
                "{row}: {error}"
            );
        }
    }
}

#[test]
fn claude_git_check_requires_its_hook_option_and_runtime() {
    let fixture = Fixture::new();
    assert!(
        hook(&fixture, "claude", "git push | tail")
            .0
            .status
            .success()
    );
    let mut command = Command::new(CHECKER);
    command
        .env_clear()
        .env("HOME", &fixture.home)
        .current_dir(&fixture.project)
        .args(["--runtime", "pi", "--claude-sandbox-git"]);
    let output = run(
        command,
        br#"{"tool_name":"Bash","tool_input":{"command":"true"}}"#,
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stderr.starts_with(b"[error:agent-guard/usage]"));
}

#[test]
fn invalid_rules_block_until_replaced_and_agents_cannot_replace_them() {
    let fixture = Fixture::new();
    for bytes in [
        &br#"[{"command":["git"],"allow":true}]"#[..],
        br#"[{"command":[]}]"#,
        br#"[{"command":["x"],"when":{"prefix":""}}]"#,
    ] {
        assert_eq!(rules(&fixture, bytes).status.code(), Some(2));
        let (output, record) = hook(&fixture, "claude", "true");
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(record["reason"], "rules_fault");
    }
    assert!(
        rules(&fixture, br#"[{"command":["deploy"],"when":"no_operand"}]"#)
            .status
            .success()
    );
    for (source, id) in [
        ("deploy", "workflow"),
        ("rm -r ~/.config/agent-guard", "declaration_change"),
        (
            "printf '[]' > ~/.config/agent-guard/rules.json",
            "declaration_change",
        ),
    ] {
        assert_eq!(hook(&fixture, "claude", source).1["reason"], id, "{source}");
    }
    assert!(
        hook(&fixture, "claude", "deploy preview")
            .0
            .status
            .success()
    );
}
