use agent_guard_rust::{Coverage, CoverageGap};

#[test]
fn loop_repeats_stop_at_the_expansion_budget() {
    crate::program_contract::partition_with(
        "budget",
        include_str!("../fixtures/rust-loop-repeat-budget.json"),
        |row, evaluation| {
            assert!(
                matches!(&evaluation.coverage, Coverage::LimitedPreflight(gaps)
                    if gaps.contains(&CoverageGap::InspectionBudget)),
                "{}: {:?}",
                row["id"],
                evaluation.coverage
            );
        },
    );
}
