//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    // Only the distribution build carries an embedded source archive.
    println!("cargo:rerun-if-env-changed=SMOOTH_SETUP_SOURCE");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("source.zip");
    if let Some(archive) = std::env::var_os("SMOOTH_SETUP_SOURCE") {
        let archive = std::path::PathBuf::from(archive);
        println!("cargo:rerun-if-changed={}", archive.display());
        std::fs::copy(archive, out).expect("package source archive");
    } else {
        std::fs::write(out, []).expect("empty source placeholder");
    }
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set("CompanyName", env!("CARGO_PKG_AUTHORS")).set("Comments", env!("CARGO_PKG_HOMEPAGE"));
    r.set_icon("res/smooth.ico").set_manifest_file("res/smooth.manifest").set("ProductName", "Smooth").set("FileDescription", "Smooth").set("LegalCopyright", "Smooth contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
