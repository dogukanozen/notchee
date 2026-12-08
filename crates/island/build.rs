fn main() {
    let version = env!("CARGO_PKG_VERSION");
    let mut parts: Vec<&str> = version.split(['.', '-']).take(3).collect();
    parts.resize(4, "0");
    let numeric = parts.join(",");
    // the name Windows lists the exe under; it follows `notchee_core::channel::Channel::name`.
    let (name, icon) = match std::env::var("NOTCHEE_CHANNEL") {
        Ok(c) if c.trim().eq_ignore_ascii_case("nightly") => ("Notchee Nightly", "icon-nightly.ico"),
        _ => ("Notchee", "icon.ico"),
    };
    let icon = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../settings/icons").join(icon);
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=NOTCHEE_CHANNEL");
    println!("cargo:rerun-if-changed={}", icon.display());
    let icon = icon.display().to_string().replace('\\', "\\\\");
    let rc = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "{name}"
      VALUE "ProductName", "{name}"
      VALUE "OriginalFilename", "notchee.exe"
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
    let path = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("notchee.rc");
    std::fs::write(&path, rc).unwrap();
    embed_resource::compile(&path, embed_resource::NONE).manifest_optional().unwrap();
}
