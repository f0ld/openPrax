fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set("ProductName", "openPrax")
            .set("FileDescription", "openPrax (Befehlszeile)")
            .set("LegalCopyright", "openPrax contributors, GPL-3.0-or-later")
            .set_language(0x0407)
            .compile()
            .expect("Windows resources must compile");
    }
}
