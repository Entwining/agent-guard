use agent_guard_rust::adapters::Consumer;

const CONSUMERS: [Consumer; 4] = [
    Consumer::Claude,
    Consumer::Codex,
    Consumer::Pi,
    Consumer::Agy,
];

#[path = "wire/agy_events_are_checked_or_blocked.rs"]
pub mod agy_events_are_checked_or_blocked;
#[path = "wire/consumer_path_spellings_reach_the_opened_file.rs"]
pub mod consumer_path_spellings_reach_the_opened_file;
#[path = "wire/credential_directory_declarations_add_protection_or_fault.rs"]
pub mod credential_directory_declarations_add_protection_or_fault;
#[path = "wire/denials_name_their_trigger.rs"]
pub mod denials_name_their_trigger;
#[path = "wire/detector_success_and_failure.rs"]
pub mod detector_success_and_failure;
#[path = "support/differential.rs"]
pub mod differential;
#[path = "wire/every_legacy_row_is_accounted_for.rs"]
pub mod every_legacy_row_is_accounted_for;
#[path = "wire/expired_evaluation_deadline_blocks_every_consumer.rs"]
pub mod expired_evaluation_deadline_blocks_every_consumer;
#[path = "wire/failures_block_from_consumer_wire.rs"]
pub mod failures_block_from_consumer_wire;
#[path = "wire/invalid_json_keeps_failure_without_echoing_input.rs"]
pub mod invalid_json_keeps_failure_without_echoing_input;
#[path = "wire/jsonl_dev_contract_and_parser_boundary.rs"]
pub mod jsonl_dev_contract_and_parser_boundary;
#[path = "wire/native_limits_are_completed_refusals.rs"]
pub mod native_limits_are_completed_refusals;
#[path = "wire/non_object_tool_inputs_fail_the_check.rs"]
pub mod non_object_tool_inputs_fail_the_check;
#[path = "support/batch6.rs"]
pub mod program_contract;
#[path = "wire/reason_markers_follow_the_public_table.rs"]
pub mod reason_markers_follow_the_public_table;
#[path = "wire/shell.rs"]
pub mod shell;
pub(crate) mod support;
#[path = "wire/tool_names_follow_go_case_folding.rs"]
pub mod tool_names_follow_go_case_folding;
#[path = "wire/tool_names_follow_go_simple_rune_mapping.rs"]
pub mod tool_names_follow_go_simple_rune_mapping;
#[path = "wire/version_reports_the_release_owner.rs"]
pub mod version_reports_the_release_owner;

#[path = "wire/workflows.rs"]
mod workflows;
