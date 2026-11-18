fn main() {
    // The icons are embedded in the exe (resource and window icon) at build
    // time, however a change to them alone did not rebuild the app, so they
    // are declared as inputs here.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
