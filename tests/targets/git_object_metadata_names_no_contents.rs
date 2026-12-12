#[test]
fn git_object_metadata_names_no_contents() {
    crate::program_contract::partition(
        "object-metadata",
        include_str!("../fixtures/rust-git-object-metadata.json"),
    );
}
