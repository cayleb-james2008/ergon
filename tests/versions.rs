//! The Windows app and its setup carry the same version as Ergon itself: Windows shows theirs.

#[test]
fn the_windows_crates_have_ergons_version() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for dir in ["windows-installer", "windows-desktop"] {
        let toml = std::fs::read_to_string(root.join(dir).join("Cargo.toml")).unwrap();
        let version = toml.lines().find_map(|l| l.strip_prefix("version = ")).unwrap().trim_matches('"');
        assert_eq!(version, env!("CARGO_PKG_VERSION"), "{dir}/Cargo.toml");
    }
}
