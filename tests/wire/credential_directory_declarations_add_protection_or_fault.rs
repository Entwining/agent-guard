use crate::support;

use agent_guard_rust::{
    CheckError, CheckErrorKind,
    adapters::{Consumer, render},
};
use std::{
    fs,
    io::Write,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Stdio},
};

const DECLARATION: &str = "agent-guard/credential-directories.json";

/// Runs the native checker on a shell command with the synthetic HOME and,
/// when given, `XDG_CONFIG_HOME`; no other config location reaches it.
fn check(
    fixture: &support::Fixture,
    consumer: &str,
    command: &str,
    config_home: Option<&Path>,
) -> (i32, String) {
    let mut checker = Command::new(env!("CARGO_BIN_EXE_agent-guard-native"));
    checker
        .args(["--checker", "--runtime", consumer, "--cwd"])
        .arg(&fixture.project)
        .env("HOME", &fixture.home);
    for variable in agent_guard_rust::record::ConfigVariable::ALL {
        checker.env_remove(variable.name());
    }
    if let Some(config_home) = config_home {
        checker.env("XDG_CONFIG_HOME", config_home);
    }
    let mut child = checker
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let event = serde_json::json!({"tool_name":"Bash","tool_input":{"command":command}});
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&event).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.stdout.is_empty(), "{command}");
    (
        output.status.code().unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

fn declare(config_home: &Path, contents: &[u8]) {
    let path = config_home.join(DECLARATION);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn session(fixture: &support::Fixture) -> String {
    let path = format!("{}/.config/twg/session.json", fixture.home);
    fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
    fs::write(&path, "SYNTHETIC_CANARY\n").unwrap();
    format!("cat {path}")
}

#[test]
fn a_declaration_that_cannot_be_read_blocks_every_call() {
    for contents in [
        &b"not json"[..],
        b"",
        br#"{"directories":["~/.config/twg"]}"#,
        br#"["~/.config/twg", 1]"#,
        br#"["config/twg"]"#,
        br#"["~"]"#,
        br#"["/"]"#,
        br#"["~/.config/twg\u0000"]"#,
        br#"["~/.config/twg\u0000/.."]"#,
        br#"["~/"]"#,
    ] {
        let fixture = support::Fixture::new();
        let config_home = Path::new(&fixture.home).join(".config");
        declare(&config_home, contents);
        for (consumer, kind) in [
            ("claude", Consumer::Claude),
            ("codex", Consumer::Codex),
            ("pi", Consumer::Pi),
        ] {
            let expected = render(
                kind,
                &Err(CheckError {
                    kind: CheckErrorKind::DeclarationFault,
                }),
            );
            let (status, stderr) = check(&fixture, consumer, "ls", None);
            let contents = String::from_utf8_lossy(contents);
            assert_eq!(status, 2, "{consumer} {contents}");
            assert_eq!(stderr, expected.stderr, "{consumer} {contents}");
        }
    }
    // A directory where the file belongs cannot be read as a declaration.
    let fixture = support::Fixture::new();
    fs::create_dir_all(Path::new(&fixture.home).join(".config").join(DECLARATION)).unwrap();
    let (status, stderr) = check(&fixture, "codex", "ls", None);
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[error:agent-guard/declaration_fault] "));
    // Nor can a link whose target is missing.
    let fixture = support::Fixture::new();
    let config = Path::new(&fixture.home).join(".config/agent-guard");
    fs::create_dir_all(&config).unwrap();
    symlink(
        Path::new(&fixture.home).join("missing.json"),
        config.join("credential-directories.json"),
    )
    .unwrap();
    let (status, stderr) = check(&fixture, "codex", "ls", None);
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[error:agent-guard/declaration_fault] "));
}

#[test]
fn without_a_declaration_no_directory_is_added() {
    let fixture = support::Fixture::new();
    let read = session(&fixture);
    assert_eq!(check(&fixture, "codex", &read, None), (0, String::new()));
    fs::create_dir_all(Path::new(&fixture.home).join(".config/agent-guard")).unwrap();
    assert_eq!(check(&fixture, "codex", &read, None), (0, String::new()));
    // A file where the directory belongs leaves no place for a declaration.
    let fixture = support::Fixture::new();
    let read = session(&fixture);
    fs::write(Path::new(&fixture.home).join(".config/agent-guard"), "").unwrap();
    assert_eq!(check(&fixture, "codex", &read, None), (0, String::new()));
}

#[test]
fn declared_directories_follow_home_and_the_xdg_configuration_home() {
    let fixture = support::Fixture::new();
    let read = session(&fixture);
    let home_config = Path::new(&fixture.home).join(".config");
    declare(&home_config, br#"["~/.config/twg"]"#);
    let (status, stderr) = check(&fixture, "codex", &read, None);
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[policy:agent-guard/credential_file] "));

    // `XDG_CONFIG_HOME` moves the declaration, so the one under `~/.config`
    // no longer applies.
    let xdg = Path::new(&fixture.home).join("xdg");
    fs::create_dir_all(&xdg).unwrap();
    assert_eq!(
        check(&fixture, "codex", &read, Some(&xdg)),
        (0, String::new())
    );
    declare(
        &xdg,
        format!(r#"["{}/.config/twg/"]"#, fixture.home).as_bytes(),
    );
    let (status, stderr) = check(&fixture, "codex", &read, Some(&xdg));
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[policy:agent-guard/credential_file] "));
    let remove = format!("rm {}", xdg.join(DECLARATION).display());
    let (status, stderr) = check(&fixture, "codex", &remove, Some(&xdg));
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[policy:agent-guard/declaration_change] "));
}

#[test]
fn a_declaration_linked_from_dotfiles_is_protected_where_it_is_stored() {
    let fixture = support::Fixture::new();
    let read = session(&fixture);
    let stored = Path::new(&fixture.home).join("dotfiles/agent-guard");
    fs::create_dir_all(&stored).unwrap();
    fs::write(
        stored.join("credential-directories.json"),
        br#"["~/.config/twg"]"#,
    )
    .unwrap();
    symlink(
        &stored,
        Path::new(&fixture.home).join(".config/agent-guard"),
    )
    .unwrap();
    let (status, stderr) = check(&fixture, "codex", &read, None);
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[policy:agent-guard/credential_file] "));
    let edit = format!(
        "printf '[]' > {}",
        stored.join("credential-directories.json").display()
    );
    let (status, stderr) = check(&fixture, "codex", &edit, None);
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[policy:agent-guard/declaration_change] "));

    // Before the declaration exists, it is created where the linked
    // configuration home leads.
    let fixture = support::Fixture::new();
    let stored = Path::new(&fixture.home).join("dotfiles/config");
    fs::create_dir_all(&stored).unwrap();
    let config_home = Path::new(&fixture.home).join("xdg");
    symlink(&stored, &config_home).unwrap();
    let create = format!("printf '[]' > {}", stored.join(DECLARATION).display());
    let (status, stderr) = check(&fixture, "codex", &create, Some(&config_home));
    assert_eq!(status, 2);
    assert!(stderr.starts_with("[policy:agent-guard/declaration_change] "));
}
