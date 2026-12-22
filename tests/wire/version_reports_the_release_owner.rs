use std::process::Command;

#[test]
fn version_reports_the_release_owner() {
    let output = Command::new(env!("CARGO_BIN_EXE_agent-guard"))
        .arg("--version")
        .output()
        .unwrap_or_else(|error| panic!("offline binary should start: {error}"));
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        format!("agent-guard {}\n", include_str!("../../VERSION").trim()).as_bytes()
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn unsupported_invocations_fail_without_stdout() {
    // A usage failure becomes a hook's blocking reason, so it carries a marker
    // and a recovery.
    let usage = "[error:agent-guard/usage] The hook command is not a supported agent-guard invocation, so this call is blocked. Ask the checker owner to call `agent-guard --runtime claude|codex|pi|agy` as described in docs/setup.md, then recheck the call.\n";
    for (arguments, stderr) in [
        (vec!["--checker"], usage),
        (vec!["--version", "extra"], usage),
        (vec!["--runtime", "unknown"], usage),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_agent-guard"))
            .args(&arguments)
            .output()
            .unwrap_or_else(|error| panic!("offline binary should start: {error}"));
        assert_eq!(output.status.code(), Some(2), "arguments: {arguments:?}");
        assert!(output.stdout.is_empty(), "arguments: {arguments:?}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), stderr);
    }
}

#[test]
fn checker_reports_rendered_refusals_and_failures_as_rejections() {
    use std::{fs, io::Write, process::Stdio};
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("entry-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    for consumer in ["claude", "codex", "pi"] {
        for (event, check_status) in [
            (r#"{"tool_name":"Bash","tool_input":{"command":"true"}}"#, 0),
            (
                r#"{"tool_name":"Bash","tool_input":{"command":"printenv"}}"#,
                2,
            ),
            ("{", 2),
        ] {
            let mut child = Command::new(env!("CARGO_BIN_EXE_agent-guard"))
                .args(["--checker", "--runtime", consumer, "--cwd"])
                .arg(&home)
                .env("HOME", &home)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(event.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert_eq!(output.status.code(), Some(check_status), "{consumer}");
            if check_status == 0 {
                assert!(output.stdout.is_empty() && output.stderr.is_empty());
            } else {
                assert!(![output.stdout, output.stderr].concat().is_empty());
            }
        }
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn native_protocol_uses_file_path_for_every_consumer() {
    use std::{fs, io::Write, process::Stdio};
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("native-fields-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    for consumer in ["claude", "codex", "pi"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_agent-guard"))
            .args(["--checker", "--runtime", consumer, "--cwd"])
            .arg(&home)
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(br#"{"tool_name":"Read","tool_input":{"file_path":"public"}}"#)
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{consumer}");
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn native_advice_matches_go_text_and_json_bytes() {
    use std::{fs, io::Write, process::Stdio};
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("native-advice-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-guard"))
        .args(["--checker", "--runtime", "claude", "--cwd"])
        .arg(&home)
        .env("HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            br#"{"tool_name":"Bash","tool_input":{"command":"rg -r replacement needle ./public"}}"#,
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"hookSpecificOutput\":{\"hookEventName\":\"PreToolUse\",\"additionalContext\":\"rg -r means --replace. Drop -r; use -n for line numbers, or spell --replace VALUE for an intentional replacement.\"}}\n");
    assert!(output.stderr.is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn native_protocol_checks_codex_shell_and_rejects_other_raw_envelopes() {
    use std::{fs, io::Write, process::Stdio};
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("native-schema-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    for (consumer, event, expected) in [
        (
            "codex",
            r#"{"name":"exec_command","arguments":{"cmd":"true"}}"#,
            0,
        ),
        ("pi", r#"{"toolName":"bash","input":{"command":"true"}}"#, 2),
        ("claude", r#"{"tool_input":{"command":"true"}}"#, 0),
        ("claude", r#"{"tool_name":"Outside","tool_input":null}"#, 2),
        (
            "codex",
            r#"{"tool_name":"exec_command","tool_input":{"cmd":"cat .env"}}"#,
            2,
        ),
    ] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_agent-guard"))
            .args(["--checker", "--runtime", consumer, "--cwd"])
            .arg(&home)
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(event.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(expected), "{consumer} {event}");
    }
    fs::remove_dir_all(home).unwrap();
}
