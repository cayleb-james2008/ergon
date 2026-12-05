use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir
        .join("..")
        .join("packaging")
        .join("windows")
        .join("ergon.ico")
        .canonicalize()
        .unwrap_or_else(|_| manifest_dir.join("..").join("packaging").join("windows").join("ergon.ico"));
    let rgba_path = manifest_dir
        .join("..")
        .join("packaging")
        .join("windows")
        .join("ergon-icon-64.rgba");

    println!("cargo:rerun-if-changed={}", ico_path.display());
    println!("cargo:rerun-if-changed={}", rgba_path.display());

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    // Windows shows these in the file's properties; they follow Cargo.toml.
    let version = env!("CARGO_PKG_VERSION");
    let version_commas = format!("{},0", version.replace('.', ","));
    let win_manifest = out_dir.join("desktop.manifest");
    fs::write(
        &win_manifest,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{VERSION}.0" processorArchitecture="*" name="Ergon.Desktop" type="win32"/>
  <description>Ergon Standalone Desktop App</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#.replace("{VERSION}", version),
    )
    .expect("write desktop.manifest");

    let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");
    let man_escaped = win_manifest.to_string_lossy().replace('\\', "/");
    let rc_path = out_dir.join("desktop.rc");
    fs::write(
        &rc_path,
        format!(
            "1 ICON \"{ico_escaped}\"\n\
             1 24 \"{man_escaped}\"\n\
             1 VERSIONINFO\n\
             FILEVERSION {version_commas}\n\
             PRODUCTVERSION {version_commas}\n\
             BEGIN\n\
               BLOCK \"StringFileInfo\"\n\
               BEGIN\n\
                 BLOCK \"040904b0\"\n\
                 BEGIN\n\
                   VALUE \"CompanyName\", \"Ergon\"\n\
                   VALUE \"FileDescription\", \"Ergon Standalone Desktop App\"\n\
                   VALUE \"FileVersion\", \"{version}\"\n\
                   VALUE \"ProductName\", \"Ergon\"\n\
                   VALUE \"ProductVersion\", \"{version}\"\n\
                 END\n\
               END\n\
               BLOCK \"VarFileInfo\"\n\
               BEGIN\n\
                 VALUE \"Translation\", 0x0409, 1200\n\
               END\n\
             END\n"
        ),
    )
    .expect("write desktop.rc");

    let res_path = out_dir.join("desktop.res");
    let rc_bin = env::var("LLVM_RC").unwrap_or_else(|_| "llvm-rc".to_string());
    let status = Command::new(&rc_bin)
        .args(["/no-preprocess", "/FO"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .expect("run llvm-rc for desktop.rc");
    assert!(status.success(), "llvm-rc failed with status {status}");

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
