fn main() {
    println!("cargo:rerun-if-changed=assets");
    // Embeds the icons and manifest (DPI awareness, modern common controls).
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        embed_resource::compile("assets/app.rc", embed_resource::NONE)
            .manifest_required()
            .expect("failed to embed Windows resources");
        embed_version();
    }
}

/// The version resource, which is what Task Manager and Settings name a startup
/// app by. It is written here so that its version is Cargo's.
fn embed_version() {
    let version = env!("CARGO_PKG_VERSION");
    let part = |name: &str| -> u16 {
        let value = std::env::var(name).expect("Cargo sets the version");
        value.parse().expect("a version part fits in 16 bits")
    };
    let numbers = format!(
        "{},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH"),
    );
    let resource = format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Apocra"
      VALUE "ProductName", "Apocra"
      VALUE "InternalName", "apocra"
      VALUE "OriginalFilename", "apocra.exe"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let file = out.join("version.rc");
    std::fs::write(&file, resource).expect("failed to write the version resource");
    embed_resource::compile(&file, embed_resource::NONE)
        .manifest_required()
        .expect("failed to embed the version resource");
}
