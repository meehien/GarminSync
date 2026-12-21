//! Compiles the window (ui/app.slint) and, for Windows, puts the app's icon,
//! its version information and its manifest (app.manifest) into the exe as
//! resources (windows-resources.rs, shared with GarminSync-SignIn).

include!("windows-resources.rs");

fn main() {
    let cfg = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/app.slint", cfg).expect("ui/app.slint");
    windows_resources("GarminSync", "GarminSync.exe");
}
