use crate::config::{is_management_edition, PreconfiguredSetup};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
const CLI_PAYLOAD_DEFLATE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ergon.exe.deflate"));
#[cfg(target_os = "windows")]
const DESKTOP_PAYLOAD_DEFLATE: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/ergon-desktop.exe.deflate"));

#[cfg(not(target_os = "windows"))]
const CLI_PAYLOAD_DEFLATE: &[u8] = &[];
#[cfg(not(target_os = "windows"))]
const DESKTOP_PAYLOAD_DEFLATE: &[u8] = &[];

fn service_name() -> &'static str {
    if is_management_edition() {
        "ErgonManagementService"
    } else {
        "ErgonService"
    }
}

fn cli_exe_name() -> &'static str {
    if is_management_edition() {
        "ergon-manager.exe"
    } else {
        "ergon.exe"
    }
}

fn arp_reg_key() -> &'static str {
    if is_management_edition() {
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\ErgonManagement"
    } else {
        r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Ergon"
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct InstallResult {
    pub install_dir: PathBuf,
    pub data_dir: PathBuf,
    pub role: String,
    pub port: u16,
    pub local_url: String,
    pub phone_urls: Vec<String>,
    pub hub_fingerprint: Option<String>,
    pub enrolled_node: bool,
    pub health_ok: bool,
}

pub fn default_install_dir() -> PathBuf {
    let folder = if is_management_edition() {
        "Ergon Management"
    } else {
        "Ergon"
    };
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join(folder)
}

pub fn default_data_dir() -> PathBuf {
    let folder = if is_management_edition() {
        "Ergon Management"
    } else {
        "Ergon"
    };
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join(folder)
        .join("data")
}

fn hidden_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn run_hidden(program: &str, args: &[&str]) -> Result<String, String> {
    let out = hidden_cmd(program)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run {program}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(format!(
            "{program} {:?} exited {:?}: {} {}",
            args,
            out.status.code(),
            stdout,
            stderr
        ))
    }
}

fn write_atomic_bytes(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    let tmp = dest.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    if dest.exists() {
        let _ = std::fs::remove_file(dest);
    }
    std::fs::rename(&tmp, dest).map_err(|e| format!("rename to {}: {e}", dest.display()))
}

fn extract_deflated_payload(deflated: &[u8], dest: &Path) -> Result<(), String> {
    if deflated.is_empty() {
        return Err("embedded binary payload missing".to_string());
    }
    let raw = miniz_oxide::inflate::decompress_to_vec(deflated)
        .map_err(|e| format!("decompress {}: {e:?}", dest.display()))?;
    write_atomic_bytes(dest, &raw)
}

fn copy_clean_uninstaller(dest: &Path) -> Result<(), String> {
    let self_exe = std::env::current_exe().map_err(|e| format!("locate current exe: {e}"))?;
    let self_bytes =
        std::fs::read(&self_exe).map_err(|e| format!("read {}: {e}", self_exe.display()))?;
    let (clean_bytes, _) = crate::config::parse_and_strip_trailer(&self_bytes);
    write_atomic_bytes(dest, clean_bytes)
}

fn stop_processes_in_dir(install_dir: &Path, data_dir: &Path) {
    let inst_str = install_dir.to_string_lossy().replace('\'', "''");
    let data_str = data_dir.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "$inst = '{inst_str}'; $dat = '{data_str}'; \
         Get-Process -Name 'ergon','ergon-manager','ergon-desktop' -ErrorAction SilentlyContinue | Where-Object {{ \
           try {{ $_.Path -and $_.Path.StartsWith($inst, [System.StringComparison]::OrdinalIgnoreCase) }} catch {{ $false }} \
         }} | Stop-Process -Force -ErrorAction SilentlyContinue; \
         Get-Process -Name 'python','python3','uv' -ErrorAction SilentlyContinue | Where-Object {{ \
           try {{ $_.Path -and $_.Path.StartsWith($dat, [System.StringComparison]::OrdinalIgnoreCase) }} catch {{ $false }} \
         }} | Stop-Process -Force -ErrorAction SilentlyContinue"
    );
    let _ = hidden_cmd("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
        .output();
    std::thread::sleep(Duration::from_millis(350));
}

fn register_node_agent_task(
    desktop_exe: &Path,
    hub_url: &str,
    hub_pubkey_hex: &str,
    data_dir: &Path,
    workstation_name: &str,
) -> Result<(), String> {
    let desk_str = desktop_exe.to_string_lossy().replace('\'', "''");
    let data_str = data_dir.to_string_lossy().replace('\'', "''");
    let hub_str = hub_url.trim().replace('\'', "''").replace('"', "");
    let pub_str = hub_pubkey_hex.trim().replace('\'', "''").replace('"', "");
    let name_str = workstation_name.trim().replace('\'', "''").replace('"', "");
    let pub_flag = if pub_str.is_empty() {
        String::new()
    } else {
        format!(" --hub-pubkey \"{pub_str}\"")
    };
    let ps = format!(
        "$ErrorActionPreference='Stop'; \
         Unregister-ScheduledTask -TaskName 'ErgonNodeAgent' -Confirm:$false -ErrorAction SilentlyContinue; \
         $NodeArgs = '--run-node-agent --hub \"{hub_str}\"{pub_flag} --data \"{data_str}\" --name \"{name_str}\" --e2ee'; \
         $Action = New-ScheduledTaskAction -Execute '{desk_str}' -Argument $NodeArgs; \
         $Trigger = New-ScheduledTaskTrigger -AtLogOn; \
         $userId = if ($env:USERDOMAIN) {{ \"$env:USERDOMAIN\\$env:USERNAME\" }} else {{ $env:USERNAME }}; \
         $Principal = New-ScheduledTaskPrincipal -UserId $userId -LogonType Interactive -RunLevel Highest; \
         $Settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1); \
         Register-ScheduledTask -TaskName 'ErgonNodeAgent' -Action $Action -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null; \
         Start-ScheduledTask -TaskName 'ErgonNodeAgent' -ErrorAction SilentlyContinue"
    );
    let _ = run_hidden(
        "powershell.exe",
        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps],
    )?;
    Ok(())
}

fn create_shortcuts(desktop_exe: &Path, install_dir: &Path, is_host: bool, port: u16) -> Result<(), String> {
    let label = if is_host {
        "Ergon Management Console"
    } else {
        "Ergon"
    };
    let args = if is_host {
        format!("--host 127.0.0.1 --port {port} --mode manager")
    } else {
        format!("--host 127.0.0.1 --port {port}")
    };
    let desc = if is_host {
        "Ergon Host Management Console"
    } else {
        "Ergon Desktop App"
    };
    let desk_str = desktop_exe.to_string_lossy().replace('\'', "''");
    let inst_str = install_dir.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "$ErrorActionPreference='Stop'; \
         $Wsh = New-Object -ComObject WScript.Shell; \
         $dirs = @(\
           (Join-Path $env:ProgramData 'Microsoft\\Windows\\Start Menu\\Programs\\Ergon'), \
           ([Environment]::GetFolderPath('CommonDesktopDirectory')) \
         ); \
         foreach ($d in $dirs) {{ \
           if (-not (Test-Path -LiteralPath $d)) {{ New-Item -ItemType Directory -Path $d -Force | Out-Null }}; \
           $sc = $Wsh.CreateShortcut((Join-Path $d '{label}.lnk')); \
           $sc.TargetPath = '{desk_str}'; \
           $sc.Arguments = '{args}'; \
           $sc.WorkingDirectory = '{inst_str}'; \
           $sc.IconLocation = '{desk_str},0'; \
           $sc.Description = '{desc}'; \
           $sc.Save() \
         }}"
    );
    let _ = run_hidden(
        "powershell.exe",
        &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps],
    )?;
    Ok(())
}

fn register_add_remove_programs(
    install_dir: &Path,
    desktop_exe: &Path,
    uninstaller_exe: &Path,
    port: u16,
) {
    let key = arp_reg_key();
    let display_name = if is_management_edition() {
        "Ergon Management Console"
    } else {
        "Ergon"
    };
    let uninst_cmd = format!("\"{}\" --uninstall", uninstaller_exe.display());
    let icon = format!("{},0", desktop_exe.display());
    let inst_loc = install_dir.to_string_lossy().to_string();
    let port_str = port.to_string();
    for (name, val) in [
        ("DisplayName", display_name),
        ("DisplayVersion", "0.51.0"),
        ("Publisher", "Ergon"),
        ("DisplayIcon", icon.as_str()),
        ("InstallLocation", inst_loc.as_str()),
        ("UninstallString", uninst_cmd.as_str()),
        ("ErgonPort", port_str.as_str()),
    ] {
        let _ = run_hidden(
            "reg.exe",
            &["add", key, "/v", name, "/t", "REG_SZ", "/d", val, "/f"],
        );
    }
    let _ = run_hidden(
        "reg.exe",
        &["add", key, "/v", "NoModify", "/t", "REG_DWORD", "/d", "1", "/f"],
    );
    let _ = run_hidden(
        "reg.exe",
        &["add", key, "/v", "NoRepair", "/t", "REG_DWORD", "/d", "1", "/f"],
    );
}

fn configure_firewall(cli_exe: &Path, port: u16, allow: bool) {
    let rule = format!("Ergon Server (TCP {port})");
    let _ = hidden_cmd("netsh.exe")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={rule}")])
        .output();
    if allow {
        let _ = hidden_cmd("netsh.exe")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                &format!("name={rule}"),
                "dir=in",
                "action=allow",
                "protocol=TCP",
                &format!("localport={port}"),
                &format!("program={}", cli_exe.display()),
                "profile=private,domain",
            ])
            .output();
    }
}

fn fetch_status_urls(port: u16) -> (bool, Vec<String>) {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(600))
        .timeout(Duration::from_millis(900))
        .build();
    let health_url = format!("http://127.0.0.1:{port}/api/health");
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut healthy = false;
    while Instant::now() < deadline {
        if let Ok(r) = agent.get(&health_url).call() {
            if r.status() == 200 {
                healthy = true;
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if !healthy {
        return (false, Vec::new());
    }
    let status_url = format!("http://127.0.0.1:{port}/api/status");
    let mut phone_urls = Vec::new();
    if let Ok(r) = agent.get(&status_url).call() {
        if let Ok(v) = r.into_json::<serde_json::Value>() {
            if let Some(arr) = v["network_urls"].as_array() {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        phone_urls.push(s.to_string());
                    }
                }
            }
        }
    }
    (true, phone_urls)
}

pub fn run_install<F>(
    cfg: &PreconfiguredSetup,
    install_dir: &Path,
    data_dir: &Path,
    mut on_progress: F,
) -> Result<InstallResult, String>
where
    F: FnMut(u8, &str),
{
    let is_host = is_management_edition();
    let role_mode = if is_host { "manager" } else { "employee" };
    let svc_name = service_name();
    let port = if cfg.port > 0 { cfg.port } else { 8787 };
    let bind_host = if is_host || cfg.phone_access {
        "0.0.0.0"
    } else {
        "127.0.0.1"
    };

    on_progress(10, "Stopping any existing Ergon background services...");
    let _ = hidden_cmd("sc.exe").args(["stop", svc_name]).output();
    let _ = hidden_cmd("schtasks.exe")
        .args(["/End", "/TN", "ErgonNodeAgent"])
        .output();
    stop_processes_in_dir(install_dir, data_dir);

    on_progress(25, "Installing Ergon runtime and native desktop app...");
    std::fs::create_dir_all(install_dir)
        .map_err(|e| format!("cannot create {}: {e}", install_dir.display()))?;
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("cannot create {}: {e}", data_dir.display()))?;

    let cli_exe = install_dir.join(cli_exe_name());
    let desktop_exe = install_dir.join("ergon-desktop.exe");
    let uninstaller_exe = install_dir.join("Ergon-Uninstall.exe");

    extract_deflated_payload(CLI_PAYLOAD_DEFLATE, &cli_exe)?;
    extract_deflated_payload(DESKTOP_PAYLOAD_DEFLATE, &desktop_exe)?;
    let _ = copy_clean_uninstaller(&uninstaller_exe);

    on_progress(45, "Writing configuration...");
    let mut env_lines = vec![
        format!("ERGON_DATA_DIR={}", data_dir.display()),
        format!("ERGON_HOST={bind_host}"),
        format!("ERGON_PORT={port}"),
        format!("ERGON_MODE={role_mode}"),
        "ERGON_NO_OPEN=1".to_string(),
    ];
    if !cfg.hub_url.trim().is_empty() {
        env_lines.push(format!("ERGON_HUB_URL={}", cfg.hub_url.trim()));
    }
    if !cfg.hub_pubkey_hex.trim().is_empty() {
        env_lines.push(format!("ERGON_HUB_PUBKEY={}", cfg.hub_pubkey_hex.trim()));
    }
    let env_text = format!("{}\r\n", env_lines.join("\r\n"));
    std::fs::write(data_dir.join("ergon.env"), env_text.as_bytes())
        .map_err(|e| format!("write ergon.env: {e}"))?;

    let cli_str = cli_exe.to_string_lossy().to_string();
    let data_str = data_dir.to_string_lossy().to_string();

    if is_host && !cfg.admin_user.trim().is_empty() && !cfg.admin_password.is_empty() {
        on_progress(52, "Creating Management Console administrator account...");
        let _ = run_hidden(
            &cli_str,
            &[
                "user",
                "add",
                cfg.admin_user.trim(),
                "--role",
                "admin",
                "--password",
                &cfg.admin_password,
                "--data",
                &data_str,
            ],
        );
    }

    on_progress(60, "Installing Ergon Windows service with auto-recovery...");
    let port_str = port.to_string();
    let mut svc_args = vec![
        "service",
        "install",
        "--name",
        svc_name,
        "--data",
        &data_str,
        "--host",
        bind_host,
        "--port",
        &port_str,
    ];
    if is_host {
        svc_args.extend(["--mode", "manager"]);
    }
    run_hidden(&cli_str, &svc_args)?;

    on_progress(72, "Configuring local network firewall rules...");
    configure_firewall(&cli_exe, port, is_host || cfg.phone_access);

    let mut enrolled_node = false;
    if !is_host && !cfg.hub_url.trim().is_empty() && !cfg.pair_token.trim().is_empty() {
        on_progress(80, "Pairing this PC with your Management Hub...");
        let pc_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WORKSTATION".to_string());
        let mut enroll_args = vec![
            "node-agent",
            "--enroll",
            "--hub",
            cfg.hub_url.trim(),
            "--token",
            cfg.pair_token.trim(),
            "--data",
            &data_str,
            "--name",
            &pc_name,
        ];
        if !cfg.hub_pubkey_hex.trim().is_empty() {
            enroll_args.extend(["--hub-pubkey", cfg.hub_pubkey_hex.trim()]);
        }
        run_hidden(&cli_str, &enroll_args)?;
        register_node_agent_task(
            &desktop_exe,
            cfg.hub_url.trim(),
            cfg.hub_pubkey_hex.trim(),
            data_dir,
            &pc_name,
        )?;
        enrolled_node = true;
    } else if is_host {
        let _ = hidden_cmd("schtasks.exe")
            .args(["/Delete", "/TN", "ErgonNodeAgent", "/F"])
            .output();
    }

    on_progress(88, "Creating desktop and Start Menu shortcuts...");
    create_shortcuts(&desktop_exe, install_dir, is_host, port)?;
    register_add_remove_programs(install_dir, &desktop_exe, &uninstaller_exe, port);

    on_progress(95, "Verifying local Ergon service health...");
    let (health_ok, phone_urls) = fetch_status_urls(port);
    let hub_fingerprint = if is_host {
        std::fs::read_to_string(data_dir.join("hub_identity.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v["fingerprint"].as_str().map(str::to_string))
    } else {
        None
    };
    let local_url = if is_host {
        format!("http://127.0.0.1:{port}/manage")
    } else {
        format!("http://127.0.0.1:{port}/")
    };
    on_progress(100, "Installation complete.");

    Ok(InstallResult {
        install_dir: install_dir.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        role: if is_host {
            "host".to_string()
        } else {
            "employee".to_string()
        },
        port,
        local_url,
        phone_urls,
        hub_fingerprint,
        enrolled_node,
        health_ok,
    })
}

pub fn run_uninstall<F>(
    install_dir: &Path,
    data_dir: &Path,
    purge_data: bool,
    port_hint: Option<u16>,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u8, &str),
{
    let svc_name = service_name();
    on_progress(15, "Stopping Ergon background services...");
    if !is_management_edition() {
        let _ = hidden_cmd("schtasks.exe")
            .args(["/End", "/TN", "ErgonNodeAgent"])
            .output();
        let _ = hidden_cmd("schtasks.exe")
            .args(["/Delete", "/TN", "ErgonNodeAgent", "/F"])
            .output();
    }

    let cli_exe = install_dir.join(cli_exe_name());
    let _ = hidden_cmd("sc.exe").args(["stop", svc_name]).output();
    if cli_exe.exists() {
        let cli_s = cli_exe.to_string_lossy().to_string();
        let _ = hidden_cmd(&cli_s)
            .args(["service", "uninstall", "--name", svc_name])
            .output();
    } else {
        let _ = hidden_cmd("sc.exe").args(["delete", svc_name]).output();
    }

    on_progress(40, "Stopping running Ergon processes...");
    stop_processes_in_dir(install_dir, data_dir);

    on_progress(55, "Removing firewall rules and shortcuts...");
    let port = port_hint.unwrap_or(8787);
    let rule = format!("Ergon Server (TCP {port})");
    let _ = hidden_cmd("netsh.exe")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={rule}")])
        .output();

    let ps_clean = r#"
$items = @(
  (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\Ergon'),
  (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Ergon'),
  (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'Ergon.lnk'),
  (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'Ergon Management Console.lnk'),
  (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Ergon.lnk'),
  (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Ergon Management Console.lnk')
)
foreach ($i in $items) {
  if (Test-Path -LiteralPath $i) { Remove-Item -LiteralPath $i -Recurse -Force -ErrorAction SilentlyContinue }
}
"#;
    let _ = hidden_cmd("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps_clean])
        .output();

    let key = arp_reg_key();
    let _ = hidden_cmd("reg.exe")
        .args([
            "delete",
            key,
            "/f",
        ])
        .output();

    on_progress(75, "Removing installed files...");
    if purge_data && data_dir.exists() {
        std::fs::remove_dir_all(data_dir)
            .map_err(|e| format!("remove data dir {}: {e}", data_dir.display()))?;
        if let Some(parent) = data_dir.parent() {
            if parent.file_name().is_some_and(|n| n == "Ergon") && parent.exists() {
                let _ = std::fs::remove_dir(parent);
            }
        }
    }

    if install_dir.exists() {
        let running_exe = std::env::current_exe().ok();
        let running_from_install = running_exe
            .as_ref()
            .is_some_and(|p| p.starts_with(install_dir));
        if running_from_install {
            // Remove sibling binaries right away so only the running uninstaller remains.
            for name in ["ergon.exe", "ergon-manager.exe", "ergon-desktop.exe"] {
                let p = install_dir.join(name);
                if p.exists() {
                    let _ = std::fs::remove_file(&p);
                }
            }
            // Detached PowerShell cleanup from %TEMP% (avoids cmd.exe quote escaping and CWD dir locks).
            let inst_ps = install_dir.to_string_lossy().replace('\'', "''");
            let self_pid = std::process::id();
            let ps_cleanup = format!(
                "Wait-Process -Id {self_pid} -ErrorAction SilentlyContinue; \
                 for ($i = 0; $i -lt 20; $i++) {{ \
                   if (-not (Test-Path -LiteralPath '{inst_ps}')) {{ break }} \
                   Remove-Item -LiteralPath '{inst_ps}' -Recurse -Force -ErrorAction SilentlyContinue; \
                   Start-Sleep -Milliseconds 500 \
                 }}"
            );
            let mut cmd = hidden_cmd("powershell.exe");
            cmd.current_dir(std::env::temp_dir())
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_cleanup])
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
                cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
            }
            cmd.spawn()
                .map_err(|e| format!("schedule post-exit cleanup: {e}"))?;
        } else {
            std::fs::remove_dir_all(install_dir)
                .map_err(|e| format!("remove install dir {}: {e}", install_dir.display()))?;
        }
    }

    on_progress(100, "Ergon has been cleanly removed.");
    Ok(())
}

pub fn launch_desktop_app(install_dir: &Path, _role: &str, port: u16) -> Result<(), String> {
    let desktop_exe = install_dir.join("ergon-desktop.exe");
    if !desktop_exe.exists() {
        return Err(format!("{} not found", desktop_exe.display()));
    }
    let mut cmd = Command::new(&desktop_exe);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()]);
    if is_management_edition() {
        cmd.args(["--mode", "manager"]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map_err(|e| format!("launch {}: {e}", desktop_exe.display()))?;
    Ok(())
}
