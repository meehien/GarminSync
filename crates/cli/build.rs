include!("../app/windows-resources.rs");

fn main() {
    println!("cargo:rerun-if-changed=../app/windows-resources.rs");
    windows_resources("GarminSync command line", "GarminSync-cli.exe");
}
