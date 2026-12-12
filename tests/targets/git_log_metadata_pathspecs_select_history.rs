#[test]
fn git_log_metadata_pathspecs_select_history() {
    crate::program_contract::partition(
        "history",
        include_str!("../fixtures/rust-git-log-history-pathspec.json"),
    );
}
