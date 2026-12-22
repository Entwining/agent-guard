use agent_guard_rust::{CoverageGap, Outcome};

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "needs the errno macOS returns for an overlong path"
)]
fn doubled_values_past_the_expansion_bounds_leave_their_command_unchecked() {
    crate::program_contract::partition_with(
        "value-bounds",
        include_str!("../fixtures/rust-expansion-value-bounds.json"),
        |row, evaluation| {
            if row["expected"] == "UC" {
                assert!(
                    matches!(
                        &evaluation.outcome,
                        Outcome::CoverageInsufficient {
                            cause: CoverageGap::InspectionBudget,
                            ..
                        }
                    ),
                    "{}: {:?}",
                    row["id"],
                    evaluation.outcome
                );
            }
        },
    );
}
