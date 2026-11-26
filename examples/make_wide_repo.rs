//! `cargo run --example make_wide_repo -- <dir> [branches]`: build a test
//! repository with many parallel branches (see `sample::create_wide_repo`).
fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("target directory");
    let n = args.next().and_then(|s| s.parse().ok()).unwrap_or(16);
    gitsquid::sample::create_wide_repo(std::path::Path::new(&dir), n).unwrap();
    println!("created {dir} with {n} parallel branches");
}
