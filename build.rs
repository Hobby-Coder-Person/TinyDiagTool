//! Icon, manifest and version information.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let root = env::var("CARGO_MANIFEST_DIR").unwrap();
    let v = env::var("CARGO_PKG_VERSION").unwrap();
    let nums: Vec<_> = v.split(['.', '-', '+']).take(3).collect();
    let commas = format!("{},0", nums.join(","));
    let path = |f: &str| Path::new(&root).join("assets").join(f).display().to_string().replace('\\', "\\\\");
    // Numbers instead of names, so that no SDK header is needed.
    let rc = format!(
        r#"#pragma code_page(65001)
1 ICON "{ico}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {commas}
PRODUCTVERSION {commas}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "TDT - Tiny Diag Tool"
      VALUE "FileVersion", "{v}"
      VALUE "InternalName", "TinyDiagTool"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "TinyDiagTool.exe"
      VALUE "ProductName", "TDT - Tiny Diag Tool"
      VALUE "ProductVersion", "{v}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        ico = path("app.ico"),
        manifest = path("app.manifest"),
    );
    let file = out.join("app.rc");
    fs::write(&file, rc).unwrap();
    let res = out.join("app.res");
    let ok = Command::new(rc_exe()).arg("/nologo").arg("/fo").arg(&res).arg(&file).status().is_ok_and(|s| s.success());
    assert!(ok, "rc.exe failed or was not found. Install the Windows SDK, or set RC to its path.");
    println!("cargo:rustc-link-arg-bins={}", res.display());
    // The linker would otherwise add a second manifest.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
}

/// RC, then PATH, then the newest installed Windows SDK.
fn rc_exe() -> PathBuf {
    println!("cargo:rerun-if-env-changed=RC");
    if let Some(p) = env::var_os("RC") {
        return p.into();
    }
    let in_path = env::var_os("PATH").and_then(|p| env::split_paths(&p).map(|d| d.join("rc.exe")).find(|f| f.exists()));
    let sdk = || {
        let kits = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits\\10\\bin");
        let mut l: Vec<_> = fs::read_dir(kits).ok()?.flatten().map(|d| d.path().join("x64\\rc.exe")).filter(|f| f.exists()).collect();
        l.sort();
        l.pop()
    };
    in_path.or_else(sdk).unwrap_or_else(|| "rc.exe".into())
}
