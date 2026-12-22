const ROWS: &str = include_str!("../fixtures/rust-rex-session-kill.json");

#[test]
fn block_ids_given_to_session_kills_are_refused() {
    crate::program_contract::partition("block-id", ROWS);
}

#[test]
fn protection_denials_come_before_the_session_kill() {
    crate::program_contract::partition("protection-first", ROWS);
}

#[test]
fn session_kills_and_other_commands_proceed() {
    crate::program_contract::partition("permitted", ROWS);
}
