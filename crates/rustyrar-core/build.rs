fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The UnRAR C++ code uses the Windows crypto API, and unrar_sys does not link it itself.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        println!("cargo:rustc-link-lib=advapi32");
    }
}
