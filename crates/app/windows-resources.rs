// The resources of a Windows exe of GarminSync: the icon (icons/icon.ico, which
// build/make-icon.py draws), the version information with the crate's version,
// and app.manifest. Included by the build.rs of the app and of
// GarminSync-SignIn; nothing is done for other targets.
fn windows_resources(description: &str, file_name: &str) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf();
    let app = if here.ends_with("app") { here.clone() } else { here.join("../app") };
    let icon = app.join("icons/icon.ico");
    let manifest = app.join("app.manifest");
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed={}", manifest.display());
    let v = env!("CARGO_PKG_VERSION");
    let n: Vec<&str> = v.split(['.', '-']).take(3).collect();
    let num = format!("{},{},{},0", n.first().unwrap_or(&"0"), n.get(1).unwrap_or(&"0"), n.get(2).unwrap_or(&"0"));
    let path = |p: &std::path::Path| p.display().to_string().replace('\\', "/");
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {num}
PRODUCTVERSION {num}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "GarminSync"
      VALUE "FileDescription", "{description}"
      VALUE "FileVersion", "{v}"
      VALUE "InternalName", "{file_name}"
      VALUE "OriginalFilename", "{file_name}"
      VALUE "ProductName", "GarminSync"
      VALUE "ProductVersion", "{v}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = path(&icon),
        manifest = path(&manifest),
    );
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("garminsync.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().unwrap();
}
