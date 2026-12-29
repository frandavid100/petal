//! El icono y los datos del ejecutable de Windows. En los demás sistemas no hace nada.
use std::{env, fs, path::Path, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=packaging/windows/petal.ico");
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env!("CARGO_PKG_VERSION");
    let text = format!(
        r#"1 ICON "packaging/windows/petal.ico"
1 VERSIONINFO
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "David Prieto"
      VALUE "FileDescription", "Petal"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "Petal"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    let folder = env::var("OUT_DIR").unwrap();
    let (source, object) = (
        Path::new(&folder).join("petal.rc"),
        Path::new(&folder).join("petal-rc.o"),
    );
    fs::write(&source, text).unwrap();
    let done = Command::new("windres")
        .arg("-i")
        .arg(&source)
        .args(["-O", "coff", "-o"])
        .arg(&object)
        .status()
        .expect("hace falta windres, de MinGW");
    assert!(done.success(), "windres no ha podido con el icono");
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
