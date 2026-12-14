use crate::program_contract as contract;

const ROWS: &str = include_str!("../fixtures/rust-process-environment.json");

#[test]
fn ps_environment_options_refuse_with_a_listing_alternative() {
    contract::partition("environment", ROWS);
}

#[test]
fn ps_listings_without_environments_proceed() {
    contract::partition("listing", ROWS);
}
