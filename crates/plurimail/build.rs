mod build_locales;

fn main() {
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=build_locales.rs");
    build_locales::generate(std::path::Path::new(&std::env::var_os("OUT_DIR").unwrap()));
    #[cfg(feature = "desktop")]
    tauri_build::build();
}
