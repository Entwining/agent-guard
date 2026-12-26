use crate::support;
use agent_guard_rust::filesystem::{DiskProbe, Probe};

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "needs the errno macOS returns for an overlong path"
)]
fn disk_readlink_errno_partitions_match_go() {
    let mut probe = DiskProbe;
    let fixture = support::Fixture::new();
    let root = fixture.root.join("fs-errno");
    std::fs::create_dir_all(&root).unwrap();
    let file = root.join("ordinary");
    std::fs::write(&file, "public").unwrap();
    for path in [
        file.clone(),
        root.join("absent"),
        file.join("child"),
        root.join("x".repeat(1024)),
    ] {
        assert_eq!(probe.read_link(&path).unwrap(), None, "{}", path.display());
    }
    let a = root.join("a");
    let b = root.join("b");
    std::os::unix::fs::symlink(&b, &a).unwrap();
    std::os::unix::fs::symlink(&a, &b).unwrap();
    for path in [a.clone(), a.join("child")] {
        assert!(probe.stat(&path).is_err(), "{}", path.display());
    }
    // A direct readlink returns the link bytes; traversing a cyclic parent fails.
    assert!(probe.read_link(&a.join("child")).is_err());
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "uses Darwin's overlong path handling"
)]
fn overlong_search_roots_still_check_filters() {
    let fixture = support::Fixture::new();
    let context = fixture.context(&serde_json::json!({"consumer":"codex", "cwd":"$P"}));
    for (glob, expected) in [("*.ts", "N"), (".env", "D")] {
        let command = format!("rg -g '{glob}' foo {}", "x".repeat(1024));
        let bytes = serde_json::to_vec(
            &serde_json::json!({"tool_name":"Bash","tool_input":{"command":command}}),
        )
        .unwrap();
        let result = agent_guard_rust::evaluate(agent_guard_rust::Event {
            bytes: &bytes,
            context: &context,
            probe: &mut DiskProbe,
        });
        assert_eq!(support::class(&result), expected, "{result:?}");
    }
}
