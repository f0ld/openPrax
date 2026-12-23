fn main() {
    // Element names for the end-to-end tests' element search (P3-11). Release
    // builds leave them out, unless the tests themselves run in release mode:
    // the Release workflow sets OPENPRAX_UI_TEST for its test step only.
    println!("cargo:rerun-if-env-changed=OPENPRAX_UI_TEST");
    let debug = std::env::var("PROFILE").is_ok_and(|p| p != "release")
        || std::env::var_os("OPENPRAX_UI_TEST").is_some();
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
    slint_build::compile_with_config("ui/main.slint", config).expect("Slint UI must compile");
}
