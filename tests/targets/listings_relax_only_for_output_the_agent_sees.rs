#[test]
fn listings_relax_only_for_output_the_agent_sees() {
    crate::program_contract::partition(
        "destination",
        include_str!("../fixtures/rust-output-destinations.json"),
    );
}
