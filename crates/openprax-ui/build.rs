fn main() {
    // Element names for the end-to-end tests' element search (P3-11); not
    // needed in release builds.
    let debug = std::env::var("PROFILE").is_ok_and(|p| p != "release");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
    slint_build::compile_with_config("ui/main.slint", config).expect("Slint UI must compile");
}
