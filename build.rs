use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=packaging/FastestMon.ico");
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let rc = dir.join("FastestMon.rc");
    let icon = env::current_dir()
        .unwrap()
        .join("packaging/FastestMon.ico")
        .to_string_lossy()
        .replace('\\', "/");
    let version = env!("CARGO_PKG_VERSION");
    let tuple = version.replace('.', ",");
    fs::write(
        &rc,
        format!(
            r#"1 ICON "{icon}"
1 VERSIONINFO
 FILEVERSION {tuple},0
 PRODUCTVERSION {tuple},0
 FILEOS 0x40004
 FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "FileDescription", "FastestMon performance monitor\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "ProductName", "FastestMon\0"
   VALUE "ProductVersion", "{version}\0"
   VALUE "OriginalFilename", "FastestMon.exe\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#
        ),
    )
    .unwrap();
    println!("cargo:rerun-if-changed=LICENSE");
    println!("cargo:rerun-if-changed=THIRD-PARTY-NOTICES.txt");
    let diag = dir.join("Diagnostics.rc");
    let root = env::current_dir()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    println!("cargo:rerun-if-changed=third_party/pawnio/source.zip");
    let resources = format!(
        "\n2 RCDATA \"{root}/LICENSE\"\n3 RCDATA \"{root}/THIRD-PARTY-NOTICES.txt\"\n4 RCDATA \"{root}/third_party/pawnio/source.zip\"\n"
    );
    fs::write(&rc, fs::read_to_string(&rc).unwrap() + &resources).unwrap();
    let metadata = fs::read_to_string(&rc)
        .unwrap()
        .replace("FastestMon.exe", "FastestMon-Diagnostics.exe")
        .replace("FastestMon performance monitor", "FastestMon Diagnostics");
    fs::write(&diag, metadata).unwrap();
    let gnu = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "gnu";

    let tool = env::var_os("RC").map(PathBuf::from).unwrap_or_else(|| {
        if gnu {
            env::var_os("RUSTC_LINKER")
                .map(PathBuf::from)
                .map(|p| p.with_file_name("windres.exe"))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| "windres.exe".into())
        } else {
            "rc.exe".into()
        }
    });
    for (bin, src) in [("FastestMon", rc), ("FastestMon-Diagnostics", diag)] {
        let dest = dir.join(bin).with_extension(if gnu { "o" } else { "res" });
        let mut cmd = Command::new(&tool);
        if gnu {
            cmd.arg("-i")
                .arg(src)
                .arg("-O")
                .arg("coff")
                .arg("-o")
                .arg(&dest);
        } else {
            cmd.arg("/nologo").arg("/fo").arg(&dest).arg(src);
        }
        match cmd.status() {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg-bin={bin}={}", dest.display())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                println!(
                    "cargo:warning=Resource compiler not found. Set RC to embed version and icon."
                )
            }
            other => panic!("Failed to build Windows resources {other:?}"),
        }
    }
}
