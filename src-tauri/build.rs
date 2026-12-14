// RUSTSEC-2024-0429 was backported without changing GLib's package version.
// Review this pin when migrating off GTK 3 or updating the gtk-rs patch.
fn verify_glib(lock: &str) {
    const REV: &str = "ea720152f28e293ef4362ee844ee5cc499f32d2a";
    let expected = format!("git+https://github.com/gtk-rs/gtk-rs-core?rev={REV}#{REV}");
    let lock: toml::Table = toml::from_str(lock).expect("invalid Cargo.lock");
    let packages = lock["package"].as_array().expect("missing Cargo packages");
    let mut glib = packages
        .iter()
        .filter(|p| p["name"].as_str() == Some("glib"));
    let source = glib
        .next()
        .and_then(|p| p.get("source"))
        .and_then(|s| s.as_str());
    assert!(
        source == Some(expected.as_str()) && glib.next().is_none(),
        "Review the GLib dependency for RUSTSEC-2024-0429. Expected only the GTK 3 backport {REV}."
    );
}

fn main() {
    println!("cargo:rerun-if-changed=../Cargo.lock");
    verify_glib(include_str!("../Cargo.lock"));
    tauri_build::build()
}
