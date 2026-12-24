fn main() {
    // Element names for the end-to-end tests' element search (P3-11). Release
    // builds leave them out, unless the tests themselves run in release mode:
    // the Release workflow sets OPENPRAX_UI_TEST for its test step only.
    println!("cargo:rerun-if-env-changed=OPENPRAX_UI_TEST");
    let debug = std::env::var("PROFILE").is_ok_and(|p| p != "release")
        || std::env::var_os("OPENPRAX_UI_TEST").is_some();
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
    slint_build::compile_with_config("ui/main.slint", config).expect("Slint UI must compile");

    // What Explorer, the task manager and the "unknown publisher" prompt show.
    let icon = "../../packaging/icons/openprax.ico";
    println!("cargo:rerun-if-changed={icon}");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "openPrax")
            .set("FileDescription", "openPrax")
            .set("LegalCopyright", "openPrax contributors, GPL-3.0-or-later")
            .set_language(0x0407)
            .compile()
            .expect("Windows resources must compile");
    }
}
