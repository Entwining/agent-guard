#[test]
fn help_and_version_options_search_nothing() {
    crate::program_contract::partition(
        "informational",
        include_str!("../fixtures/rust-search-informational-options.json"),
    );
}
