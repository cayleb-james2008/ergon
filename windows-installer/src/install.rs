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

/// Stops this edition's own processes only. The path prefix ends in a backslash so that
/// `C:\Program Files\Ergon` never matches `C:\Program Files\Ergon Management\...`.
fn stop_processes_in_dir(install_dir: &Path, data_dir: &Path) {
    let inst_str = install_dir.to_string_lossy().replace('\'', "''");
    let data_str = data_dir.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "$inst = ('{inst_str}').TrimEnd('\\') + '\\'; $dat = ('{data_str}').TrimEnd('\\') + '\\'; \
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

fn create_shortcuts(desktop_exe: &Path, install_dir: &Path, data_dir: &Path, is_host: bool, port: u16) -> Result<(), String> {
    let label = if is_host {
        "Ergon Management Console"
    } else {
        "Ergon"
    };
    // Windows file names cannot contain quotes; double trailing backslashes before
    // the closing quote so CommandLineToArgvW keeps the data path intact.
    let data = data_dir.to_string_lossy();
    if data.contains('"') {
        return Err("the data directory cannot contain a quote".into());
    }
    let data = data.replace('\'', "''");
    let trailing = data.len() - data.trim_end_matches('\\').len();
    let quoted_data = format!("\"{}{}\"", data, "\\".repeat(trailing));
    let args = if is_host {
        format!("--host 127.0.0.1 --port {port} --mode manager --data {quoted_data}")
    } else {
        format!("--host 127.0.0.1 --port {port} --data {quoted_data}")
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
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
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

/// Inbound rule scoped to this program, this TCP port and Private/Domain networks
/// only (never Public). Only created when LAN access is on; failures are logged.
fn configure_firewall(cli_exe: &Path, port: u16, allow: bool, log: &InstallLog) {
    let rule = format!("Ergon Server (TCP {port})");
    let _ = hidden_cmd("netsh.exe")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={rule}")])
        .output();
    if !allow {
        log.line("firewall: LAN access off, no inbound rule created");
        return;
    }
    let out = hidden_cmd("netsh.exe")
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
    match out {
        Ok(o) if o.status.success() => log.line(&format!("firewall: allowed TCP {port} for {} (Private, Domain)", cli_exe.display())),
        Ok(o) => log.line(&format!("firewall: netsh failed: {}", String::from_utf8_lossy(&o.stdout).trim())),
        Err(e) => log.line(&format!("firewall: could not run netsh: {e}")),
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

// ---------------------------------------------------------------------------
// Install log
// ---------------------------------------------------------------------------

/// `%ProgramData%\Ergon[ Management]\logs\install.log`, next to (not inside) the data
/// directory so a rollback or purge never deletes the evidence of a failed install.
pub fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.parent().unwrap_or(data_dir).join("logs").join("install.log")
}

fn redact(msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    while let Some(i) = rest.find("ergd_") {
        out.push_str(&rest[..i]);
        out.push_str("ergd_***");
        let tail = &rest[i + 5..];
        let n = tail
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
            .count();
        rest = &tail[n..];
    }
    out.push_str(rest);
    out
}

fn utc_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, (rem % 3600) / 60, rem % 60)
}

pub struct InstallLog {
    path: PathBuf,
}

impl InstallLog {
    pub fn open(data_dir: &Path) -> Self {
        let path = log_path(data_dir);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let log = Self { path };
        log.line(&format!("---- Ergon setup {} ----", env!("CARGO_PKG_VERSION")));
        log
    }

    pub fn line(&self, msg: &str) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = writeln!(f, "[{}] {}", utc_stamp(), redact(msg));
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

// ---------------------------------------------------------------------------
// Port selection, hub preflight, enrollment
// ---------------------------------------------------------------------------

/// A port is free only if nothing answers on loopback and loopback can bind it. Never bind
/// 0.0.0.0 here: on Windows a wildcard listener makes Defender Firewall pop up "allow this app
/// on public and private networks?" for the installer itself. A wildcard listener held by
/// another program (a hub on this PC) still answers the loopback connect, so it is caught too.
fn port_is_free(port: u16) -> bool {
    use std::net::{SocketAddr, TcpListener, TcpStream};
    let loopback = SocketAddr::from(([127, 0, 0, 1], port));
    if TcpStream::connect_timeout(&loopback, Duration::from_millis(400)).is_ok() {
        return false;
    }
    TcpListener::bind(loopback).is_ok()
}

/// `requested` if free, otherwise the next free port above it. The employee edition
/// shares computers with the hub, whose default port is the same 8787.
pub fn pick_port(requested: u16, is_free: impl Fn(u16) -> bool) -> Option<u16> {
    (0..64u32)
        .filter_map(|i| u16::try_from(requested as u32 + i).ok())
        .find(|p| is_free(*p))
}

fn preflight_hub(hub: &str, log: &InstallLog) -> Result<(), String> {
    if !hub.starts_with("http://") {
        log.line("hub preflight skipped (https is verified by the enrollment step)");
        return Ok(());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(8))
        .build();
    let url = format!("{hub}/api/health");
    log.line(&format!("hub preflight: GET {url}"));
    let (status, ctype, body) = match agent.get(&url).call() {
        Ok(r) => {
            let ct = r.content_type().to_string();
            (r.status(), ct, r.into_string().unwrap_or_default())
        }
        Err(ureq::Error::Status(code, r)) => {
            let ct = r.content_type().to_string();
            (code, ct, r.into_string().unwrap_or_default())
        }
        Err(e) => {
            return Err(format!(
                "cannot reach the hub at {hub}: {e}. Check that the hub PC is on, that this PC is on the same network or VPN, and that the hub's firewall allows its port."
            ))
        }
    };
    crate::pairing::judge_health_body(status, &ctype, &body).map_err(|e| format!("{hub}: {e}"))
}

const TAILSCALE_MSI: &str = "https://pkgs.tailscale.com/stable/tailscale-setup-latest-amd64.msi";

/// Whether `{hub}/api/health` answers 200, through Windows' own HTTPS and certificate store.
fn hub_answers(hub: &str) -> bool {
    let ps = format!("try {{ (Invoke-WebRequest -UseBasicParsing -TimeoutSec 5 -Uri '{hub}/api/health').StatusCode }} catch {{ 0 }}");
    run_hidden("powershell.exe", &["-NoProfile", "-Command", &ps]).is_ok_and(|o| o.trim() == "200")
}

/// The hub answers only on the company network (Headscale, joined with the Tailscale app).
/// Installs the app if it is missing and joins with the pairing code's one-time key. A PC that
/// already reaches the hub is left as it is.
fn join_company_network(p: &crate::pairing::Pairing, log: &InstallLog) -> Result<(), String> {
    if hub_answers(&p.hub_url) {
        log.line("network: the hub already answers, so this PC is on the company network");
        return Ok(());
    }
    let ts = Path::new(r"C:\Program Files\Tailscale\tailscale.exe");
    if !ts.exists() {
        let msi = std::env::temp_dir().join("ergon-tailscale-setup.msi");
        log.line(&format!("network: downloading {TAILSCALE_MSI}"));
        // Only an installer signed by Tailscale Inc. is run.
        let ps = format!(
            "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -UseBasicParsing -Uri '{TAILSCALE_MSI}' -OutFile '{0}'; $s = Get-AuthenticodeSignature -LiteralPath '{0}'; \"$($s.Status)|$($s.SignerCertificate.Subject)\"",
            msi.display()
        );
        let sig = run_hidden("powershell.exe", &["-NoProfile", "-Command", &ps])?;
        log.line(&format!("network: installer signature {sig}"));
        if !(sig.starts_with("Valid|") && sig.contains("O=Tailscale Inc.")) {
            let _ = std::fs::remove_file(&msi);
            return Err(format!("the downloaded Tailscale installer is not signed by Tailscale ({sig})"));
        }
        let server = format!("TS_LOGINSERVER={}", p.net_server);
        let res = run_hidden("msiexec.exe", &["/i", &msi.to_string_lossy(), "/quiet", "/norestart", "TS_UNATTENDEDMODE=always", "TS_NOLAUNCH=1", "TS_ONBOARDING_FLOW=hide", &server]);
        let _ = std::fs::remove_file(&msi);
        res?;
    }
    log.line(&format!("network: joining {}", p.net_server));
    let ts = ts.to_string_lossy();
    // Without a timeout Tailscale waits forever when it cannot reach the network's address.
    let args = ["up", "--login-server", &p.net_server, "--auth-key", &p.net_key, "--unattended", "--reset", "--timeout", "45s"];
    // The Tailscale service can take a few seconds to start after a fresh install.
    let start = std::time::Instant::now();
    while let Err(e) = run_hidden(&ts, &args) {
        if e.contains("authkey") {
            log.line(&format!("network: {}", e.replace(p.net_key.as_str(), "<key>")));
            return Err("This code was already used or is too old. Ask for a new one: each code works once and lasts a day.".to_string());
        }
        if start.elapsed() > Duration::from_secs(90) {
            log.line(&format!("network: {}", e.replace(p.net_key.as_str(), "<key>")));
            return Err(format!(
                "{} did not let this PC in. Check that the PC is online and its clock is right, then try again.",
                p.net_server.trim_start_matches("https://")
            ));
        }
        std::thread::sleep(Duration::from_secs(3));
    }
    for _ in 0..30 {
        if hub_answers(&p.hub_url) {
            log.line("network: joined, the hub answers");
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    Err(format!("this PC joined the company network, but the hub at {} does not answer yet", p.hub_url))
}

fn enroll_with_hub(
    cli_exe: &Path,
    hub: &str,
    token: &str,
    key: &str,
    data_dir: &Path,
    pc_name: &str,
    log: &InstallLog,
) -> Result<(), String> {
    let mut cmd = hidden_cmd(&cli_exe.to_string_lossy());
    cmd.args(["node-agent", "--enroll", "--hub", hub, "--token", token, "--data"])
        .arg(data_dir)
        .args(["--name", pc_name]);
    if !key.is_empty() {
        cmd.args(["--hub-pubkey", key]);
    }
    log.line(&format!("enrolling '{pc_name}' with {hub}"));
    let out = cmd.output().map_err(|e| format!("could not run {}: {e}", cli_exe.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    log.line(&format!("enroll exit={:?} stdout={stdout} stderr={stderr}", out.status.code()));
    if out.status.success() {
        return Ok(());
    }
    let detail = if stderr.is_empty() { stdout } else { stderr };
    Err(format!(
        "pairing with the hub failed. {}",
        detail.trim_start_matches("ergon node-agent --enroll:").trim()
    ))
}

#[derive(Default)]
struct Footprint {
    install_dir_existed: bool,
    data_dir_existed: bool,
}

fn rollback(install_dir: &Path, data_dir: &Path, port: u16, fp: &Footprint, log: &InstallLog) {
    if fp.install_dir_existed {
        log.line("rollback: an earlier install exists, so files were left in place");
        return;
    }
    log.line("rollback: removing the partial install (service, tasks, firewall, shortcuts, files)");
    match run_uninstall(install_dir, data_dir, !fp.data_dir_existed, Some(port), |_, _| {}) {
        Ok(()) => log.line("rollback: done"),
        Err(e) => log.line(&format!("rollback: incomplete: {e}")),
    }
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
    let log = InstallLog::open(data_dir);
    log.line(&format!(
        "edition={} install_dir={} data_dir={}",
        if is_management_edition() { "management" } else { "employee" },
        install_dir.display(),
        data_dir.display()
    ));
    let mut fp = Footprint {
        install_dir_existed: install_dir.join(cli_exe_name()).exists(),
        data_dir_existed: data_dir.exists(),
    };
    let mut port_used = cfg.port;
    let res = install_steps(cfg, install_dir, data_dir, &log, &mut fp, &mut port_used, &mut on_progress);
    match res {
        Ok(r) => {
            log.line(&format!(
                "install complete: port={} enrolled={} health_ok={}",
                r.port, r.enrolled_node, r.health_ok
            ));
            Ok(r)
        }
        Err(e) => {
            log.line(&format!("INSTALL FAILED: {e}"));
            rollback(install_dir, data_dir, port_used, &fp, &log);
            Err(format!("{e}\n\nNothing was left half-installed. Details: {}", log.path().display()))
        }
    }
}

fn install_steps<F>(
    cfg: &PreconfiguredSetup,
    install_dir: &Path,
    data_dir: &Path,
    log: &InstallLog,
    _fp: &mut Footprint,
    port_used: &mut u16,
    on_progress: &mut F,
) -> Result<InstallResult, String>
where
    F: FnMut(u8, &str),
{
    let is_host = is_management_edition();
    let role_mode = if is_host { "manager" } else { "employee" };
    let svc_name = service_name();

    // 1. Work out what was pasted before touching the machine.
    on_progress(3, "Checking your code...");
    let mut pairing = crate::pairing::Pairing::default();
    if !is_host {
        pairing = crate::pairing::resolve(&[
            &cfg.pair_code,
            &cfg.hub_url,
            &cfg.pair_token,
            &cfg.hub_pubkey_hex,
        ])
        .map_err(|e| format!("The pairing details cannot be used: {e}"))?;
        let already = data_dir.join("node_identity.json").exists();
        crate::pairing::require_complete(&pairing, already)
            .map_err(|e| format!("The pairing details are incomplete: {e}"))?;
        crate::pairing::require_secure_hub(&pairing.hub_url)
            .map_err(|e| format!("Cannot pair: {e}"))?;
        if !pairing.hub_url.is_empty() {
            log.line(&format!(
                "pairing: hub={} token_present={} key_pinned={}",
                pairing.hub_url,
                !pairing.token.is_empty(),
                !pairing.hub_pubkey_hex.is_empty()
            ));
            if !pairing.net_key.is_empty() {
                on_progress(5, "Joining the company network...");
                join_company_network(&pairing, log)
                    .map_err(|e| e.replace(&pairing.net_key, "***"))?;
            }
            if !pairing.token.is_empty() {
                on_progress(6, "Contacting your company...");
                preflight_hub(&pairing.hub_url, log).map_err(|e| format!("Cannot pair: {e}"))?;
            }
        }
    }

    on_progress(10, "Getting ready...");
    let _ = hidden_cmd("sc.exe").args(["stop", svc_name]).output();
    if !is_host {
        // ErgonNodeAgent belongs to the employee edition; a hub install on the same PC leaves it running.
        let _ = hidden_cmd("schtasks.exe")
            .args(["/End", "/TN", "ErgonNodeAgent"])
            .output();
    }
    stop_processes_in_dir(install_dir, data_dir);

    // 2. Pick a port that is actually free (employee and hub often share a PC).
    let requested = if cfg.port > 0 { cfg.port } else { 8787 };
    let port = pick_port(requested, port_is_free)
        .ok_or_else(|| format!("no free TCP port found from {requested} upward"))?;
    if port != requested {
        log.line(&format!("port {requested} is in use on this PC; using {port}"));
        on_progress(14, &format!("Port {requested} is taken on this PC, using {port} instead..."));
    }
    *port_used = port;
    // Management pages are always loopback-only inside the hub; this only decides
    // whether other PCs may reach the hub's port at all.
    let lan = cfg.phone_access;
    let bind_host = if lan { "0.0.0.0" } else { "127.0.0.1" };
    log.line(&format!("bind={bind_host} port={port} lan_access={lan}"));

    on_progress(25, "Copying Ergon to this PC...");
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

    on_progress(45, "Saving settings...");
    let mut env_lines = vec![
        format!("ERGON_DATA_DIR={}", data_dir.display()),
        format!("ERGON_HOST={bind_host}"),
        format!("ERGON_PORT={port}"),
        format!("ERGON_MODE={role_mode}"),
        "ERGON_NO_OPEN=1".to_string(),
    ];
    if !pairing.hub_url.is_empty() {
        env_lines.push(format!("ERGON_HUB_URL={}", pairing.hub_url));
    }
    if !pairing.hub_pubkey_hex.is_empty() {
        env_lines.push(format!("ERGON_HUB_PUBKEY={}", pairing.hub_pubkey_hex));
    }
    let env_text = format!("{}\r\n", env_lines.join("\r\n"));
    std::fs::write(data_dir.join("ergon.env"), env_text.as_bytes())
        .map_err(|e| format!("write ergon.env: {e}"))?;

    let cli_str = cli_exe.to_string_lossy().to_string();
    let data_str = data_dir.to_string_lossy().to_string();

    // 3. Pair BEFORE the service and shortcuts exist, so a refusal leaves nothing behind.
    let pc_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WORKSTATION".to_string());
    let mut enrolled_node = false;
    if !is_host && !pairing.hub_url.is_empty() && !pairing.token.is_empty() {
        on_progress(50, "Connecting this PC to your company...");
        // Scheduled tasks do not inherit the setup process's environment. Persist
        // an explicitly supplied public CA for subsequent agent connections.
        if let Some(source) = std::env::var_os("ERGON_HUB_CA_CERT").filter(|p| !p.is_empty()) {
            use std::io::Read;
            let mut pem = Vec::new();
            std::fs::File::open(&source)
                .map_err(|e| format!("cannot read the configured hub CA: {e}"))?
                .take(1_048_577)
                .read_to_end(&mut pem)
                .map_err(|e| format!("cannot read the configured hub CA: {e}"))?;
            if pem.is_empty() || pem.len() > 1_048_576 {
                return Err("the configured hub CA is empty or exceeds 1 MiB".into());
            }
            std::fs::write(data_dir.join("hub-ca.pem"), &pem)
                .map_err(|e| format!("cannot save the configured hub CA: {e}"))?;
        }
        enroll_with_hub(
            &cli_exe,
            &pairing.hub_url,
            &pairing.token,
            &pairing.hub_pubkey_hex,
            data_dir,
            &pc_name,
            log,
        )?;
        enrolled_node = true;
    }

    if is_host && !cfg.admin_user.trim().is_empty() && !cfg.admin_password.is_empty() {
        on_progress(54, "Creating Management Console administrator account...");
        let r = run_hidden(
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
        if let Err(e) = r {
            log.line(&format!("admin account creation failed: {e}"));
            return Err("could not create the administrator account (see the log); the password may be too short".to_string());
        }
    }

    on_progress(60, "Setting Ergon to start with Windows...");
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
    run_hidden(&cli_str, &svc_args).map_err(|e| {
        log.line(&format!("service install failed: {e}"));
        format!("could not install the Ergon background service: {e}")
    })?;

    on_progress(72, "Checking network settings...");
    configure_firewall(&cli_exe, port, lan, log);

    if enrolled_node {
        on_progress(80, "Finishing the connection...");
        register_node_agent_task(
            &desktop_exe,
            &pairing.hub_url,
            &pairing.hub_pubkey_hex,
            data_dir,
            &pc_name,
        )
        .map_err(|e| format!("could not register the workstation agent task: {e}"))?;
    }
    // The hub edition never touches ErgonNodeAgent: on a PC that also runs the employee
    // edition, that task belongs to the employee install.

    on_progress(88, "Adding Ergon to the desktop and Start menu...");
    create_shortcuts(&desktop_exe, install_dir, data_dir, is_host, port)?;
    register_add_remove_programs(install_dir, &desktop_exe, &uninstaller_exe, port);

    on_progress(95, "Making sure everything works...");
    let (health_ok, phone_urls) = fetch_status_urls(port);
    log.line(&format!("local health_ok={health_ok}"));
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
    on_progress(100, "Done.");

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

fn port_from_env_file(data_dir: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(data_dir.join("ergon.env")).ok()?;
    text.lines()
        .find_map(|l| l.trim().strip_prefix("ERGON_PORT="))
        .and_then(|v| v.trim().parse::<u16>().ok())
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
    let port = port_hint
        .or_else(|| port_from_env_file(data_dir))
        .unwrap_or(8787);
    let rule = format!("Ergon Server (TCP {port})");
    let _ = hidden_cmd("netsh.exe")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={rule}")])
        .output();

    // The two editions share the "Ergon" Start Menu folder and the public desktop, so each one
    // removes only its own shortcut and the folder only when nothing else is left in it.
    let own_lnk = if is_management_edition() {
        "Ergon Management Console.lnk"
    } else {
        "Ergon.lnk"
    };
    let ps_clean = r#"
$lnk = '__LNK__'
$folders = @(
  (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\Ergon'),
  (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Ergon')
)
$files = @(
  (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) $lnk),
  (Join-Path ([Environment]::GetFolderPath('Desktop')) $lnk)
) + ($folders | ForEach-Object { Join-Path $_ $lnk })
foreach ($f in $files) {
  if (Test-Path -LiteralPath $f) { Remove-Item -LiteralPath $f -Force -ErrorAction SilentlyContinue }
}
foreach ($d in $folders) {
  if ((Test-Path -LiteralPath $d) -and -not (Get-ChildItem -LiteralPath $d -Force -ErrorAction SilentlyContinue)) {
    Remove-Item -LiteralPath $d -Force -ErrorAction SilentlyContinue
  }
}
"#
    .replace("__LNK__", own_lnk);
    let _ = hidden_cmd("powershell.exe")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps_clean])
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

pub fn launch_desktop_app(install_dir: &Path, data_dir: &Path, _role: &str, port: u16) -> Result<(), String> {
    let desktop_exe = install_dir.join("ergon-desktop.exe");
    if !desktop_exe.exists() {
        return Err(format!("{} not found", desktop_exe.display()));
    }
    let mut cmd = Command::new(&desktop_exe);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()]);
    cmd.arg("--data").arg(data_dir);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ergon-setup-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn fake_server(content_type: &'static str, body: &'static str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().take(4) {
                let mut s = s.unwrap();
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn redacts_tokens_in_log_lines() {
        assert_eq!(redact("x ergd_abc-123_Z y ergd_q"), "x ergd_*** y ergd_***");
        assert_eq!(redact("no secrets"), "no secrets");
    }

    #[test]
    fn port_picker_skips_busy_ports() {
        assert_eq!(pick_port(8787, |_| true), Some(8787));
        assert_eq!(pick_port(8787, |p| p >= 8789), Some(8789));
        assert_eq!(pick_port(65535, |_| false), None);
        // a wildcard listener held by another program (hub on the same PC)
        let held = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        let busy = held.local_addr().unwrap().port();
        assert_ne!(pick_port(busy, port_is_free), Some(busy));
        // a loopback-only listener (the Windows case that slipped past a wildcard-only check)
        let lo = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let lo_port = lo.local_addr().unwrap().port();
        assert!(!port_is_free(lo_port));
        drop(lo);
    }

    #[test]
    fn log_lives_beside_data_dir_and_survives_purge() {
        let root = scratch("log");
        let data = root.join("Ergon").join("data");
        let log = InstallLog::open(&data);
        log.line("hello ergd_secret");
        assert_eq!(log.path(), root.join("Ergon").join("logs").join("install.log"));
        let text = std::fs::read_to_string(log.path()).unwrap();
        assert!(text.contains("hello ergd_***") && !text.contains("secret"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn preflight_rejects_html_redirect_pages_and_non_hubs() {
        let root = scratch("pre");
        let log = InstallLog::open(&root.join("Ergon").join("data"));
        let html = fake_server("text/html", "<html>sign in</html>");
        let e = preflight_hub(&html, &log).unwrap_err();
        assert!(e.contains("web page"), "{e}");
        let emp = fake_server("application/json", r#"{"name":"ergon","mode":"employee"}"#);
        assert!(preflight_hub(&emp, &log).unwrap_err().contains("employee workstation"));
        let hub = fake_server("application/json", r#"{"name":"ergon","mode":"manager"}"#);
        assert!(preflight_hub(&hub, &log).is_ok());
        let dead = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}", l.local_addr().unwrap())
        };
        assert!(preflight_hub(&dead, &log).unwrap_err().contains("cannot reach"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn remote_cleartext_hub_is_refused_before_installing() {
        let root = scratch("insecure-hub");
        let (inst, data) = (root.join("program"), root.join("data"));
        let cfg = PreconfiguredSetup {
            hub_url: "http://10.0.2.2:18955".into(),
            pair_token: "ergd_1234567890abcdef".into(),
            ..PreconfiguredSetup::default()
        };
        let err = run_install(&cfg, &inst, &data, |_, _| {}).unwrap_err();
        assert!(err.contains("HTTPS"), "{err}");
        assert!(!inst.exists() && !data.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn bad_paste_fails_before_touching_the_machine_and_keeps_a_log() {
        let root = scratch("badpaste");
        let (inst, data) = (root.join("Program Files").join("Ergon"), root.join("Ergon").join("data"));
        let cfg = PreconfiguredSetup {
            hub_url: "https://mail.google.com/mail/u/0/#inbox/abc".to_string(),
            ..PreconfiguredSetup::default()
        };
        let mut steps = Vec::new();
        let err = match run_install(&cfg, &inst, &data, |p, m| steps.push((p, m.to_string()))) {
            Ok(_) => panic!("a Gmail link must not install"),
            Err(e) => e,
        };
        assert!(err.contains("Google/Gmail"), "{err}");
        assert!(err.contains("install.log"), "{err}");
        assert!(!inst.exists(), "no install dir may be created");
        assert!(!data.exists(), "no data dir may be created");
        let log = std::fs::read_to_string(log_path(&data)).unwrap();
        assert!(log.contains("INSTALL FAILED"), "{log}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn failure_after_extraction_rolls_back_a_fresh_install() {
        // Linux builds carry no payload, so extraction fails after the directories exist:
        // the same cleanup path a refused pairing takes on Windows.
        let root = scratch("rollback");
        let (inst, data) = (root.join("Program Files").join("Ergon"), root.join("Ergon").join("data"));
        let cfg = PreconfiguredSetup::default();
        let err = match run_install(&cfg, &inst, &data, |_, _| {}) {
            Ok(_) => panic!("empty payload must fail"),
            Err(e) => e,
        };
        assert!(err.contains("Nothing was left half-installed"), "{err}");
        assert!(!inst.exists(), "install dir rolled back");
        assert!(!data.exists(), "fresh data dir rolled back");
        let log = std::fs::read_to_string(log_path(&data)).unwrap();
        assert!(log.contains("rollback: done"), "{log}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
