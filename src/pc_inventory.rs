//! Every company PC reports what is on it, and Ergon keeps the PCs patched.
//!
//! **On each PC** the node agent looks at its own machine, with fixed read-only commands and no model:
//! the operating system, installed software, updates waiting (Windows Update and winget on Windows,
//! apt on Debian and Ubuntu), free disk, certificates close to expiring, and whether a restart is
//! waiting. It reports when it connects, every six hours, and after each patch.
//!
//! **On the box** the latest report per PC is kept in `company/pc_inventory.json`. The IT desk duty
//! reads it, offers one approval ("update these PCs tonight") for the PCs that are behind, runs the
//! approved updates through the node (fixed commands, update ids checked, never a free command),
//! then looks at the PC again and says whether the updates really went in. Agents answer "which PCs
//! are behind and why?" from the `pcs` table of `query_company_db`.

use crate::desktop_control::DesktopNode;
use crate::records::{self, now_millis};
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc::Sender, Arc};
use std::time::{Duration, Instant};

const HOUR_MS: u64 = 3_600_000;
const DAY_MS: u64 = 86_400_000;
/// How often a connected PC looks at itself again (`ERGON_PC_SCAN_SECS` shortens it for tests).
const SCAN_EVERY_SECS: u64 = 6 * 3600;
/// A PC that has not reported for this long is called silent.
const SILENT_DAYS: u64 = 3;
/// One approval is offered once a PC has a security update waiting or this many updates.
const PROPOSE_AT: usize = 5;
/// A tonight job waits this long for the PC to be on in the evening before it gives up.
const JOB_WAIT_MS: u64 = 36 * HOUR_MS;
/// A job started on a PC must report back within this time.
const JOB_RUN_MS: u64 = 60 * 60_000;
/// After the install report, the fresh look at the PC must arrive within this time.
const RECHECK_MS: u64 = 15 * 60_000;
const REPEAT_QUIET_MS: u64 = 7 * DAY_MS;
const MAX_ITEMS: usize = 100;
const MAX_SOFTWARE: usize = 4000;
const LOW_DISK_PCT: f64 = 10.0;
const LOW_DISK_GB: f64 = 5.0;
const CERT_WARN_DAYS: i64 = 30;
const EVENING_FROM: u64 = 18;
const MORNING_TO: u64 = 6;

// shortcut: the end-of-support lists below are as of December 2026; edit them when a product's date passes.
const OLD_OS: &[(&str, &str)] = &[
    ("windows 7", "Windows 7 no longer gets security fixes"),
    ("windows 8", "Windows 8 no longer gets security fixes"),
    ("windows 10", "Windows 10 stopped getting security fixes in October 2025 unless the company pays for extended updates"),
    ("ubuntu 18.04", "Ubuntu 18.04 no longer gets security fixes"),
    ("ubuntu 20.04", "Ubuntu 20.04 no longer gets free security fixes"),
    ("debian gnu/linux 10", "Debian 10 no longer gets security fixes"),
    ("debian gnu/linux 11", "Debian 11 no longer gets security fixes"),
];
const OLD_APPS: &[(&str, &str)] = &[
    ("adobe flash", "Flash Player stopped getting fixes in 2020"),
    ("silverlight", "Silverlight stopped getting fixes in 2021"),
    ("quicktime", "QuickTime for Windows stopped getting fixes in 2016"),
    ("python 2.", "Python 2 stopped getting fixes in 2020"),
    ("java(tm) 6", "Java 6 stopped getting fixes years ago"),
    ("java(tm) 7", "Java 7 stopped getting fixes years ago"),
    ("java 6 update", "Java 6 stopped getting fixes years ago"),
    ("java 7 update", "Java 7 stopped getting fixes years ago"),
    ("office 2010", "Office 2010 no longer gets security fixes"),
    ("office 2013", "Office 2013 no longer gets security fixes"),
    ("office 2016", "Office 2016 stopped getting security fixes in October 2025"),
    ("office 2019", "Office 2019 stopped getting security fixes in October 2025"),
];

// ---------------------------------------------------------------------------
// On the PC: look at the machine
// ---------------------------------------------------------------------------

/// Looking at the PC and patching it never run at the same time (the package manager would refuse the second).
static NODE_WORK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Runs one program with no shell, for at most `secs`, and gives back what it printed.
fn run(program: &str, args: &[&str], secs: u64) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).env("DEBIAN_FRONTEND", "noninteractive").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    let mut child = cmd.spawn().map_err(|e| format!("{program}: {e}"))?;
    let drain = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(r) = r {
                let _ = r.take(16 * 1024 * 1024).read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    };
    let (out, err) = (
        drain(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>)),
        drain(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)),
    );
    let end = Instant::now() + Duration::from_secs(secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} took longer than {secs} seconds"));
            }
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() {
        return Ok(out);
    }
    let said = if err.trim().is_empty() { &out } else { &err };
    let tail: String = said.trim().chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
    Err(format!("{program} failed: {}", tail.split_whitespace().collect::<Vec<_>>().join(" ")))
}

fn powershell(script: &str, secs: u64) -> Result<String, String> {
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = crate::desktop_driver::encode_base64(&utf16);
    run("powershell.exe", &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded], secs)
}

fn parse_dpkg(out: &str) -> Vec<Value> {
    out.lines()
        .filter_map(|l| {
            let mut p = l.split('\t');
            let (name, version, state) = (p.next()?, p.next()?, p.next()?);
            state.starts_with("ii").then(|| json!({"name": name, "version": version}))
        })
        .collect()
}

/// The upgrades `apt-get -s dist-upgrade` would make: `Inst pkg [old] (new suite [arch])`.
fn parse_apt_sim(out: &str) -> Vec<Value> {
    out.lines()
        .filter_map(|l| {
            let (name, rest) = l.strip_prefix("Inst ")?.split_once(' ')?;
            let (from, rest) = rest.strip_prefix('[')?.split_once("] (")?;
            let (to, tail) = rest.split_once(' ')?;
            Some(json!({"id": format!("apt:{name}"), "name": name, "from": from, "to": to, "security": tail.to_ascii_lowercase().contains("security")}))
        })
        .collect()
}

/// `winget upgrade`'s table: columns are found from the header's positions.
fn parse_winget(out: &str) -> Vec<Value> {
    let lines: Vec<Vec<char>> = out.split('\n').map(|l| l.rsplit('\r').next().unwrap_or("").chars().collect()).collect();
    let Some(h) = lines.iter().position(|l| l.iter().collect::<String>().starts_with("Name") && l.iter().collect::<String>().contains("Available")) else { return vec![] };
    let head: String = lines[h].iter().collect();
    let col = |name: &str| head.find(name).map(|b| head[..b].chars().count());
    let (Some(id), Some(ver), Some(avail)) = (col("Id"), col("Version"), col("Available")) else { return vec![] };
    let src = col("Source").unwrap_or(usize::MAX);
    let cell = |l: &[char], a: usize, b: usize| l.iter().skip(a).take(b.saturating_sub(a)).collect::<String>().trim().to_string();
    lines[h + 2..]
        .iter()
        .take_while(|l| !l.iter().all(|c| c.is_whitespace()))
        .filter(|l| l.len() > avail)
        .filter_map(|l| {
            let (name, pid, from, to) = (cell(l, 0, id), cell(l, id, ver), cell(l, ver, avail), cell(l, avail, src));
            (!pid.is_empty() && !to.is_empty() && !pid.contains(' ')).then(|| json!({"id": format!("winget:{pid}"), "name": name, "from": from, "to": to, "security": false}))
        })
        .collect()
}

fn os_release(text: &str, key: &str) -> String {
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix('=')).map(|v| v.trim_matches('"').to_string()).unwrap_or_default()
}

fn is_root() -> bool {
    #[cfg(unix)]
    return unsafe { libc::geteuid() } == 0;
    #[cfg(not(unix))]
    false
}

fn linux_scan() -> Value {
    let osr = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let os = json!({"family": "linux", "name": os_release(&osr, "PRETTY_NAME"), "version": os_release(&osr, "VERSION_ID")});
    let uptime_days = std::fs::read_to_string("/proc/uptime").ok().and_then(|t| t.split('.').next()?.parse::<u64>().ok()).map_or(0, |s| s / 86_400);
    let reboot_pending = Path::new("/var/run/reboot-required").exists();
    let mut certs = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir("/usr/local/share/ca-certificates").into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.extend(std::fs::read_dir("/etc/letsencrypt/live").into_iter().flatten().flatten().map(|e| e.path().join("cert.pem")));
    for f in files {
        if let Some(ms) = std::fs::read_to_string(&f).ok().as_deref().and_then(crate::watch::cert_expiry_ms) {
            certs.push(json!({"name": f.display().to_string(), "expires_ms": ms}));
        }
    }
    let base = json!({"os": os, "uptime_days": uptime_days, "reboot_pending": reboot_pending, "certs": certs});
    let Ok(dpkg) = run("dpkg-query", &["-W", "-f=${Package}\t${Version}\t${db:Status-Abbrev}\n"], 60) else {
        return merge(base, json!({"software": [], "updates": [], "updates_note": "This Linux PC has no apt, so its software and updates are not checked (only Debian and Ubuntu PCs are, so far)"}));
    };
    // shortcut: Debian-family only; add dnf/rpm when a company runs Fedora or Red Hat PCs.
    let mut note = Value::Null;
    if is_root() {
        if let Err(e) = run("apt-get", &["update", "-qq"], 180) {
            note = json!(format!("The list of available updates could not be refreshed ({e})"));
        }
    } else {
        note = json!("Ergon is not running as root on this PC, so the list of available updates may be out of date");
    }
    let updates = match run("apt-get", &["-s", "-o", "Debug::NoLocking=true", "dist-upgrade"], 120) {
        Ok(sim) => parse_apt_sim(&sim),
        Err(e) => {
            note = json!(format!("Updates could not be listed ({e})"));
            vec![]
        }
    };
    merge(base, json!({"software": parse_dpkg(&dpkg), "updates": updates, "updates_note": note}))
}

fn merge(mut a: Value, b: Value) -> Value {
    if let (Some(a), Some(b)) = (a.as_object_mut(), b.as_object()) {
        a.extend(b.clone());
    }
    a
}

const WINDOWS_SCAN: &str = r#"
$ErrorActionPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.Encoding]::UTF8
$os=Get-CimInstance Win32_OperatingSystem
$sw=@()
foreach($k in 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*'){
  foreach($p in (Get-ItemProperty $k)){ if($p.DisplayName -and -not $p.SystemComponent -and -not $p.ParentKeyName){ $sw+=@{name=[string]$p.DisplayName;version=[string]$p.DisplayVersion} } } }
$certs=@()
foreach($c in (Get-ChildItem Cert:\LocalMachine\My)){ $certs+=@{name=[string]$c.Subject;expires_ms=[int64]([DateTimeOffset]$c.NotAfter).ToUnixTimeMilliseconds()} }
$upd=@();$note=$null
try{
  $r=(New-Object -ComObject Microsoft.Update.Session).CreateUpdateSearcher().Search("IsInstalled=0 and IsHidden=0 and Type='Software'")
  foreach($u in $r.Updates){
    $cats=@(); foreach($c in $u.Categories){$cats+=$c.Name}
    if($cats -contains 'Upgrades'){continue}
    $upd+=@{id='wua:'+$u.Identity.UpdateID;name=[string]$u.Title;from='';to='';security=[bool]($u.MsrcSeverity -or ($cats -contains 'Security Updates') -or ($cats -contains 'Critical Updates'))}
  }
}catch{$note='Windows Update could not be asked: '+$_.Exception.Message}
$rb=[bool]((Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired') -or (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending'))
@{os=@{family='windows';name=[string]$os.Caption;version=[string]$os.Version};uptime_days=[int]((Get-Date)-$os.LastBootUpTime).TotalDays;reboot_pending=$rb;software=$sw;certs=$certs;updates=$upd;updates_note=$note}|ConvertTo-Json -Depth 6 -Compress
"#;

fn windows_scan() -> Value {
    let mut v = match powershell(WINDOWS_SCAN, 300).and_then(|t| serde_json::from_str::<Value>(t.trim()).map_err(|e| format!("unreadable answer: {e}"))) {
        Ok(v) => v,
        Err(e) => return json!({"os": {"family": "windows"}, "software": [], "updates": [], "updates_note": format!("This PC could not be looked at ({e})")}),
    };
    match run("winget", &["upgrade", "--accept-source-agreements", "--disable-interactivity"], 180) {
        Ok(t) => v["updates"].as_array_mut().into_iter().for_each(|u| u.extend(parse_winget(&t))),
        Err(_) if v["updates_note"].is_null() => v["updates_note"] = json!("winget was not found, so apps other than Windows itself are not checked for updates"),
        Err(_) => {}
    }
    v
}

/// What this PC looks like now. Never fails: whatever could not be read says so in `updates_note`.
pub fn scan() -> Value {
    let _one_at_a_time = NODE_WORK.lock().unwrap_or_else(|p| p.into_inner());
    let mut s = if cfg!(windows) { windows_scan() } else { linux_scan() };
    let drive = if cfg!(windows) { format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())) } else { "/".to_string() };
    let disks: Vec<Value> = crate::watch::disk_free(Path::new(&drive))
        .map(|(free, total)| json!({"mount": drive, "free_gb": free as f64 / 1e9, "total_gb": total as f64 / 1e9}))
        .into_iter()
        .collect();
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string())).unwrap_or_default();
    s["scanned_ms"] = json!(now_millis());
    s["host"] = json!(host);
    s["disks"] = json!(disks);
    s["shared_systems"] = json!(scan_shared_drives());
    s
}

const SYSTEM_EXTS: &[&str] = &[
    "xlsx", "xlsm", "xls", "csv", "tsv", "ods", "accdb", "mdb", "sqlite", "db", "docx", "pdf",
];
const SYSTEM_NAME_HINTS: &[&str] = &[
    "master", "tracker", "log", "roster", "schedule", "register", "ledger",
    "inventory", "list", "orders", "quotes", "clients", "claims", "waitlist",
    "invoices", "calibration", "detention", "schedule", "payroll", "dispatch",
];

fn format_share_path(base: &Path, file: &Path) -> String {
    let rel = file
        .strip_prefix(base)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/");
    let base_s = base.to_string_lossy().replace('\\', "/");
    if base_s.len() >= 2 && base_s.as_bytes()[1] == b':' {
        let drive = base_s.trim_end_matches('/');
        format!("{drive}/{}", rel.trim_start_matches('/'))
    } else if base_s.starts_with("/mnt/") || base_s.starts_with("/media/") {
        format!("{}/{}", base_s.trim_end_matches('/'), rel.trim_start_matches('/'))
    } else {
        format!("shared/{}", rel.trim_start_matches('/'))
    }
}

fn friendly_system_name(stem: &str) -> String {
    stem.replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn infer_rhythm(name: &str, mtime: Option<std::time::SystemTime>) -> String {
    let low = name.to_ascii_lowercase();
    for (kw, r) in [
        ("daily", "daily"),
        ("day", "daily"),
        ("weekly", "weekly"),
        ("week", "weekly"),
        ("monthly", "monthly"),
        ("month", "monthly"),
        ("quarter", "quarterly"),
    ] {
        if low.contains(kw) {
            return r.to_string();
        }
    }
    if let Some(Ok(elapsed)) = mtime.map(|t| t.elapsed()) {
        let days = elapsed.as_secs() / 86_400;
        if days <= 2 {
            return "daily".to_string();
        }
        if days <= 10 {
            return "weekly".to_string();
        }
        if days <= 45 {
            return "monthly".to_string();
        }
    }
    "active".to_string()
}

fn owners_from_rows(headers: &[String], rows: &[Vec<String>]) -> Vec<String> {
    let owner_col = headers.iter().position(|h| {
        let l = h.trim().to_ascii_lowercase();
        matches!(l.as_str(), "owner" | "owners" | "assigned" | "lead" | "created_by" | "createdby" | "staff")
    });
    let Some(idx) = owner_col else { return Vec::new() };
    let mut out = Vec::new();
    for r in rows.iter().take(25) {
        let val = r.get(idx).map(|s| s.trim()).unwrap_or("");
        if !val.is_empty() && val.len() <= 60 && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(val)) {
            out.push(val.to_string());
            if out.len() >= 5 {
                break;
            }
        }
    }
    out
}

fn inspect_system_candidate(base: &Path, file: &Path) -> Option<Value> {
    let ext = file.extension()?.to_str()?.to_ascii_lowercase();
    if !SYSTEM_EXTS.contains(&ext.as_str()) {
        return None;
    }
    let stem = file.file_stem()?.to_str()?.trim();
    if stem.is_empty() || stem.starts_with('.') || stem.starts_with("~$") {
        return None;
    }
    let meta = std::fs::metadata(file).ok()?;
    if !meta.is_file() || meta.len() > 25 * 1024 * 1024 {
        return None;
    }
    let name = friendly_system_name(stem);
    let low_name = name.to_ascii_lowercase();
    let name_hinted = SYSTEM_NAME_HINTS.iter().any(|h| low_name.contains(h));

    let mut owners: Vec<String> = Vec::new();
    let mut row_hint = String::new();
    let mut qualifies = matches!(ext.as_str(), "accdb" | "mdb" | "sqlite" | "db") || name_hinted;

    if matches!(ext.as_str(), "csv" | "tsv") {
        if let Ok(raw) = std::fs::read(file) {
            let text = String::from_utf8_lossy(&raw[..raw.len().min(512 * 1024)]);
            let delim = if ext == "tsv" { '\t' } else { ',' };
            let mut lines = text.lines().filter(|l| !l.trim().is_empty());
            if let Some(head_line) = lines.next() {
                let headers: Vec<String> = head_line.split(delim).map(|s| s.trim().trim_matches('"').to_string()).collect();
                let mut sample_rows = Vec::new();
                let mut total_rows = 0usize;
                for l in lines {
                    total_rows += 1;
                    if sample_rows.len() < 25 {
                        sample_rows.push(l.split(delim).map(|s| s.trim().trim_matches('"').to_string()).collect());
                    }
                }
                if total_rows >= 2 && headers.len() >= 2 {
                    qualifies = true;
                }
                owners = owners_from_rows(&headers, &sample_rows);
                let cols_preview: Vec<&str> = headers.iter().take(5).map(String::as_str).collect();
                row_hint = if cols_preview.is_empty() {
                    format!("{total_rows} rows")
                } else {
                    format!("{total_rows} rows ({})", cols_preview.join(", "))
                };
            }
        }
    } else if matches!(ext.as_str(), "xlsx" | "xlsm") {
        if let Ok(bytes) = std::fs::read(file) {
            if let Ok(sheets) = crate::docs::xlsx_sheets(&bytes) {
                if let Some(first) = sheets.first() {
                    let headers = first.rows.first().cloned().unwrap_or_default();
                    let data_rows: Vec<Vec<String>> = first.rows.iter().skip(1).cloned().collect();
                    let total_rows = data_rows.len();
                    if total_rows >= 2 && headers.len() >= 2 {
                        qualifies = true;
                    }
                    owners = owners_from_rows(&headers, &data_rows);
                    let cols_preview: Vec<&str> = headers.iter().take(5).map(String::as_str).collect();
                    row_hint = if cols_preview.is_empty() {
                        format!("{total_rows} rows")
                    } else {
                        format!("{total_rows} rows ({})", cols_preview.join(", "))
                    };
                }
            }
        }
    } else if qualifies {
        row_hint = format!("{ext} record ({} KB)", (meta.len() / 1024).max(1));
    }

    if !qualifies {
        return None;
    }
    if row_hint.is_empty() {
        row_hint = format!("{ext} system of record");
    }
    let update_rhythm = infer_rhythm(&name, meta.modified().ok());
    Some(json!({
        "name": name,
        "path": format_share_path(base, file),
        "owners": owners,
        "update_rhythm": update_rhythm,
        "row_hint": row_hint,
    }))
}

/// Scan one shared directory (bounded depth 4, max 500 files) for spreadsheets/docs acting as systems of record.
pub fn scan_shared_dir(base: &Path) -> Vec<Value> {
    if !base.is_dir() {
        return Vec::new();
    }
    let mut stack = vec![(base.to_path_buf(), 0usize)];
    let mut seen_files = 0usize;
    let mut systems = Vec::new();
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 || seen_files >= 500 || systems.len() >= 100 {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for ent in entries {
            if seen_files >= 500 || systems.len() >= 100 {
                break;
            }
            let p = ent.path();
            let fname = ent.file_name().to_string_lossy().to_string();
            if fname.starts_with('.') || matches!(fname.as_str(), "$RECYCLE.BIN" | "System Volume Information" | "node_modules") {
                continue;
            }
            if p.is_dir() {
                stack.push((p, depth + 1));
            } else if p.is_file() {
                seen_files += 1;
                if let Some(sys) = inspect_system_candidate(base, &p) {
                    systems.push(sys);
                }
            }
        }
    }
    systems
}

fn discover_shared_drive_roots() -> Vec<PathBuf> {
    if let Some(raw) = std::env::var_os("ERGON_SHARED_DRIVES") {
        let roots: Vec<PathBuf> = std::env::split_paths(&raw).filter(|p| p.is_dir()).take(8).collect();
        if !roots.is_empty() {
            return roots;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
            let mut roots = Vec::new();
            for line in mounts.lines() {
                let mut parts = line.split_whitespace();
                let (_dev, mnt, fstype) = match (parts.next(), parts.next(), parts.next()) {
                    (Some(d), Some(m), Some(f)) => (d, m, f),
                    _ => continue,
                };
                if matches!(fstype, "cifs" | "smb3" | "nfs" | "nfs4" | "fuse.sshfs" | "9p" | "davfs")
                    && !mnt.starts_with("/proc")
                    && !mnt.starts_with("/sys")
                {
                    let p = PathBuf::from(mnt);
                    if p.is_dir() {
                        roots.push(p);
                    }
                }
            }
            return roots.into_iter().take(8).collect();
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(out) = powershell("(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=4').DeviceID", 15) {
            return out
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .map(|d| PathBuf::from(format!("{d}\\")))
                .filter(|p| p.is_dir())
                .take(8)
                .collect();
        }
    }
    Vec::new()
}

/// Scan shared network drives visible to this PC for spreadsheets/documents acting as systems of record.
pub fn scan_shared_drives() -> Vec<Value> {
    let mut out = Vec::new();
    for root in discover_shared_drive_roots() {
        for sys in scan_shared_dir(&root) {
            out.push(sys);
            if out.len() >= 100 {
                return out;
            }
        }
    }
    out
}

fn valid_item(id: &str) -> bool {
    let Some((kind, rest)) = id.split_once(':') else { return false };
    let plain = |extra: &str| !rest.is_empty() && rest.len() <= 120 && !rest.starts_with(['-', '.']) && rest.chars().all(|c| c.is_ascii_alphanumeric() || extra.contains(c));
    match kind {
        "apt" => plain("+.-_:"),
        "winget" => plain(".-_+"),
        "wua" => rest.len() == 36 && plain("-"),
        _ => false,
    }
}

fn outcome(id: &str, r: &Result<String, String>) -> Value {
    json!({"id": id, "ok": r.is_ok(), "message": r.clone().unwrap_or_else(|e| e)})
}

/// Installs the named updates with fixed commands (the ids were checked by the caller) and says what happened to each.
fn apply(items: &[String]) -> (Vec<Value>, bool) {
    let _one_at_a_time = NODE_WORK.lock().unwrap_or_else(|p| p.into_inner());
    let pick = |kind: &str| items.iter().filter_map(|i| i.strip_prefix(kind)).map(str::to_string).collect::<Vec<_>>();
    let (mut out, mut reboot) = (Vec::new(), Path::new("/var/run/reboot-required").exists());
    let apt = pick("apt:");
    if !apt.is_empty() {
        let mut args = vec!["install", "--only-upgrade", "-y", "-o", "Dpkg::Options::=--force-confold", "-o", "Dpkg::Options::=--force-confdef"];
        args.extend(apt.iter().map(String::as_str));
        let r = run("apt-get", &args, 1800).map(|_| "installed".to_string());
        out.extend(apt.iter().map(|p| outcome(&format!("apt:{p}"), &r)));
        reboot |= Path::new("/var/run/reboot-required").exists();
    }
    for id in pick("winget:") {
        let r = run("winget", &["upgrade", "--id", &id, "--exact", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"], 1800).map(|_| "installed".to_string());
        out.push(outcome(&format!("winget:{id}"), &r));
    }
    let wua = pick("wua:");
    if !wua.is_empty() {
        let list = wua.iter().map(|g| format!("'{g}'")).collect::<Vec<_>>().join(",");
        let script = format!(
            "$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ids=@({list});\
             $s=New-Object -ComObject Microsoft.Update.Session;$r=$s.CreateUpdateSearcher().Search('IsInstalled=0 and IsHidden=0');\
             $col=New-Object -ComObject Microsoft.Update.UpdateColl;\
             foreach($u in $r.Updates){{if($ids -contains $u.Identity.UpdateID){{if(-not $u.EulaAccepted){{$u.AcceptEula()}};[void]$col.Add($u)}}}};\
             if($col.Count -eq 0){{'{{\"results\":[],\"reboot\":false}}';exit}};\
             $d=$s.CreateUpdateDownloader();$d.Updates=$col;[void]$d.Download();\
             $i=$s.CreateUpdateInstaller();$i.Updates=$col;$res=$i.Install();$o=@();\
             for($n=0;$n -lt $col.Count;$n++){{$o+=@{{id='wua:'+$col.Item($n).Identity.UpdateID;code=[int]$res.GetUpdateResult($n).ResultCode}}}};\
             @{{results=$o;reboot=[bool]$res.RebootRequired}}|ConvertTo-Json -Depth 4 -Compress"
        );
        match powershell(&script, 3600).and_then(|t| serde_json::from_str::<Value>(t.trim()).map_err(|e| format!("unreadable answer: {e}"))) {
            Ok(v) => {
                reboot |= v["reboot"] == true;
                for g in &wua {
                    let id = format!("wua:{g}");
                    let code = v["results"].as_array().into_iter().flatten().find(|r| r["id"].as_str().is_some_and(|i| i.eq_ignore_ascii_case(&id))).and_then(|r| r["code"].as_i64());
                    out.push(outcome(&id, &match code {
                        Some(2 | 3) => Ok("installed".to_string()),
                        Some(c) => Err(format!("Windows Update did not install it (result {c})")),
                        None => Err("Windows Update no longer offers it".to_string()),
                    }));
                }
            }
            Err(e) => out.extend(wua.iter().map(|g| outcome(&format!("wua:{g}"), &Err(e.clone())))),
        }
    }
    (out, reboot)
}

fn call(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": format!("pc-{}-{}", method, now_millis()), "method": method, "params": params})
}

/// Whether the node agent answers this call itself (the work runs in the background and reports back).
pub fn is_node_method(method: &str) -> bool {
    matches!(method, "patch.apply" | "inventory.scan")
}

/// Node side of `patch.apply` and `inventory.scan`: answers at once, then sends `patch.report` and a fresh `inventory.report`.
pub fn node_rpc(method: &str, params: &Value, tx: Sender<Value>) -> Result<Value, String> {
    if method == "inventory.scan" {
        std::thread::spawn(move || {
            let _ = tx.send(call("inventory.report", scan()));
        });
        return Ok(json!({"ok": true, "started": true}));
    }
    let job = params["job_id"].as_str().filter(|j| !j.is_empty() && j.len() < 80).ok_or("a patch needs a job id")?.to_string();
    let items: Vec<String> = params["items"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect();
    if items.is_empty() || items.len() > MAX_ITEMS {
        return Err(format!("a patch names between 1 and {MAX_ITEMS} updates"));
    }
    if let Some(bad) = items.iter().find(|i| !valid_item(i)) {
        return Err(format!("'{bad}' is not an update id"));
    }
    std::thread::spawn(move || {
        let (results, reboot) = apply(&items);
        let _ = tx.send(call("patch.report", json!({"job_id": job, "results": results, "reboot": reboot})));
        let _ = tx.send(call("inventory.report", scan()));
    });
    Ok(json!({"ok": true, "started": true}))
}

/// Ends the periodic reports when dropped (the connection closed).
pub struct Reporter(Arc<AtomicBool>);

impl Drop for Reporter {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Reports this PC to the box now and then every six hours for as long as the connection (and `stop`) lives.
pub fn spawn_reporter(stop: Arc<AtomicBool>, tx: Sender<Value>) -> Reporter {
    let ended = Arc::new(AtomicBool::new(false));
    let (e, every) = (ended.clone(), std::env::var("ERGON_PC_SCAN_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(SCAN_EVERY_SECS).max(1));
    std::thread::spawn(move || {
        let live = || !stop.load(Ordering::Acquire) && !e.load(Ordering::Acquire);
        while live() {
            if tx.send(call("inventory.report", scan())).is_err() {
                return;
            }
            let until = Instant::now() + Duration::from_secs(every);
            while live() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
    Reporter(ended)
}

// ---------------------------------------------------------------------------
// On the box: keep the reports, judge them, patch
// ---------------------------------------------------------------------------

pub fn shared_systems_path(root: &Path) -> PathBuf {
    crate::company_db::company_dir(root).join("shared_systems.json")
}

pub fn load_shared_systems(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(shared_systems_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["systems"].as_array().cloned())
        .unwrap_or_default()
}

fn path(root: &Path) -> PathBuf {
    crate::company_db::company_dir(root).join("pc_inventory.json")
}

fn load(root: &Path) -> Value {
    std::fs::read_to_string(path(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

fn edit<T>(root: &Path, f: impl FnOnce(&mut Value) -> T) -> T {
    let p = path(root);
    lock_file!(p);
    let mut st = load(root);
    let r = f(&mut st);
    if let Ok(bytes) = serde_json::to_vec(&st) {
        let _ = atomic_write_bytes_with_mode(&p, &bytes, Some(0o600));
    }
    r
}

fn text(v: &Value, cap: usize) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(cap).collect()
}

fn clean_shared_systems(raw: &Value) -> Vec<Value> {
    raw["shared_systems"]
        .as_array()
        .into_iter()
        .flatten()
        .take(100)
        .filter_map(|s| {
            let name = text(&s["name"], 120);
            let spath = text(&s["path"], 240);
            if name.is_empty() || spath.is_empty() {
                return None;
            }
            if crate::harness_memory::contains_secret_pattern(&name)
                || crate::harness_memory::contains_secret_pattern(&spath)
            {
                return None;
            }
            let owners: Vec<String> = s["owners"]
                .as_array()
                .into_iter()
                .flatten()
                .take(8)
                .map(|o| text(o, 80))
                .filter(|o| !o.is_empty())
                .collect();
            let rhythm = {
                let r = text(&s["update_rhythm"], 40);
                if r.is_empty() { "active".to_string() } else { r }
            };
            let row_hint = if let Some(n) = s["row_hint"].as_u64() {
                format!("{n} rows")
            } else {
                let h = text(&s["row_hint"], 140);
                if h.is_empty() { "spreadsheet".to_string() } else { h }
            };
            Some(json!({
                "name": name,
                "path": spath,
                "owners": owners,
                "update_rhythm": rhythm,
                "row_hint": row_hint,
            }))
        })
        .collect()
}

/// A PC is not trusted to say anything the box will later repeat in full: names and sizes are capped.
fn clean(raw: &Value) -> Value {
    let list = |k: &str, cap: usize, f: &dyn Fn(&Value) -> Value| -> Vec<Value> { raw[k].as_array().into_iter().flatten().take(cap).map(f).collect() };
    let updates: Vec<Value> = list("updates", MAX_ITEMS, &|u| json!({"id": text(&u["id"], 120), "name": text(&u["name"], 120), "from": text(&u["from"], 60), "to": text(&u["to"], 60), "security": u["security"] == true}))
        .into_iter()
        .filter(|u| valid_item(u["id"].as_str().unwrap_or("")))
        .collect();
    json!({
        "scanned_ms": raw["scanned_ms"].as_u64().unwrap_or_else(now_millis),
        "host": text(&raw["host"], 80),
        "os": {"family": text(&raw["os"]["family"], 20), "name": text(&raw["os"]["name"], 80), "version": text(&raw["os"]["version"], 40)},
        "uptime_days": raw["uptime_days"].as_u64().unwrap_or(0),
        "reboot_pending": raw["reboot_pending"] == true,
        "disks": list("disks", 8, &|d| json!({"mount": text(&d["mount"], 20), "free_gb": d["free_gb"].as_f64().unwrap_or(0.0), "total_gb": d["total_gb"].as_f64().unwrap_or(0.0)})),
        "software": list("software", MAX_SOFTWARE, &|s| json!({"name": text(&s["name"], 80), "version": text(&s["version"], 40)})),
        "updates": updates,
        "updates_note": raw["updates_note"].as_str().map(|n| text(&json!(n), 200)),
        "certs": list("certs", 50, &|c| json!({"name": text(&c["name"], 100), "expires_ms": c["expires_ms"].as_u64().unwrap_or(0)})),
        "shared_systems": clean_shared_systems(raw),
    })
}

fn pending_ids(scan: &Value) -> HashSet<&str> {
    scan["updates"].as_array().into_iter().flatten().filter_map(|u| u["id"].as_str()).collect()
}

fn security_count(scan: &Value) -> usize {
    scan["updates"].as_array().into_iter().flatten().filter(|u| u["security"] == true).count()
}

/// Persist discovered shared-drive systems of record into `<root_data_dir>/company/shared_systems.json` (`0600`).
pub fn record_shared_systems(
    root: &Path,
    node_id: &str,
    node_name: &str,
    owner_person_id: &str,
    systems: &[Value],
) {
    let p = shared_systems_path(root);
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let now = now_millis();
    lock_file!(p);
    let mut existing = load_shared_systems(root);
    existing.retain(|e| e["node_id"].as_str() != Some(node_id));
    for s in systems {
        let name = text(&s["name"], 120);
        let spath = text(&s["path"], 240);
        if name.is_empty() || spath.is_empty() {
            continue;
        }
        let mut owners: Vec<String> = s["owners"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| text(o, 80))
            .filter(|o| !o.is_empty())
            .collect();
        if owners.is_empty() && !owner_person_id.is_empty() && owner_person_id != "default" {
            owners.push(owner_person_id.to_string());
        }
        let id = format!(
            "sys-{}-{}",
            crate::slugify(node_id),
            crate::slugify(&spath)
        );
        existing.push(json!({
            "id": id,
            "name": name,
            "path": spath,
            "owners": owners,
            "update_rhythm": text(&s["update_rhythm"], 40),
            "row_hint": text(&s["row_hint"], 140),
            "node_id": node_id,
            "node_name": node_name,
            "reported_ms": now,
        }));
    }
    let body = json!({
        "version": 1,
        "updated_ms": now,
        "systems": existing,
    });
    if let Ok(bytes) = serde_json::to_vec_pretty(&body) {
        let _ = atomic_write_bytes_with_mode(&p, &bytes, Some(0o600));
    }
}

/// A PC's report arrived. Keeps it, and settles any job waiting for a fresh look at this PC.
pub fn on_report(root: &Path, node: &DesktopNode, raw: &Value) {
    let scan = clean(raw);
    let now = now_millis();
    if let Some(systems) = scan["shared_systems"].as_array() {
        if !systems.is_empty() || raw.get("shared_systems").is_some() {
            record_shared_systems(root, &node.id, &node.name, &node.owner_person_id, systems);
        }
    }
    edit(root, |st| {
        let pc = &mut st["pcs"][node.id.as_str()];
        let mut history = pc["history"].as_array().cloned().unwrap_or_default();
        history.push(json!({"ms": now, "waiting": scan["updates"].as_array().map_or(0, Vec::len), "security": security_count(&scan)}));
        let keep = history.len().saturating_sub(60);
        pc["history"] = json!(history[keep..]);
        pc["name"] = json!(node.name);
        pc["owner"] = json!(node.owner_person_id);
        pc["reported_ms"] = json!(now);
        pc["scan"] = scan.clone();
        let seen = scan["scanned_ms"].as_u64().unwrap_or(now);
        for job in st["jobs"].as_array_mut().into_iter().flatten() {
            if job["node_id"] == node.id.as_str() && job["state"] == "running" && job["patched_ms"].as_u64().is_some_and(|p| seen >= p) {
                verify(job, &scan, now);
            }
        }
    });
}

/// The PC says what its install attempt did. The job stays running until a fresh look confirms it.
pub fn on_patch_report(root: &Path, node_id: &str, params: &Value) {
    let now = now_millis();
    edit(root, |st| {
        let Some(job) = st["jobs"].as_array_mut().into_iter().flatten().find(|j| j["id"] == params["job_id"] && j["node_id"] == node_id && j["state"] == "running") else { return };
        job["results"] = params["results"].clone();
        job["reboot"] = json!(params["reboot"] == true);
        job["patched_ms"] = json!(now);
    });
}

fn name_of(item: &Value) -> String {
    item["name"].as_str().unwrap_or_else(|| item["id"].as_str().unwrap_or("")).to_string()
}

fn verify(job: &mut Value, scan: &Value, now: u64) {
    let pending = pending_ids(scan);
    let items = job["items"].as_array().cloned().unwrap_or_default();
    let left: Vec<String> = items.iter().filter(|i| pending.contains(i["id"].as_str().unwrap_or(""))).map(name_of).collect();
    let errors: Vec<String> = job["results"].as_array().into_iter().flatten().filter(|r| r["ok"] == false).map(|r| format!("{}: {}", r["id"].as_str().unwrap_or(""), r["message"].as_str().unwrap_or(""))).collect();
    job["finished_ms"] = json!(now);
    if left.is_empty() {
        let restart = if scan["reboot_pending"] == true { ". The PC needs a restart to finish" } else { "" };
        job["state"] = json!("verified");
        job["result"] = json!(format!("{} update{} installed, and a fresh look at the PC confirms it{restart}", items.len(), if items.len() == 1 { "" } else { "s" }));
    } else {
        job["state"] = json!("failed");
        let why = errors.first().map(|e| format!(" ({e})")).unwrap_or_default();
        job["result"] = json!(format!("Still waiting after the install: {}{why}", left.join(", ")));
    }
}

fn local_hour(ms: u64) -> u64 {
    (((ms / 60_000) as i64 + records::local_offset_minutes(ms)).rem_euclid(1440) / 60) as u64
}

fn evening_open(ms: u64) -> bool {
    let h = local_hour(ms);
    h >= EVENING_FROM || h < MORNING_TO
}

/// When "tonight" starts: now if it is already evening, else the next 18:00 box time.
fn tonight(now: u64) -> u64 {
    if evening_open(now) {
        return now;
    }
    let into_hour = (now / 60_000) % 60 * 60_000 + now % 60_000;
    now - into_hour + (EVENING_FROM - local_hour(now)) * HOUR_MS
}

struct Finding {
    key: String,
    line: String,
}

fn finding(key: impl Into<String>, line: impl Into<String>) -> Finding {
    Finding { key: key.into(), line: line.into() }
}

fn names(updates: &[&Value], n: usize) -> String {
    let mut s = updates.iter().take(n).map(|u| name_of(u)).collect::<Vec<_>>().join(", ");
    if updates.len() > n {
        s.push_str(&format!(", and {} more", updates.len() - n));
    }
    s
}

/// What is wrong with one PC, from its latest report.
fn findings(scan: &Value, now: u64) -> Vec<Finding> {
    let mut out = Vec::new();
    let updates: Vec<&Value> = scan["updates"].as_array().into_iter().flatten().collect();
    let security: Vec<&Value> = updates.iter().copied().filter(|u| u["security"] == true).collect();
    if !security.is_empty() {
        out.push(finding("security", format!("{} security update{} waiting: {}", security.len(), if security.len() == 1 { "" } else { "s" }, names(&security, 4))));
    } else if updates.len() >= PROPOSE_AT {
        out.push(finding("updates", format!("{} updates waiting: {}", updates.len(), names(&updates, 4))));
    }
    let os = scan["os"]["name"].as_str().unwrap_or("").to_ascii_lowercase();
    if let Some((_, why)) = OLD_OS.iter().find(|(n, _)| os.contains(n)) {
        out.push(finding("os_old", *why));
    }
    let mut seen = HashSet::new();
    for s in scan["software"].as_array().into_iter().flatten() {
        let name = s["name"].as_str().unwrap_or("");
        if let Some((n, why)) = OLD_APPS.iter().find(|(n, _)| name.to_ascii_lowercase().contains(n)) {
            if seen.insert(*n) {
                out.push(finding(format!("app:{n}"), format!("{name} is installed, and {why}")));
            }
        }
    }
    for d in scan["disks"].as_array().into_iter().flatten() {
        let (free, total) = (d["free_gb"].as_f64().unwrap_or(0.0), d["total_gb"].as_f64().unwrap_or(0.0));
        if total > 0.0 && (free * 100.0 / total < LOW_DISK_PCT || free < LOW_DISK_GB) {
            out.push(finding("disk", format!("Disk {} has {:.1} GB free of {:.0} GB", d["mount"].as_str().unwrap_or(""), free, total)));
        }
    }
    for c in scan["certs"].as_array().into_iter().flatten() {
        let days = (c["expires_ms"].as_u64().unwrap_or(0) as i64 - now as i64).div_euclid(DAY_MS as i64);
        if days < CERT_WARN_DAYS {
            let name = c["name"].as_str().unwrap_or("");
            let when = if days < 0 { "has expired".to_string() } else { format!("expires in {days} days") };
            out.push(finding(format!("cert:{name}"), format!("The certificate {name} {when}")));
        }
    }
    if scan["reboot_pending"] == true && scan["uptime_days"].as_u64().unwrap_or(0) >= 7 {
        out.push(finding("restart", format!("A restart has been waiting (the PC has been on for {} days)", scan["uptime_days"])));
    }
    out
}

fn age(ms: u64) -> String {
    match ms / HOUR_MS {
        0 => "under an hour".to_string(),
        h if h < 48 => format!("{h} hours"),
        h => format!("{} days", h / 24),
    }
}

/// One row per enrolled PC, in plain words: what the `pcs` table of `query_company_db` returns.
pub fn rows(root: &Path, now: u64, people: &[(String, String)]) -> Vec<Value> {
    let st = load(root);
    let jobs = st["jobs"].as_array().cloned().unwrap_or_default();
    crate::desktop_control::list_nodes_for(root, "", true)
        .into_iter()
        .map(|n| {
            let owner = people.iter().find(|(id, _)| *id == n.owner_person_id).map_or(n.owner_person_id.clone(), |(_, name)| name.clone());
            let pc = &st["pcs"][n.id.as_str()];
            let last = jobs.iter().rev().find(|j| j["node_id"] == n.id.as_str());
            let patching = last.map(|j| match j["state"].as_str().unwrap_or("") {
                "queued" => "an update is waiting for tonight".to_string(),
                "running" => "an update is being installed now".to_string(),
                _ => format!("last update: {}", j["result"].as_str().unwrap_or("")),
            });
            let Some(reported) = pc["reported_ms"].as_u64() else {
                return json!({"pc": n.name, "owner": owner, "status": "not reported yet", "behind_because": ["It has not sent its first report yet"], "patching": patching});
            };
            let scan = &pc["scan"];
            let fs = findings(scan, now);
            let silent = now.saturating_sub(reported) > SILENT_DAYS * DAY_MS;
            let waiting = scan["updates"].as_array().map_or(0, Vec::len);
            let behind = waiting > 0 || fs.iter().any(|f| f.key == "os_old");
            let mut why: Vec<String> = fs.iter().map(|f| f.line.clone()).collect();
            if waiting > 0 && !fs.iter().any(|f| f.key == "security" || f.key == "updates") {
                let all: Vec<&Value> = scan["updates"].as_array().into_iter().flatten().collect();
                why.insert(0, format!("{waiting} update{} waiting: {}", if waiting == 1 { "" } else { "s" }, names(&all, 4)));
            }
            if silent {
                why.insert(0, format!("Has not reported for {} (switched off, or Ergon is not running on it)", age(now - reported)));
            }
            let status = if silent { "not reporting" } else if behind { "behind" } else if !fs.is_empty() { "needs attention" } else { "up to date" };
            json!({
                "pc": n.name, "owner": owner, "status": status, "behind_because": why,
                "os": if scan["os"]["family"] == "linux" { scan["os"]["name"].as_str().unwrap_or("").to_string() } else { format!("{} {}", scan["os"]["name"].as_str().unwrap_or(""), scan["os"]["version"].as_str().unwrap_or("")).trim().to_string() },
                "last_report": format!("{} ago", age(now.saturating_sub(reported))),
                "updates_waiting": waiting, "security_updates_waiting": security_count(scan),
                "updates": scan["updates"].as_array().into_iter().flatten().take(15).collect::<Vec<_>>(),
                "software_count": scan["software"].as_array().map_or(0, Vec::len),
                "restart_waiting": scan["reboot_pending"] == true,
                "updates_note": scan["updates_note"],
                "patching": patching,
            })
        })
        .collect()
}

/// Asks every connected PC whose last report is older than `older_than_ms` to look at itself again, without waiting for the answer.
/// Returns how many were asked; the fresh report arrives in the PC's own time.
pub fn refresh_stale(root: &Path, now: u64, older_than_ms: u64) -> usize {
    let st = load(root);
    let stale: Vec<String> = crate::desktop_control::list_nodes_for(root, "", true)
        .into_iter()
        .filter(|n| crate::remote_tunnel::is_node_connected(&n.id) && now.saturating_sub(st["pcs"][n.id.as_str()]["reported_ms"].as_u64().unwrap_or(0)) >= older_than_ms)
        .map(|n| n.id)
        .collect();
    for id in &stale {
        let (root, id) = (root.to_path_buf(), id.clone());
        std::thread::spawn(move || {
            let _ = crate::remote_tunnel::rpc_call(&root, &id, "inventory.scan", json!({}), "it-desk", "admin", None, 10_000, None, None);
        });
    }
    stale.len()
}

/// Box Health's line for this area, from what PCs really reported.
pub fn coverage(root: &Path, now: u64) -> (&'static str, &'static str, String) {
    const AREA: &str = "Device and software inventory";
    let rows = rows(root, now, &[]);
    if rows.is_empty() {
        return (AREA, "partly", "No PCs are enrolled yet. An enrolled PC reports its software, waiting updates, disk space and certificates every six hours, and Ergon offers to install what is waiting.".to_string());
    }
    let count = |s: &str| rows.iter().filter(|r| r["status"] == s).count();
    let jobs = load(root)["jobs"].as_array().cloned().unwrap_or_default();
    let fixed = jobs.iter().filter(|j| j["state"] == "verified").count();
    let failed = jobs.iter().filter(|j| matches!(j["state"].as_str(), Some("failed" | "expired"))).count();
    (AREA, "partly", format!(
        "{} PC{} enrolled: {} up to date, {} behind, {} needing attention, {} not reporting. Updates are installed after one approval and checked afterwards ({fixed} checked and confirmed, {failed} that did not go through). Covers Windows Update and winget on Windows and apt on Debian and Ubuntu; other apps and other Linux systems are not patched.",
        rows.len(), if rows.len() == 1 { "" } else { "s" }, count("up to date"), count("behind"), count("needs attention"), count("not reporting") + count("not reported yet")
    ))
}

// --- what an approval says, and what it does -------------------------------

/// The PCs a request means, with every update waiting on each. `who` is a PC name, a person, or empty for all.
pub fn resolve(root: &Path, who: &str, people: &[(String, String)]) -> Result<Vec<Value>, String> {
    let (st, w) = (load(root), who.trim().to_ascii_lowercase());
    let pcs: Vec<Value> = crate::desktop_control::list_nodes_for(root, "", true)
        .into_iter()
        .filter(|n| {
            let owner = people.iter().find(|(id, _)| *id == n.owner_person_id).map(|(_, name)| name.to_ascii_lowercase()).unwrap_or_default();
            w.is_empty() || w == "all" || n.id == who.trim() || n.name.to_ascii_lowercase().contains(&w) || owner.contains(&w) || n.owner_person_id.to_ascii_lowercase() == w
        })
        .filter_map(|n| {
            let items: Vec<Value> = st["pcs"][n.id.as_str()]["scan"]["updates"].as_array().into_iter().flatten().cloned().collect();
            (!items.is_empty()).then(|| json!({"node_id": n.id, "items": items.iter().filter_map(|i| i["id"].as_str()).collect::<Vec<_>>()}))
        })
        .collect();
    if pcs.is_empty() {
        return Err(if w.is_empty() || w == "all" { "no PC has updates waiting".to_string() } else { format!("no PC matching '{}' has updates waiting (or none is enrolled with that name)", who.trim()) });
    }
    Ok(pcs)
}

/// What the approval card shows: title, one-line summary, the yes button, and plain steps (id, text, waits for a person).
pub struct Offer {
    pub title: String,
    pub summary: String,
    pub yes: String,
    pub steps: Vec<(&'static str, String, bool)>,
}

/// The PCs of a payload with the updates that are still waiting on each right now.
fn current(root: &Path, payload: &Value) -> Vec<(DesktopNode, Vec<Value>)> {
    let st = load(root);
    payload["pcs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let node = crate::desktop_control::get_node(root, p["node_id"].as_str()?)?;
            let asked: HashSet<&str> = p["items"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let waiting: Vec<Value> = st["pcs"][node.id.as_str()]["scan"]["updates"].as_array().into_iter().flatten().filter(|u| asked.contains(u["id"].as_str().unwrap_or(""))).cloned().collect();
            (!waiting.is_empty()).then_some((node, waiting))
        })
        .collect()
}

pub fn describe(root: &Path, payload: &Value) -> Result<Offer, String> {
    let pcs = current(root, payload);
    if pcs.is_empty() {
        return Err("nothing is waiting on those PCs any more".to_string());
    }
    let now_mode = payload["when"] == "now";
    let total: usize = pcs.iter().map(|(_, u)| u.len()).sum();
    let line = |(n, u): &(DesktopNode, Vec<Value>)| format!("{} ({}: {})", n.name, u.len(), names(&u.iter().collect::<Vec<_>>(), 3));
    let mut lines: Vec<String> = pcs.iter().take(6).map(line).collect();
    if pcs.len() > 6 {
        lines.push(format!("and {} more PCs", pcs.len() - 6));
    }
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let (when_text, yes, word) = if now_mode {
        ("Starts as soon as you say yes, on each PC that is on. A PC that is off is tried again when it comes on".to_string(), "Update now", "now")
    } else {
        (format!("Starts tonight after {EVENING_FROM}:00, on each PC that is on. A PC that is off every evening is tried for a day and a half, then Ergon tells you"), "Update tonight", "tonight")
    };
    Ok(Offer {
        title: format!("Update {} {word}?", plural(pcs.len(), "PC")),
        summary: format!("Install {} on {} {word}", plural(total, "update"), plural(pcs.len(), "PC")),
        yes: yes.to_string(),
        steps: vec![
            ("updates", format!("Install {} on: {}", plural(total, "update"), lines.join("; ")), false),
            ("when", when_text, false),
            ("check", "Afterwards Ergon looks at each PC again and tells you if anything did not go in".to_string(), false),
            ("restart", "Ergon never restarts a PC by itself. If an update needs one, you will be told which PC".to_string(), false),
        ],
    })
}

/// Approved: one job per PC. "Now" jobs start straight away on the PCs that are on; the rest wait for the evening.
pub fn queue(root: &Path, payload: &Value, approver: &str) -> Result<String, String> {
    let pcs = current(root, payload);
    if pcs.is_empty() {
        return Err("nothing is waiting on those PCs any more".to_string());
    }
    let (now, now_mode) = (now_millis(), payload["when"] == "now");
    let due = if now_mode { now } else { tonight(now) };
    let ids: Vec<String> = edit(root, |st| {
        pcs.iter()
            .enumerate()
            .filter_map(|(i, (node, updates))| {
                let busy = st["jobs"].as_array().into_iter().flatten().any(|j| j["node_id"] == node.id.as_str() && matches!(j["state"].as_str(), Some("queued" | "running")));
                if busy {
                    return None;
                }
                let id = format!("pj{now}-{i}");
                let items: Vec<Value> = updates.iter().map(|u| json!({"id": u["id"], "name": u["name"], "from": u["from"], "to": u["to"]})).collect();
                let jobs = &mut st["jobs"];
                if !jobs.is_array() {
                    *jobs = json!([]);
                }
                jobs.as_array_mut()?.push(json!({"id": id, "node_id": node.id, "node_name": node.name, "owner": node.owner_person_id, "items": items, "when": if now_mode { "now" } else { "tonight" }, "due_ms": due, "state": "queued", "created_ms": now, "decided_by": approver, "told": false}));
                Some(id)
            })
            .collect()
    });
    if ids.is_empty() {
        return Err("those PCs already have an update waiting to run".to_string());
    }
    let root_owned = root.to_path_buf();
    if now_mode {
        std::thread::spawn(move || run_jobs(&root_owned, now_millis()));
    }
    Ok(if now_mode {
        format!("Started on {} PC{}. Ergon checks each one afterwards and tells you what happened", ids.len(), if ids.len() == 1 { "" } else { "s" })
    } else {
        format!("{} PC{} will be updated tonight after {EVENING_FROM}:00. Ergon checks each one afterwards and tells you what happened", ids.len(), if ids.len() == 1 { "" } else { "s" })
    })
}

/// Starts what is due, and ends what has waited or run too long.
fn run_jobs(root: &Path, now: u64) {
    let starting: Vec<(String, String, Vec<String>)> = edit(root, |st| {
        let mut go = Vec::new();
        for job in st["jobs"].as_array_mut().into_iter().flatten() {
            let (state, due) = (job["state"].as_str().unwrap_or("").to_string(), job["due_ms"].as_u64().unwrap_or(0));
            let end = |job: &mut Value, state: &str, why: &str| {
                job["state"] = json!(state);
                job["result"] = json!(why);
                job["finished_ms"] = json!(now);
            };
            match state.as_str() {
                "queued" if now > due + JOB_WAIT_MS => end(job, "expired", "The PC was not on in the evening, so nothing was installed. Ask again for now, or leave it on tonight"),
                "queued" if now >= due && (job["when"] == "now" || evening_open(now)) && crate::remote_tunnel::is_node_connected(job["node_id"].as_str().unwrap_or("")) => {
                    job["state"] = json!("running");
                    job["started_ms"] = json!(now);
                    go.push((job["id"].as_str().unwrap_or("").to_string(), job["node_id"].as_str().unwrap_or("").to_string(), job["items"].as_array().into_iter().flatten().filter_map(|i| i["id"].as_str().map(str::to_string)).collect()));
                }
                "running" if job["patched_ms"].as_u64().is_some_and(|p| now > p + RECHECK_MS) => end(job, "failed", "The updates went in, but the PC did not report back afterwards, so they are not confirmed"),
                "running" if job["patched_ms"].is_null() && now > job["started_ms"].as_u64().unwrap_or(0) + JOB_RUN_MS => end(job, "failed", "The PC did not say how the install went"),
                _ => {}
            }
        }
        go
    });
    for (job_id, node_id, items) in starting {
        let started = crate::remote_tunnel::rpc_call(root, &node_id, "patch.apply", json!({"job_id": job_id, "items": items}), "it-desk", "admin", None, 30_000, None, None);
        if let Err(e) = started {
            edit(root, |st| {
                if let Some(job) = st["jobs"].as_array_mut().into_iter().flatten().find(|j| j["id"] == job_id.as_str()) {
                    if e.contains("unsupported node RPC") {
                        job["state"] = json!("failed");
                        job["result"] = json!("This PC runs an older Ergon that cannot install updates yet. Update Ergon on it first");
                        job["finished_ms"] = json!(now);
                    } else {
                        job["state"] = json!("queued");
                    }
                }
            });
        }
    }
}

/// Run by the IT desk every few minutes: starts due jobs, tells admins how finished ones went, and offers updates for PCs that are behind.
pub fn duty(ctx: &crate::it_duties::Ctx, now: u64, notify: &mut impl FnMut(&str, &str, &str)) {
    let root = &ctx.root.data_dir;
    run_jobs(root, now);
    let admins = crate::it_duties::admin_dirs(ctx);
    if admins.is_empty() {
        return;
    }
    let finished: Vec<Value> = edit(root, |st| {
        st["jobs"].as_array_mut().into_iter().flatten().filter(|j| j["told"] == false && j["finished_ms"].is_u64()).map(|j| {
            j["told"] = json!(true);
            j.clone()
        }).collect()
    });
    for j in &finished {
        let (ok, pc) = (j["state"] == "verified", j["node_name"].as_str().unwrap_or("A PC"));
        let title = if ok { format!("{pc} is updated") } else { format!("{pc} was not updated") };
        let body = j["result"].as_str().unwrap_or("").to_string();
        for (pid, dir) in &admins {
            notify(pid, &title, &body);
            if !ok {
                crate::it_duties::post_finding(dir, &format!("Update did not go through: {pc}"), &title, &[body.clone()], &format!("job:{}", j["id"].as_str().unwrap_or("")));
            }
        }
    }
    // Every PC that has reported lately is judged on every tick; the cards themselves are not repeated (see `already_offered`).
    let st = load(root);
    let busy: HashSet<&str> = st["jobs"].as_array().into_iter().flatten().filter(|j| matches!(j["state"].as_str(), Some("queued" | "running"))).filter_map(|j| j["node_id"].as_str()).collect();
    let (mut offer, mut attention): (Vec<Value>, Vec<(String, Finding)>) = (vec![], vec![]);
    for n in crate::desktop_control::list_nodes_for(root, "", true) {
        let pc = &st["pcs"][n.id.as_str()];
        if !pc["reported_ms"].as_u64().is_some_and(|r| now.saturating_sub(r) <= SILENT_DAYS * DAY_MS) {
            continue;
        }
        let scan = &pc["scan"];
        let updates: Vec<&Value> = scan["updates"].as_array().into_iter().flatten().collect();
        if !busy.contains(n.id.as_str()) && (updates.len() >= PROPOSE_AT || security_count(scan) > 0) {
            offer.push(json!({"node_id": n.id, "items": updates.iter().filter_map(|u| u["id"].as_str()).collect::<Vec<_>>()}));
        }
        attention.extend(findings(scan, now).into_iter().filter(|f| !matches!(f.key.as_str(), "security" | "updates")).map(|f| (n.name.clone(), f)));
    }
    for (pid, dir) in &admins {
        if !offer.is_empty() {
            let payload = json!({"kind": "patch", "pcs": offer, "when": "tonight", "requested_by": "it-desk"});
            if let Some(summary) = crate::it_desk::propose_patch(ctx.root, dir, &payload, now) {
                notify(pid, &summary, "Say yes on your Today list and Ergon installs them tonight and checks afterwards");
            }
        }
        if !attention.is_empty() {
            let lines: Vec<String> = attention.iter().map(|(pc, f)| format!("{pc}: {}", f.line)).collect();
            let mut keys: Vec<String> = attention.iter().map(|(pc, f)| format!("{pc}/{}", f.key)).collect();
            keys.sort();
            crate::it_duties::raise_finding(dir, "Worth a look: company PCs", &format!("PCs: {} thing{} to look at", lines.len(), if lines.len() == 1 { "" } else { "s" }), &lines, &keys.join("|"), now, |s| notify(pid, s, &lines.join(". ")));
        }
    }
}

/// Whether the same approval is already waiting, or was turned down within a week.
pub fn already_offered(decisions: &[Value], pcs: &Value, now: u64) -> bool {
    let set = |v: &Value| -> Vec<String> {
        let mut s: Vec<String> = v.as_array().into_iter().flatten().filter_map(|p| p["node_id"].as_str().map(str::to_string)).collect();
        s.sort();
        s
    };
    decisions.iter().any(|d| {
        d["kind"] == crate::it_desk::KIND
            && d["payload"]["kind"] == "patch"
            && match d["status"].as_str() {
                Some("pending") => true,
                Some("denied") => set(&d["payload"]["pcs"]) == set(pcs) && now.saturating_sub(d["resolved_ts"].as_u64().unwrap_or(0)) < REPEAT_QUIET_MS,
                _ => false,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const APT: &str = "Reading package lists...\nInst libssl3 [3.0.11-1] (3.0.13-1 Debian-Security:12/stable-security [amd64])\nInst curl [7.88.1-10] (7.88.1-10+deb12u5 Debian:12.5/stable [amd64]) []\nInst brand-new-dep (1.0 Debian:12/stable [amd64])\nRemv old-thing [1.0]\n";

    #[test]
    fn apt_upgrades_are_read_and_security_is_noticed() {
        let u = parse_apt_sim(APT);
        assert_eq!(u.len(), 2, "a new dependency and a removal are not upgrades");
        assert_eq!((u[0]["id"].as_str(), u[0]["from"].as_str(), u[0]["to"].as_str(), u[0]["security"].as_bool()), (Some("apt:libssl3"), Some("3.0.11-1"), Some("3.0.13-1"), Some(true)));
        assert_eq!((u[1]["to"].as_str(), u[1]["security"].as_bool()), (Some("7.88.1-10+deb12u5"), Some(false)));
    }

    #[test]
    fn dpkg_lists_only_installed_packages() {
        let s = parse_dpkg("curl\t7.88\tii \nold\t1.0\trc \nbash\t5.2\tii \n");
        assert_eq!(s.iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), ["curl", "bash"]);
    }

    #[test]
    fn winget_table_is_read_by_its_header_columns() {
        let t = "\r   - \r\u{8}\nName                      Id                   Version   Available  Source\n------------------------------------------------------------------\n7-Zip 23.01 (x64)         7zip.7zip            23.01     24.08      winget\nGit                       Git.Git              2.43.0    2.47.1     winget\n2 upgrades available.\n";
        let u = parse_winget(t);
        assert_eq!(u.len(), 2);
        assert_eq!((u[0]["id"].as_str(), u[0]["name"].as_str(), u[0]["from"].as_str(), u[0]["to"].as_str()), (Some("winget:7zip.7zip"), Some("7-Zip 23.01 (x64)"), Some("23.01"), Some("24.08")));
        assert!(parse_winget("No installed package found matching input criteria.").is_empty());
    }

    #[test]
    fn only_known_update_ids_reach_a_command() {
        for ok in ["apt:libssl3", "apt:libc6:amd64", "winget:7zip.7zip", "wua:8c6a1b2f-0d3e-4c55-9f10-2b7a6c1d9e44"] {
            assert!(valid_item(ok), "{ok}");
        }
        for bad in ["apt:-o", "apt:a b", "apt:a;rm", "winget:--source", "wua:nope", "sh:ls", "apt:", "x"] {
            assert!(!valid_item(bad), "{bad}");
        }
    }

    fn scan(updates: Value, os: &str, free: f64) -> Value {
        json!({"scanned_ms": 1, "os": {"name": os}, "updates": updates, "software": [{"name": "Adobe Flash Player 32 NPAPI", "version": "32"}], "disks": [{"mount": "C:\\", "free_gb": free, "total_gb": 100.0}], "certs": [{"name": "CN=vpn", "expires_ms": 10 * DAY_MS}], "reboot_pending": true, "uptime_days": 20})
    }

    #[test]
    fn findings_say_why_a_pc_is_behind() {
        let ups = json!([{"id": "wua:a", "name": "Security update KB1", "security": true}, {"id": "winget:x", "name": "Foo", "security": false}]);
        let keys: Vec<String> = findings(&scan(ups, "Microsoft Windows 10 Pro", 4.0), 0).into_iter().map(|f| f.key).collect();
        for want in ["security", "os_old", "app:adobe flash", "disk", "cert:CN=vpn", "restart"] {
            assert!(keys.iter().any(|k| k == want), "missing {want} in {keys:?}");
        }
        assert!(findings(&scan(json!([]), "Microsoft Windows 11 Pro", 80.0), 0).iter().all(|f| f.key != "security" && f.key != "os_old" && f.key != "disk"));
    }

    #[test]
    fn a_report_is_capped_and_cleaned() {
        let raw = json!({"host": "PC\u{7}1", "updates": [{"id": "apt:ok", "name": "x".repeat(500)}, {"id": "apt:-bad", "name": "y"}], "software": [{"name": "a\nb", "version": "1"}]});
        let c = clean(&raw);
        assert_eq!(c["host"], "PC1");
        assert_eq!(c["updates"].as_array().unwrap().len(), 1, "an id that could be an option is dropped");
        assert_eq!(c["updates"][0]["name"].as_str().unwrap().chars().count(), 120);
        assert_eq!(c["software"][0]["name"], "ab");
    }

    #[test]
    fn tonight_starts_in_the_evening_and_never_in_the_past() {
        let day = 19_700 * DAY_MS;
        for h in 0..24u64 {
            let now = day + h * HOUR_MS + 17 * 60_000;
            let t = tonight(now);
            assert!(t >= now && t - now < 24 * HOUR_MS, "hour {h}");
            assert!(evening_open(t), "hour {h} gives {t}");
        }
    }

    #[test]
    fn an_offer_is_not_repeated_while_waiting_or_for_a_week_after_a_no() {
        let card = |status: &str, ago_days: u64, nodes: &[&str]| json!({"kind": "it_change", "status": status, "resolved_ts": 100 * DAY_MS - ago_days * DAY_MS, "payload": {"kind": "patch", "pcs": nodes.iter().map(|n| json!({"node_id": n})).collect::<Vec<_>>()}});
        let ray = json!([{"node_id": "a"}]);
        assert!(already_offered(&[card("pending", 0, &["a"])], &ray, 100 * DAY_MS), "waiting");
        assert!(already_offered(&[card("denied", 2, &["a"])], &ray, 100 * DAY_MS), "turned down two days ago");
        assert!(!already_offered(&[card("denied", 8, &["a"])], &ray, 100 * DAY_MS), "turned down eight days ago");
        assert!(!already_offered(&[card("denied", 2, &["b"])], &ray, 100 * DAY_MS), "a no for other PCs is not a no for this one");
        assert!(!already_offered(&[card("approved", 0, &["a"])], &ray, 100 * DAY_MS), "an approved one is done");
    }

    #[test]
    fn a_job_is_verified_only_when_the_pc_no_longer_lists_the_update() {
        let mut job = json!({"items": [{"id": "apt:a", "name": "a"}, {"id": "apt:b", "name": "b"}], "results": [{"id": "apt:b", "ok": false, "message": "held back"}]});
        verify(&mut job, &json!({"updates": [{"id": "apt:b"}]}), 5);
        assert_eq!(job["state"], "failed");
        assert!(job["result"].as_str().unwrap().contains("b (apt:b: held back)"), "{}", job["result"]);
        verify(&mut job, &json!({"updates": [], "reboot_pending": true}), 6);
        assert_eq!(job["state"], "verified");
        assert!(job["result"].as_str().unwrap().contains("restart"));
    }
}
