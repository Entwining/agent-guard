const ROWS: &str = include_str!("../fixtures/rust-git-stash-restore.json");

#[test]
fn implicit_stash_restores_are_refused() {
    crate::program_contract::partition("implicit", ROWS);
}

#[test]
fn explicit_entries_and_other_commands_proceed() {
    crate::program_contract::partition("permitted", ROWS);
}
