#[test]
fn find_depth_bounds_the_walk() {
    crate::program_contract::partition(
        "depth",
        include_str!("../fixtures/rust-find-depth-bounds.json"),
    );
}
