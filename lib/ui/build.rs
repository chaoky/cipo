fn main() {
    // Looking elements up by id in tests needs Slint's debug info. Release builds leave it out.
    let debug = std::env::var("PROFILE").as_deref() != Ok("release");
    let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
    // `slint/slint-project.json` names the main file and the language edition.
    slint_build::compile_with_config("slint", config).expect("Slint build failed");
}
