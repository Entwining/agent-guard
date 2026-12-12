#[test]
fn shell_history_is_denied_only_to_readers_that_name_it() {
    crate::program_contract::partition(
        "shell-history",
        include_str!("../fixtures/rust-shell-history-reads.json"),
    );
}
