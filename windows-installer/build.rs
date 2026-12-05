use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn resolve_payload(env_key: &str, file_name: &str, manifest_dir: &Path) -> PathBuf {
    if let Ok(raw) = env::var(env_key) {
        let p = PathBuf::from(raw.trim());
        if p.is_file() {
            return p;
        }
    }
    if let Ok(target_dir) = env::var("CARGO_TARGET_DIR") {
        let cand = PathBuf::from(target_dir)
            .join("x86_64-pc-windows-msvc")
            .join("release")
            .join(file_name);
        if cand.is_file() {
            return cand;
        }
    }
    manifest_dir
        .join("..")
        .join("target")
        .join("x86_64-pc-windows-msvc")
        .join("release")
        .join(file_name)
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let is_management = env::var_os("CARGO_FEATURE_MANAGEMENT_INSTALLER").is_some();

    let default_cli_name = if is_management {
        "ergon-manager.exe"
    } else {
        "ergon.exe"
    };
    let cli_exe = resolve_payload("ERGON_PAYLOAD_CLI_EXE", default_cli_name, &manifest_dir);
    let desk_exe = resolve_payload("ERGON_PAYLOAD_DESKTOP_EXE", "ergon-desktop.exe", &manifest_dir);

    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_MANAGEMENT_INSTALLER");
    println!("cargo:rerun-if-env-changed=ERGON_PAYLOAD_CLI_EXE");
    println!("cargo:rerun-if-env-changed=ERGON_PAYLOAD_DESKTOP_EXE");
    println!("cargo:rerun-if-changed={}", cli_exe.display());
    println!("cargo:rerun-if-changed={}", desk_exe.display());

    let cli_raw = fs::read(&cli_exe)
        .unwrap_or_else(|e| panic!("failed to read payload {}: {e}", cli_exe.display()));
    let desk_raw = fs::read(&desk_exe)
        .unwrap_or_else(|e| panic!("failed to read payload {}: {e}", desk_exe.display()));

    let cli_comp = miniz_oxide::deflate::compress_to_vec(&cli_raw, 9);
    let desk_comp = miniz_oxide::deflate::compress_to_vec(&desk_raw, 9);

    fs::write(out_dir.join("ergon.exe.deflate"), cli_comp).expect("write ergon.exe.deflate");
    fs::write(out_dir.join("ergon-desktop.exe.deflate"), desk_comp)
        .expect("write ergon-desktop.exe.deflate");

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

    // Windows shows these in the file's properties; they follow Cargo.toml.
    let version = env!("CARGO_PKG_VERSION");
    let version_commas = format!("{},0", version.replace('.', ","));
    let win_manifest = out_dir.join("setup.manifest");
    fs::write(
        &win_manifest,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{VERSION}.0" processorArchitecture="*" name="Ergon.Setup" type="win32"/>
  <description>Ergon Setup Installer</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false"/>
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
    .expect("write setup.manifest");

    let ico_escaped = ico_path.to_string_lossy().replace('\\', "/");
    let man_escaped = win_manifest.to_string_lossy().replace('\\', "/");
    let file_desc = if is_management {
        "Ergon Management Console Setup"
    } else {
        "Ergon Employee Desktop Setup"
    };
    let product_name = if is_management {
        "Ergon Management Console"
    } else {
        "Ergon"
    };
    let rc_path = out_dir.join("setup.rc");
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
                   VALUE \"FileDescription\", \"{file_desc}\"\n\
                   VALUE \"FileVersion\", \"{version}\"\n\
                   VALUE \"ProductName\", \"{product_name}\"\n\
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
    .expect("write setup.rc");

    let res_path = out_dir.join("setup.res");
    let rc_bin = env::var("LLVM_RC").unwrap_or_else(|_| "llvm-rc".to_string());
    let status = Command::new(&rc_bin)
        .args(["/no-preprocess", "/FO"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .expect("run llvm-rc for setup.rc");
    assert!(status.success(), "llvm-rc failed with status {status}");

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
