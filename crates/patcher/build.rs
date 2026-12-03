fn main() {
    let dll = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/x86_64-pc-windows-gnu/release/ryzafr.dll");
    println!("cargo:rerun-if-changed={}", dll.display());
    println!("cargo::rustc-check-cfg=cfg(embedded_dll)");
    if dll.exists() {
        println!("cargo:rustc-cfg=embedded_dll");
        println!("cargo:rustc-env=RYZAFR_DLL_PATH={}", dll.canonicalize().unwrap().display());
    }
}
