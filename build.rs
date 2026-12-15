//! Embeds the release source identity (set by scripts/build-release.sh) into
//! the version string. Development builds state that no identity was recorded.
fn main() {
    println!("cargo:rerun-if-env-changed=SANTA_SOURCE_COMMIT");
    println!("cargo:rerun-if-env-changed=SANTA_SOURCE_TREE");
    let v = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let commit = std::env::var("SANTA_SOURCE_COMMIT").unwrap_or_default();
    let tree = std::env::var("SANTA_SOURCE_TREE").unwrap_or_default();
    let ok = |s: &str| (s.len() == 40 || s.len() == 64) && s.bytes().all(|c| c.is_ascii_hexdigit());
    let (line, c) = if ok(&commit) && ok(&tree) {
        (format!("{v} (source commit {commit}, tree {tree})"), commit)
    } else {
        (
            format!("{v} (development build; source identity not recorded)"),
            String::new(),
        )
    };
    println!("cargo:rustc-env=SANTA_VERSION_LINE={line}");
    println!("cargo:rustc-env=SANTA_SOURCE_COMMIT_EMBEDDED={c}");
    println!(
        "cargo:rustc-env=SANTA_SOURCE_TREE_EMBEDDED={}",
        if c.is_empty() { String::new() } else { tree }
    );
}
