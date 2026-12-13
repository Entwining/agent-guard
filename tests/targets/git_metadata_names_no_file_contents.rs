#[test]
fn git_history_pathspecs_select_commits() {
    crate::program_contract::partition(
        "history",
        include_str!("../fixtures/rust-git-metadata.json"),
    );
}

#[test]
fn git_object_metadata_reads_no_contents() {
    crate::program_contract::partition(
        "object-metadata",
        include_str!("../fixtures/rust-git-metadata.json"),
    );
}
