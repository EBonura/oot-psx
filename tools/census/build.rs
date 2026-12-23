#[path = "src/identity.rs"]
mod identity;

fn main() {
    for input in ["Cargo.toml", "Cargo.lock", "build.rs", "src"] {
        println!("cargo:rerun-if-changed={input}");
    }
    let root = std::env::var_os("CARGO_MANIFEST_DIR").expect("package directory");
    let hash = identity::fingerprint(std::path::Path::new(&root)).expect("complete tool source");
    println!("cargo:rustc-env=CENSUS_COMPILED_SOURCE_FNV64={hash:016x}");
}
