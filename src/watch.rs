//! Box watch: a short list of honest checks on the machine Ergon runs on.
//! Each check is green (`ok`), amber (`warn`), red (`bad`) or `na` (Ergon cannot see it).
//! Nothing here sends mail or reaches out: it reads local files and counters, and
//! tells the admins through their own notification feed.

use crate::{backup, proactive_offers, records, tripwire};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const DAY_MS: u64 = 86_400_000;
/// How often the newest backup is drilled (restored in part), and how many files besides the biggest.
const DRILL_EVERY_MS: u64 = 7 * DAY_MS;
const DRILL_SAMPLE: usize = 49;
/// Bumped when the drill proves more than before; a green answer from an older drill is not trusted.
const DRILL_V: u64 = 2;

pub struct Inputs {
    pub data_dir: PathBuf,
    pub update: Value,
    /// Failed sign-ins in the last hour, and sign-ins refused by the throttle in the last day.
    pub failed_hour: usize,
    pub throttled_day: usize,
    pub cert: Option<PathBuf>,
    /// One entry per account with its own model key: name and the last test result, if any.
    pub keys: Vec<(String, Value)>,
    pub uptime_secs: u64,
    /// Where Ergon sends the company's AI work.
    pub model_base_url: String,
}

fn check(id: &str, title: &str, status: &str, big: &str, detail: impl Into<String>) -> Value {
    json!({"id": id, "title": title, "status": status, "big": big, "detail": detail.into()})
}

fn ago(ms: u64) -> String {
    let h = ms / 3_600_000;
    if h < 1 { "under 1h".into() } else if h < 48 { format!("{h}h") } else { format!("{}d", h / 24) }
}

fn level(v: f64, warn_below: f64, bad_below: f64) -> &'static str {
    if v < bad_below { "bad" } else if v < warn_below { "warn" } else { "ok" }
}

fn newest_backup(data_dir: &Path) -> Option<PathBuf> {
    let dir = backup::load_backup_config(data_dir).effective_local_dir(data_dir);
    backup::list_backups(&dir).first().map(|b| dir.join(&b.name))
}

fn backup_check(data_dir: &Path, now: u64) -> Value {
    let st = backup::load_backup_state(data_dir);
    if let Some(e) = &st.last_error {
        return check("backup", "Backups", "bad", "Failed", format!("The last backup failed: {e}"));
    }
    let Some(last) = st.last_run_ms else {
        return check("backup", "Backups", "bad", "Never", "No backup has been taken yet.");
    };
    let age = now.saturating_sub(last);
    let s = if age < 26 * 3_600_000 { "ok" } else if age < 3 * DAY_MS { "warn" } else { "bad" };
    check("backup", "Backups", s, &format!("{} ago", ago(age)).replace("under 1h ago", "Just now"), &format!("The last backup finished {} ago.", ago(age)))
}

fn restore_cache(data_dir: &Path) -> PathBuf {
    data_dir.join("watch_restore.json")
}

/// The weekly restore drill: reads back every file in the newest backup, runs the real restore on a sample
/// of them (the biggest, plus 49 picked at random) into a scratch folder inside the data folder, as the user
/// Ergon runs as, matches each against the backup's record, then throws the folder away. The sample never
/// takes more than a quarter of the free disk, so the drill costs the same on a small box as on a big one.
/// A failed drill runs again the next day, or at once on a newer backup. The answer is kept for the screen.
pub fn run_restore_test(data_dir: &Path, now: u64) {
    let Some(zip) = newest_backup(data_dir) else { return };
    let name = zip.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let prior: Value = std::fs::read(restore_cache(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let age = now.saturating_sub(prior["ms"].as_u64().unwrap_or(0));
    let kept_red = prior["ok"] == false && age < DAY_MS && (prior["name"] == name || prior["asked"] == true);
    if (prior["ok"] == true && prior["v"] == DRILL_V && age < DRILL_EVERY_MS) || kept_red {
        return;
    }
    let drilling = crate::tools::path_lock(&data_dir.join("watch-restore.lock"));
    let _one_at_a_time = match drilling.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(_) => return,
    };
    let scratch = data_dir.join(format!("watch-restore-{now}"));
    let budget = disk_free(data_dir).map_or(1 << 30, |(free, _)| free / 4);
    let res = backup::drill_restore(&zip, &scratch, DRILL_SAMPLE, now, budget);
    let _ = std::fs::remove_dir_all(&scratch);
    let out = match &res {
        Ok(r) => json!({"name": name, "ms": now, "ok": true, "v": DRILL_V, "files": r.restored_files, "of_files": r.archive_files, "bytes": r.restored_bytes}),
        Err(e) => json!({"name": name, "ms": now, "ok": false, "v": DRILL_V, "error": e}),
    };
    let _ = std::fs::write(restore_cache(data_dir), out.to_string());
}

/// A restore someone asked for has just worked or failed: Box Health shows that at once, red until the
/// next restore works or a day passes and the drill runs again. Takes the restore's file count on success.
pub fn note_restore(data_dir: &Path, name: &str, outcome: Result<(usize, u64), &str>) {
    let rec = match outcome {
        Ok((files, bytes)) => json!({"name": name, "ms": now(), "v": DRILL_V, "asked": true, "ok": true, "files": files, "of_files": files, "bytes": bytes}),
        Err(e) => json!({"name": name, "ms": now(), "v": DRILL_V, "asked": true, "ok": false, "error": e}),
    };
    let _ = std::fs::write(restore_cache(data_dir), rec.to_string());
}

fn size(b: u64) -> String {
    if b >= 1_000_000_000 { format!("{:.1} GB", gb(b)) } else if b >= 1_000_000 { format!("{} MB", b / 1_000_000) } else { "under 1 MB".into() }
}

/// Why a restore failed, in words an administrator can act on. The reason as Ergon saw it stays in the record and the log.
pub(crate) fn plain_restore_failure(error: &str) -> String {
    let e = error.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    let kept = if has(&["untouched", "staging", "staged", "cannot read backup archive"]) { " Nothing was changed." } else { "" };
    if has(&["permission denied", "os error 13"]) {
        format!("Ergon is not allowed to write in its own data folder, so it cannot put a backup back.{kept} Whoever looks after this server needs to give Ergon's user write access to that folder.")
    } else if has(&["no space left", "os error 28", "disk full"]) {
        format!("The disk is too full to put the backup back (a restore needs room for a second copy).{kept} Free some space and ask again.")
    } else if has(&["failed verification", "mismatch", "sha-256", "corrupt", "not a valid"]) {
        format!("That backup file is damaged, so it cannot be restored.{kept} Take a new backup and restore from that one, or pick an older one.")
    } else if has(&["not found", "does not exist"]) {
        "That backup is not on this server any more.".to_string()
    } else {
        format!("The restore did not finish.{kept} Reason: {error}")
    }
}

fn restore_check(data_dir: &Path, now: u64) -> Value {
    let r: Value = std::fs::read(restore_cache(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let Some(ms) = r["ms"].as_u64() else {
        return check("restore", "Restore test", "warn", "Not yet", "No backup has been test-restored yet. The weekly restore drill runs on its own once a backup exists.");
    };
    if r["ok"] != true {
        let who = if r["asked"] == true { "The last restore that was asked for failed." } else { "The newest backup would not restore." };
        return check("restore", "Restore test", "bad", "Failed", format!("{who} {}", plain_restore_failure(r["error"].as_str().unwrap_or("unknown error"))));
    }
    if r["v"] != DRILL_V {
        return check("restore", "Restore test", "warn", "Not yet", "The last restore test is from an older version of Ergon and did not run a real restore. The new one runs within minutes.");
    }
    let s = if now.saturating_sub(ms) < 9 * DAY_MS { "ok" } else { "warn" };
    let (n, of) = (r["files"].as_u64().unwrap_or(0), r["of_files"].as_u64().unwrap_or(0));
    let detail = if r["asked"] == true {
        format!("A restore that was asked for put back all {n} files ({}) and every one matched.", size(r["bytes"].as_u64().unwrap_or(0)))
    } else {
        format!("Weekly drill: {n} of {of} files ({}) from the newest backup went through the real restore, as the user Ergon runs as, into a scratch folder and every one matched. Every file in that backup was also read back and checked. The folder was then deleted.", size(r["bytes"].as_u64().unwrap_or(0)))
    };
    check("restore", "Restore test", s, &format!("{} ago", ago(now.saturating_sub(ms))).replace("under 1h ago", "Just now"), detail)
}

#[cfg(unix)]
pub(crate) fn disk_free(path: &Path) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(path.to_str()?).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0).then(|| (s.f_bavail as u64 * s.f_frsize as u64, s.f_blocks as u64 * s.f_frsize as u64))
}
#[cfg(windows)]
pub(crate) fn disk_free(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, caller_free: *mut u64, total: *mut u64, any_free: *mut u64) -> i32;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut free, mut total, mut any) = (0u64, 0u64, 0u64);
    (unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut any) } != 0).then_some((free, total))
}
#[cfg(not(any(unix, windows)))]
pub(crate) fn disk_free(_: &Path) -> Option<(u64, u64)> {
    None
}

fn gb(b: u64) -> f64 {
    b as f64 / 1e9
}

fn disk_check(data_dir: &Path) -> Value {
    let Some((free, total)) = disk_free(data_dir).filter(|t| t.1 > 0) else {
        return check("disk", "Disk space", "na", "Not covered", "Ergon cannot read free disk space on this system yet.");
    };
    let pct = free as f64 * 100.0 / total as f64;
    let s = if gb(free) < 1.0 { "bad" } else { level(pct, 15.0, 5.0) };
    check("disk", "Disk space", s, &format!("{pct:.0}% free"), format!("{:.1} GB free of {:.1} GB, where Ergon keeps its data.", gb(free), gb(total)))
}

fn num(path: &str, key: &str) -> Option<u64> {
    let t = std::fs::read_to_string(path).ok()?;
    let line = if key.is_empty() { t.trim().to_string() } else { t.lines().find(|l| l.starts_with(key))?.to_string() };
    line.split_whitespace().find_map(|w| w.parse().ok())
}

/// (available, total) bytes of the machine's physical memory.
#[cfg(windows)]
fn memory() -> Option<(u64, u64)> {
    #[repr(C)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total: u64,
        avail: u64,
        rest: [u64; 5],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    }
    let mut m = MemoryStatus { length: std::mem::size_of::<MemoryStatus>() as u32, load: 0, total: 0, avail: 0, rest: [0; 5] };
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some((m.avail, m.total))
}

/// (available, total) bytes: the container's limit when it has one, else the machine's.
#[cfg(not(windows))]
fn memory() -> Option<(u64, u64)> {
    if let (Some(max), Some(cur)) = (num("/sys/fs/cgroup/memory.max", ""), num("/sys/fs/cgroup/memory.current", "")) {
        return Some((max.saturating_sub(cur), max));
    }
    Some((num("/proc/meminfo", "MemAvailable")? * 1024, num("/proc/meminfo", "MemTotal")? * 1024))
}

fn memory_check() -> Value {
    let Some((avail, total)) = memory().filter(|t| t.1 > 0) else {
        return check("memory", "Memory", "na", "Not covered", "Ergon cannot read free memory on this system yet.");
    };
    let pct = avail as f64 * 100.0 / total as f64;
    check("memory", "Memory", level(pct, 15.0, 7.0), &format!("{pct:.0}% free"), format!("{:.1} GB available of {:.1} GB.", gb(avail), gb(total)))
}

/// How the shared line for AI calls is doing: amber only while the AI service is telling Ergon to slow down.
fn ai_line_check() -> Value {
    let Some((running, waiting, limit, paused, slowed)) = crate::model_gate::busiest() else {
        return check("ai_line", "AI line", "ok", "Quiet", "No AI calls yet since Ergon started.");
    };
    let detail = format!("{running} answering, {waiting} waiting, room for {limit}. The AI service asked Ergon to slow down {slowed} time(s) since start.");
    if paused > 0 {
        return check("ai_line", "AI line", "warn", "Slowed down", format!("The AI service is limiting requests, so work is paced for {paused}s. Nothing is lost; tasks wait their turn. {detail}"));
    }
    check("ai_line", "AI line", "ok", &format!("{waiting} waiting"), detail)
}

/// How the AI's replies went in the last day: amber when one in ten had trouble, red at three in ten.
fn model_check([fine, unreadable, failed]: [u32; 3]) -> Value {
    let total = fine + unreadable + failed;
    if total < 20 {
        return check("model", "AI replies", "ok", "Quiet", format!("{total} AI replies in the last 24 hours, too few to judge."));
    }
    let pct = (unreadable + failed) * 100 / total;
    let s = if pct >= 30 { "bad" } else if pct >= 10 { "warn" } else { "ok" };
    let hint = if s == "ok" { "" } else { " Check the model and its key on the AI Keys page." };
    check("model", "AI replies", s, &format!("{pct}% trouble"), format!("Of {total} AI replies in the last 24 hours, {unreadable} came back unreadable and were asked again, and {failed} failed.{hint}"))
}

fn update_check(u: &Value) -> Value {
    let cur = u["current"].as_str().unwrap_or("?");
    if let Some(v) = u["undone"].as_str() {
        return check("update", "Updates", "warn", "Rolled back", format!("Version {v} failed to start and was swapped back. Running {cur}."));
    }
    if u["dev_build"] == true {
        return check("update", "Updates", "na", "Dev build", "This is a development build, so updates are not applied.");
    }
    if u["error"].as_str().is_some() {
        return check("update", "Updates", "warn", "Check failed", "Ergon could not look for updates just now. It tries again on its own.");
    }
    if let Some(v) = u["staged"].as_str() {
        return check("update", "Updates", "warn", "Restart needed", format!("Version {v} is installed and starts on the next restart. Running {cur}."));
    }
    if let Some(line) = u["held"]["line"].as_str() {
        return check("update", "Updates", "warn", "Held back", format!("{line} Running {cur}."));
    }
    if let Some(c) = u["checking"].as_object() {
        return check("update", "Updates", "ok", "Trying a new version", format!("Trying version {} on {} of your recent tasks. Running {cur}.", u["latest"].as_str().unwrap_or("?"), c["of"]));
    }
    if u["ai_check"]["passed"] == false {
        let on = u["ai_check"]["at"].as_str().and_then(|a| a.get(..10)).unwrap_or("?");
        let wait = if u["available"] == true { " Hold off on updating until a newer version passes." } else { "" };
        return check("update", "Updates", "warn", "AI check red", format!("Ergon's own AI check failed on {on}, so its newest changes are not proven yet.{wait} Running {cur}."));
    }
    if u["available"] == true {
        return check("update", "Updates", "warn", "Available", format!("Version {} is out. Running {cur}.", u["latest"].as_str().unwrap_or("?")));
    }
    check("update", "Updates", "ok", &format!("v{cur}"), "Running the newest version.")
}

fn signin_check(failed: usize, throttled: usize) -> Value {
    let s = if failed >= 100 { "bad" } else if failed >= 20 || throttled > 0 { "warn" } else { "ok" };
    check("signins", "Sign-ins", s, &failed.to_string(), format!("Failed sign-ins in the last hour. The throttle turned away {throttled} in the last 24 hours."))
}

fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, b) = b.split_first()?;
    let (&l, b) = b.split_first()?;
    let (len, b) = if l < 0x80 { (l as usize, b) } else {
        let n = (l & 0x7f) as usize;
        let len = b.get(..n)?.iter().fold(0usize, |a, &x| a << 8 | x as usize);
        (len, &b[n..])
    };
    Some((tag, b.get(..len)?, &b[len..]))
}

/// Run background runtime signal checks (e.g. overdue invoices/past-due rows in imported tables).
pub fn check_signal_triggers(root: &crate::Config, library: &std::sync::Arc<std::sync::Mutex<crate::library::Library>>) {
    let _ = crate::signal_triggers::scan_imported_tables_for_signals(root, library, true);
}

/// When the certificate in this PEM file stops being valid, in ms since 1970.
pub(crate) fn cert_expiry_ms(pem: &str) -> Option<u64> {
    let body: String = pem.lines().skip_while(|l| !l.starts_with("-----BEGIN CERT")).skip(1).take_while(|l| !l.starts_with("-----")).collect();
    let der = tripwire::base64_decode(&body)?;
    let (_, cert, _) = tlv(&der)?;
    let (_, mut tbs, _) = tlv(cert)?;
    if tbs.first() == Some(&0xA0) { tbs = tlv(tbs)?.2; }
    let (_, _, rest) = tlv(tbs)?; // serial
    let (_, _, rest) = tlv(rest)?; // signature algorithm
    let (_, _, rest) = tlv(rest)?; // issuer
    let (_, validity, _) = tlv(rest)?;
    let (_, _, after) = tlv(validity)?; // not before
    let (tag, t, _) = tlv(after)?;
    let t = std::str::from_utf8(t).ok()?;
    let (yy, rest) = if tag == 0x17 { let y: i64 = t.get(..2)?.parse().ok()?; (if y >= 50 { 1900 + y } else { 2000 + y }, t.get(2..)?) } else { (t.get(..4)?.parse().ok()?, t.get(4..)?) };
    let p = |i: usize| rest.get(i..i + 2)?.parse::<i64>().ok();
    let (m, d, hh, mm, ss) = (p(0)?, p(2)?, p(4)?, p(6)?, p(8)?);
    let (y, mp) = if m <= 2 { (yy - 1, m + 9) } else { (yy, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    u64::try_from(((days * 24 + hh) * 60 + mm) * 60 * 1000 + ss * 1000).ok()
}

fn cert_check(cert: Option<&Path>, now: u64) -> Value {
    let Some(exp) = cert.and_then(|p| std::fs::read_to_string(p).ok()).as_deref().and_then(cert_expiry_ms) else {
        return check("cert", "HTTPS certificate", "na", "Not covered", "Ergon is not serving its own certificate. Whatever sits in front of it (the hosting proxy) owns that one.");
    };
    let days = (exp as i64 - now as i64).div_euclid(DAY_MS as i64);
    let s = if days < 7 { "bad" } else if days < 30 { "warn" } else { "ok" };
    check("cert", "HTTPS certificate", s, &match days { ..=-1 => "Expired".into(), 0..=3650 => format!("{days} days"), _ => "10+ years".into() }, "Time left on the certificate Ergon serves.")
}

fn keys_check(keys: &[(String, Value)], now: u64) -> Value {
    if keys.is_empty() {
        return check("keys", "AI keys", "na", "None set", "No employee has their own AI key. The company-wide key is not tested here.");
    }
    let mut bad = vec![];
    let mut stale = 0;
    for (name, c) in keys {
        match (c["ok"].as_bool(), c["checked_ms"].as_u64()) {
            (Some(false), _) => bad.push(name.as_str()),
            (Some(true), Some(ms)) if now.saturating_sub(ms) < 7 * DAY_MS => {}
            _ => stale += 1,
        }
    }
    let good = keys.len() - bad.len() - stale;
    let big = format!("{good} of {} work", keys.len());
    if !bad.is_empty() {
        return check("keys", "AI keys", "bad", &big, format!("Not working: {}. Test them on the AI Keys page.", bad.join(", ")));
    }
    if stale > 0 {
        return check("keys", "AI keys", "warn", &big, format!("{stale} not tested in the last 7 days. Test them on the AI Keys page."));
    }
    check("keys", "AI keys", "ok", &big, "Every employee key passed its last test this week.")
}

fn uptime_check(secs: u64) -> Value {
    let big = if secs >= 86_400 { format!("{}d {}h", secs / 86_400, secs % 86_400 / 3_600) } else { format!("{}h {}m", secs / 3_600, secs % 3_600 / 60) };
    check("uptime", "Uptime", "ok", &big, "Time since Ergon last started. It restarts for updates.")
}

fn recovery_marker(data_dir: &Path) -> PathBuf {
    data_dir.join("recovery_saved.json")
}

const RECOVERY_WHERE: &str = "On the server run: sudo /opt/ergon/recovery-code.sh (on other installs: ergon recovery-code).";

/// Amber until an admin says the recovery code is written down, and again whenever the key changes.
fn recovery_check(data_dir: &Path, now: u64) -> Value {
    let title = "Recovery code saved";
    let fp = match crate::secret_store::recovery_fingerprint(data_dir) {
        Ok(Some(fp)) => fp,
        Ok(None) => return check("recovery", title, "ok", "Nothing to save", "No passwords or keys are stored yet, so there is no recovery code to keep."),
        Err(e) => return check("recovery", title, "warn", "Cannot read", format!("Ergon could not read the key that unlocks saved passwords: {e}")),
    };
    let saved: Value = std::fs::read(recovery_marker(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    if saved["key"] == fp.as_str() {
        let by = saved["by"].as_str().unwrap_or("an admin");
        return check("recovery", title, "ok", "Saved", format!("{by} confirmed the recovery code was saved {} ago.", ago(now.saturating_sub(saved["ms"].as_u64().unwrap_or(now)))));
    }
    let (big, why) = if saved.is_null() { ("Not saved", "") } else { ("Key changed", "The key changed since the code was last saved. ") };
    check("recovery", title, "warn", big, format!("{why}The recovery code unlocks saved passwords and keys when a backup is restored; without it a backup cannot unlock them. {RECOVERY_WHERE} Keep it in a password manager."))
}

/// An admin says the current recovery code is written down. Keeps only a short one-way tag of the key.
pub fn confirm_recovery_saved(data_dir: &Path, by: &str, now: u64) -> Result<(), String> {
    let fp = crate::secret_store::recovery_fingerprint(data_dir)?.ok_or("There is no recovery code yet: nothing is stored.")?;
    std::fs::write(recovery_marker(data_dir), json!({"ms": now, "by": by, "key": fp}).to_string()).map_err(|e| format!("save confirmation: {e}"))
}

fn provider_marker(data_dir: &Path) -> PathBuf {
    data_dir.join("provider_no_training.json")
}

/// Who receives the work: "inference.example.com" from "https://inference.example.com:443/v1".
pub(crate) fn provider_host(url: &str) -> String {
    let url = url.trim().to_ascii_lowercase();
    let rest = url.split_once("://").map_or(url.as_str(), |x| x.1);
    rest.split(['/', '?', '#']).next().and_then(|a| a.rsplit('@').next()).and_then(|a| a.split(':').next()).unwrap_or("").to_string()
}

fn provider_note(data_dir: &Path) -> Value {
    std::fs::read(provider_marker(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null)
}

/// Whether an administrator confirmed, within the year, that the AI service this address names is set not to train on
/// or keep what it receives. Ergon cannot see that setting itself.
pub fn provider_confirmed(data_dir: &Path, url: &str, now: u64) -> bool {
    let (host, note) = (provider_host(url), provider_note(data_dir));
    !host.is_empty() && note["host"] == host.as_str() && now.saturating_sub(note["ms"].as_u64().unwrap_or(0)) < 365 * DAY_MS
}

/// Amber until an admin says the AI service's no-training setting is on, and again when the service changes or a year passes.
fn provider_check(data_dir: &Path, url: &str, now: u64) -> Value {
    let title = "AI provider privacy";
    if url.trim().is_empty() {
        return check("provider", title, "na", "No AI set", "No AI service is set up yet.");
    }
    if crate::is_loopback_url(url) {
        return check("provider", title, "ok", "On this computer", "The AI model runs on this computer, so no work goes to an AI provider.");
    }
    let (host, note) = (provider_host(url), provider_note(data_dir));
    let ask = format!("Ergon cannot see {host}'s own settings, so it cannot tell whether they keep what they receive or train on it. Turn off data training (and request logging, where the provider has it) in your {host} account, then press the button. Until then Zero Data Retention is only a label.");
    if note.is_null() {
        return check("provider", title, "warn", "Not confirmed", format!("Ergon sends the company's AI work to {host}. {ask}"));
    }
    if note["host"] != host.as_str() {
        return check("provider", title, "warn", "Provider changed", format!("The no-training setting was confirmed for {}, but Ergon now sends work to {host}. {ask}", note["host"].as_str().unwrap_or("another service")));
    }
    let age = now.saturating_sub(note["ms"].as_u64().unwrap_or(0));
    if age >= 365 * DAY_MS {
        return check("provider", title, "warn", "Confirm again", format!("It was confirmed {} ago; providers change their settings. {ask}", ago(age)));
    }
    check("provider", title, "ok", "Confirmed", format!("{} confirmed {} ago that {host} is set not to train on or keep what Ergon sends it.", note["by"].as_str().unwrap_or("An admin"), ago(age)))
}

/// An admin says the AI service's no-training setting is on. Keeps who, when, and which service.
pub fn confirm_provider_no_training(data_dir: &Path, url: &str, by: &str, now: u64) -> Result<(), String> {
    if url.trim().is_empty() || crate::is_loopback_url(url) {
        return Err("Ergon is not sending work to an outside AI service, so there is nothing to confirm.".to_string());
    }
    std::fs::write(provider_marker(data_dir), json!({"ms": now, "by": by, "host": provider_host(url)}).to_string()).map_err(|e| format!("save confirmation: {e}"))
}

fn not_covered() -> [Value; 2] {
    [
        check("host_patching", "Host patching", "na", "Not covered", "Ergon cannot see or patch the operating system under it. That belongs to whoever runs the machine."),
        check("secrets", "Stored secrets expiring", "na", "Not covered", "Ergon does not know when outside passwords or keys it stores will expire."),
    ]
}

/// The IT job, area by area, with what Ergon really does today. Edit this when a feature lands or goes.
const IT_DESK: [(&str, &str, &str); 8] = [
    ("Backups and restore", "covered", "Scheduled backups of any size, a weekly restore drill of the newest one (a sample of its files put back by the real restore into a scratch folder), a red line the moment a restore that was asked for fails, and an alert when any of it goes stale or fails."),
    ("Updates and patching", "partly", "Ergon updates itself and puts the old version back if a new one will not start or does not answer (tested on Windows and Linux). Free disk and memory are watched on Windows and Linux. The operating system underneath is not patched by Ergon."),
    ("Accounts and access", "partly", "Admins add people, reset passwords, turn accounts off, and failed sign-ins are throttled and watched."),
    ("Onboarding and offboarding", "partly", "One approval sets up a new person (account, starter agent set, mail directory) or shuts a leaver down (sessions, keys, saved sign-ins, files and mail handed over, undo window). Ergon cannot remove access inside Microsoft, Google or other outside apps, or enroll a PC for them."),
    ("Device and software inventory", "partly", "Enrolled PCs report their software, waiting updates, disk space and certificates, and Ergon installs updates after one approval and checks afterwards."),
    ("Email and phishing safety", "not_covered", "Turn on mail routing and Ergon checks new mail in connected mailboxes for fakes."),
    ("Help requests", "partly", "Support tickets are triaged and a solver can fix some on connected PCs. There is no service-level tracking."),
    ("Key and secret health", "partly", "Employee AI keys are tested and flagged when broken. Admins are reminded until the recovery code that unlocks saved passwords in a backup is written down. Other stored passwords and keys are not tracked for expiry."),
];

/// Every check, plus the worst colour across the ones Ergon can see.
pub fn collect(i: &Inputs, now: u64) -> Value {
    let mut checks = vec![
        backup_check(&i.data_dir, now),
        restore_check(&i.data_dir, now),
        disk_check(&i.data_dir),
        memory_check(),
        ai_line_check(),
        model_check(crate::model_gate::replies_last_day()),
        update_check(&i.update),
        signin_check(i.failed_hour, i.throttled_day),
        cert_check(i.cert.as_deref(), now),
        keys_check(&i.keys, now),
        uptime_check(i.uptime_secs),
        recovery_check(&i.data_dir, now),
        provider_check(&i.data_dir, &i.model_base_url, now),
    ];
    checks.extend(not_covered());
    let worst = ["bad", "warn"].into_iter().find(|w| checks.iter().any(|c| c["status"] == *w)).unwrap_or("ok");
    let live: Vec<_> = crate::it_duties::coverage(&i.data_dir, now).into_iter().chain(crate::update_rings::coverage(&i.data_dir)).collect();
    let it_desk: Vec<Value> = IT_DESK
        .iter()
        .map(|(area, status, detail)| match live.iter().find(|(a, _, _)| a == area) {
            Some((_, s, d)) => json!({"area": area, "status": s, "detail": d}),
            None => json!({"area": area, "status": status, "detail": detail}),
        })
        .collect();
    json!({"status": worst, "checked_ms": now, "checks": checks, "it_desk": it_desk})
}

/// Tells every admin (through `notify`) about checks that turned amber or red since last time.
pub fn alert_changes(data_dir: &Path, report: &Value, mut notify: impl FnMut(&str, &str, &str)) {
    let path = data_dir.join("watch_state.json");
    let prev: Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let mut now_state = serde_json::Map::new();
    for c in report["checks"].as_array().into_iter().flatten() {
        let (id, st) = (c["id"].as_str().unwrap_or(""), c["status"].as_str().unwrap_or(""));
        if (st == "warn" || st == "bad") && prev[id] != st {
            notify(id, &format!("Box watch: {} is {}", c["title"].as_str().unwrap_or(id), if st == "bad" { "red" } else { "amber" }), c["detail"].as_str().unwrap_or(""));
        }
        now_state.insert(id.to_string(), json!(st));
    }
    let _ = std::fs::write(path, Value::Object(now_state).to_string());
}

pub fn notify_admin(dir: &Path, events: Option<&crate::sse::RunEventBus>, person_id: &str, id: &str, title: &str, body: &str) {
    proactive_offers::emit_notification(dir, events, person_id, "box_watch", title, body, "box_watch", id);
}

pub fn now() -> u64 {
    records::now_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(dir: &Path) -> Inputs {
        Inputs { data_dir: dir.into(), update: json!({"current": "1.0.0"}), failed_hour: 0, throttled_day: 0, cert: None, keys: vec![], uptime_secs: 90_000, model_base_url: String::new() }
    }
    fn status<'a>(r: &'a Value, id: &str) -> &'a str {
        r["checks"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()["status"].as_str().unwrap()
    }
    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ergon-watch-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn no_backup_is_red_and_overall_red() {
        let d = tmp("nobackup");
        let r = collect(&inputs(&d), now());
        assert_eq!(status(&r, "backup"), "bad");
        assert_eq!(r["status"], "bad");
        assert_eq!(status(&r, "host_patching"), "na");
    }

    #[cfg(any(target_os = "linux", windows))]
    #[test]
    fn disk_and_memory_are_read_on_this_system() {
        let (free, total) = disk_free(&std::env::temp_dir()).expect("disk readings");
        assert!(total > 0 && free <= total, "disk {free}/{total}");
        eprintln!("disk free {free} of {total} bytes");
        let (avail, total) = memory().expect("memory readings");
        eprintln!("memory available {avail} of {total} bytes");
        assert!(total > 0 && avail <= total, "memory {avail}/{total}");
        let r = collect(&inputs(&tmp("readings")), now());
        assert_ne!(status(&r, "disk"), "na");
        assert_ne!(status(&r, "memory"), "na");
    }

    #[test]
    fn ai_reply_trouble_turns_the_check_amber_then_red() {
        let s = |c: Value| (c["status"].as_str().unwrap().to_string(), c["big"].as_str().unwrap().to_string());
        assert_eq!(s(model_check([5, 10, 4])), ("ok".into(), "Quiet".into()), "too few replies to judge");
        assert_eq!(s(model_check([95, 3, 2])).0, "ok");
        assert_eq!(s(model_check([88, 8, 4])), ("warn".into(), "12% trouble".into()));
        let red = model_check([60, 25, 15]);
        assert_eq!(red["status"], "bad");
        assert!(red["detail"].as_str().unwrap().contains("25 came back unreadable"), "{red}");
        assert!(red["detail"].as_str().unwrap().contains("AI Keys"), "says where to look");
    }

    #[test]
    fn it_desk_coverage_is_listed_with_honest_labels() {
        let r = collect(&inputs(&tmp("itdesk")), now());
        let rows = r["it_desk"].as_array().unwrap();
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|x| ["covered", "partly", "not_covered"].contains(&x["status"].as_str().unwrap())));
        assert!(rows.iter().any(|x| x["status"] == "not_covered"));
    }

    #[test]
    fn updates_report_rollback_and_availability() {
        assert_eq!(update_check(&json!({"current": "1", "undone": "2"}))["status"], "warn");
        assert_eq!(update_check(&json!({"current": "1", "available": true, "latest": "2"}))["big"], "Available");
        let held = update_check(&json!({"current": "1", "available": true, "latest": "2", "held": {"version": "2", "line": "2 of 20 recent tasks got worse: quotes. Version 2 was not installed."}}));
        assert_eq!((held["big"].as_str(), held["status"].as_str()), (Some("Held back"), Some("warn")));
        assert!(held["detail"].as_str().unwrap_or("").starts_with("2 of 20 recent tasks got worse"), "{held}");
        assert_eq!(update_check(&json!({"current": "1", "available": true, "latest": "2", "checking": {"done": 3, "of": 20}}))["big"], "Trying a new version");
        assert_eq!(update_check(&json!({"current": "1"}))["status"], "ok");
    }

    #[test]
    fn a_red_ergon_ai_check_turns_updates_amber_and_says_to_wait_only_when_an_update_is_out() {
        let red = json!({"passed": false, "at": "2026-12-08T06:31:02Z"});
        let c = update_check(&json!({"current": "1", "ai_check": red}));
        assert_eq!((c["status"].as_str(), c["big"].as_str()), (Some("warn"), Some("AI check red")));
        assert!(c["detail"].as_str().unwrap().contains("2026-12-08") && !c["detail"].as_str().unwrap().contains("Hold off"));
        let c = update_check(&json!({"current": "1", "available": true, "latest": "2", "ai_check": red}));
        assert!(c["detail"].as_str().unwrap().contains("Hold off on updating"));
        assert_eq!(update_check(&json!({"current": "1", "ai_check": {"passed": true, "at": "2026-12-08T06:31:02Z"}}))["status"], "ok");
    }

    #[test]
    fn signin_spikes_and_throttling_turn_amber_then_red() {
        assert_eq!(signin_check(3, 0)["status"], "ok");
        assert_eq!(signin_check(3, 1)["status"], "warn");
        assert_eq!(signin_check(150, 0)["status"], "bad");
    }

    #[test]
    fn keys_flag_broken_and_untested() {
        let now = now();
        let good = json!({"ok": true, "checked_ms": now});
        assert_eq!(keys_check(&[("a".into(), good.clone())], now)["status"], "ok");
        assert_eq!(keys_check(&[("a".into(), good.clone()), ("b".into(), Value::Null)], now)["status"], "warn");
        assert_eq!(keys_check(&[("a".into(), json!({"ok": false}))], now)["status"], "bad");
    }

    #[test]
    fn real_certificate_expiry_is_read() {
        let d = tmp("cert");
        let (cert, _) = crate::tls::ensure_self_signed_cert(&d, &[]).unwrap();
        let exp = cert_expiry_ms(&std::fs::read_to_string(&cert).unwrap()).expect("expiry");
        assert!(exp > now());
        assert_eq!(cert_check(Some(&cert), now())["status"], "ok");
        assert_eq!(cert_check(Some(&cert), exp + DAY_MS)["status"], "bad");
        assert_eq!(cert_check(None, now())["status"], "na");
    }

    #[test]
    fn alerts_fire_once_per_change() {
        let d = tmp("alerts");
        let r = collect(&inputs(&d), now());
        let mut got = vec![];
        alert_changes(&d, &r, |id, _, _| got.push(id.to_string()));
        assert!(got.contains(&"backup".to_string()));
        got.clear();
        alert_changes(&d, &r, |id, _, _| got.push(id.to_string()));
        assert!(got.is_empty());
    }

    #[test]
    fn recovery_code_is_amber_until_confirmed_and_again_when_the_key_changes() {
        let d = tmp("recovery");
        let t = now();
        assert_eq!(status(&collect(&inputs(&d), t), "recovery"), "ok", "no key yet, nothing to save");
        assert!(confirm_recovery_saved(&d, "admin", t).is_err());
        let ov = |k: &str| crate::secret_store::ScopedVaultOverride::new(&d, crate::secret_store::VaultOverride { key: Some(k.into()), ..Default::default() });
        let first = ov(&"ab".repeat(32));
        assert_eq!(status(&collect(&inputs(&d), t), "recovery"), "warn");
        confirm_recovery_saved(&d, "admin", t).unwrap();
        let r = collect(&inputs(&d), t);
        assert_eq!(status(&r, "recovery"), "ok", "{r}");
        let marker = std::fs::read_to_string(d.join("recovery_saved.json")).unwrap();
        assert!(!marker.to_lowercase().contains(&"ab".repeat(8)), "key leaked: {marker}");
        drop(first);
        let _second = ov(&"cd".repeat(32));
        let r = collect(&inputs(&d), t);
        assert_eq!(status(&r, "recovery"), "warn", "{r}");
        assert!(!r.to_string().to_lowercase().contains(&"cd".repeat(8)));
    }

    #[test]
    fn the_ai_providers_no_training_setting_is_amber_until_an_admin_confirms_it() {
        let d = tmp("provider");
        let t = now();
        let with = |url: &str| Inputs { model_base_url: url.into(), ..inputs(&d) };
        let c = |url: &str, at: u64| collect(&with(url), at);
        let cloud = "https://inference.example.com:443/go/v1";
        assert_eq!(status(&c("", t), "provider"), "na", "no AI set up");
        assert_eq!(status(&c("http://127.0.0.1:11434/v1", t), "provider"), "ok", "a model on this computer sends nothing out");
        let r = c(cloud, t);
        assert_eq!(status(&r, "provider"), "warn");
        let detail = r["checks"].as_array().unwrap().iter().find(|x| x["id"] == "provider").unwrap()["detail"].as_str().unwrap().to_string();
        assert!(detail.contains("inference.example.com") && detail.contains("only a label"), "{detail}");
        assert!(!provider_confirmed(&d, cloud, t));
        assert!(confirm_provider_no_training(&d, "http://localhost:1/v1", "Ada", t).is_err(), "nothing to confirm for a local model");
        confirm_provider_no_training(&d, cloud, "Ada", t).unwrap();
        assert_eq!(status(&c(cloud, t), "provider"), "ok");
        assert!(provider_confirmed(&d, "https://INFERENCE.example.com/other/path", t), "same service, any path");
        assert_eq!(c("https://other.example.org/v1", t)["checks"].as_array().unwrap().iter().find(|x| x["id"] == "provider").unwrap()["big"], "Provider changed");
        assert!(!provider_confirmed(&d, "https://other.example.org/v1", t));
        assert_eq!(c(cloud, t + 400 * DAY_MS)["checks"].as_array().unwrap().iter().find(|x| x["id"] == "provider").unwrap()["big"], "Confirm again");
    }

    #[test]
    fn backup_then_restore_test_goes_green() {
        let d = tmp("restore");
        std::fs::write(d.join("hello.txt"), "hi").unwrap();
        let cfg = backup::BackupConfig { enabled: true, ..Default::default() };
        backup::run_backup_with_config(&d, &cfg, None).unwrap();
        let t = now();
        assert_eq!(status(&collect(&inputs(&d), t), "restore"), "warn");
        run_restore_test(&d, t);
        let r = collect(&inputs(&d), t);
        assert_eq!(status(&r, "restore"), "ok", "{r}");
        assert_eq!(status(&r, "backup"), "ok", "{r}");
        assert!(std::fs::read_dir(&d).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with("watch-restore-")));
    }

    #[test]
    fn a_restore_someone_asked_for_turns_the_line_red_until_one_works() {
        let d = tmp("asked");
        std::fs::write(d.join("hello.txt"), "hi").unwrap();
        backup::run_backup_with_config(&d, &backup::BackupConfig { enabled: true, ..Default::default() }, None).unwrap();
        let t = now();
        run_restore_test(&d, t);
        assert_eq!(status(&collect(&inputs(&d), t), "restore"), "ok");

        // The restore itself failed: red at once, and the drill leaves it red for a day, even for the same backup.
        note_restore(&d, "ergon-backup-x.zip", Err("create staging directory: Permission denied (os error 13)"));
        let r = collect(&inputs(&d), t);
        assert_eq!(status(&r, "restore"), "bad", "{r}");
        assert!(r.to_string().contains("The last restore that was asked for failed. Ergon is not allowed to write in its own data folder"), "{r}");
        run_restore_test(&d, t + 3_600_000);
        assert_eq!(status(&collect(&inputs(&d), t + 3_600_000), "restore"), "bad");
        // A day later the drill runs again and, finding restores work, clears it.
        run_restore_test(&d, t + DAY_MS + 3_600_000);
        assert_eq!(status(&collect(&inputs(&d), t + DAY_MS + 3_600_000), "restore"), "ok");

        note_restore(&d, "ergon-backup-x.zip", Err("boom"));
        note_restore(&d, "ergon-backup-x.zip", Ok((7, 1234)));
        let line = collect(&inputs(&d), now());
        let line = line["checks"].as_array().unwrap().iter().find(|c| c["id"] == "restore").unwrap().clone();
        assert_eq!(line["status"], "ok");
        assert!(line["detail"].as_str().unwrap().starts_with("A restore that was asked for put back all 7 files"), "{line}");
    }

    #[test]
    fn a_failed_restore_is_said_in_plain_words_with_the_reason_kept_in_the_record() {
        let d = tmp("plain");
        std::fs::write(d.join("hello.txt"), "hi").unwrap();
        backup::run_backup_with_config(&d, &backup::BackupConfig { enabled: true, ..Default::default() }, None).unwrap();
        let line = |error: &str| {
            note_restore(&d, "x.zip", Err(error));
            let r = collect(&inputs(&d), now());
            let c = r["checks"].as_array().unwrap().iter().find(|c| c["id"] == "restore").unwrap().clone();
            assert_eq!(c["status"], "bad");
            c["detail"].as_str().unwrap().to_string()
        };
        let damaged = line("backup archive failed verification (target untouched): '.tripwire/key': local header mismatch");
        assert!(damaged.contains("damaged") && damaged.contains("Nothing was changed") && !damaged.contains("tripwire") && !damaged.contains("header"), "{damaged}");
        let denied = line("create staging directory: Permission denied (os error 13)");
        assert!(denied.contains("not allowed to write") && denied.contains("Nothing was changed") && !denied.contains("os error"), "{denied}");
        let full = line("write staged file 'a.bin': No space left on device (os error 28)");
        assert!(full.contains("disk is too full") && !full.contains("os error"), "{full}");
        let odd = line("swap into '/data': something unexpected");
        assert!(odd.contains("did not finish") && odd.contains("something unexpected") && !odd.contains("Nothing was changed"), "{odd}");
        assert!(odd.starts_with("The last restore that was asked for failed."), "{odd}");
        // The newest backup failing the weekly drill is worded for that.
        std::fs::write(restore_cache(&d), json!({"name": "x.zip", "ms": now(), "ok": false, "v": DRILL_V, "error": "backup archive failed verification (target untouched): x"}).to_string()).unwrap();
        let drill = collect(&inputs(&d), now())["checks"].as_array().unwrap().iter().find(|c| c["id"] == "restore").unwrap()["detail"].as_str().unwrap().to_string();
        assert!(drill.starts_with("The newest backup would not restore.") && drill.contains("damaged"), "{drill}");
        let kept: Value = serde_json::from_slice(&std::fs::read(restore_cache(&d)).unwrap()).unwrap();
        assert!(kept["error"].as_str().unwrap().contains("failed verification"), "the reason as Ergon saw it stays in the record");
    }

    #[test]
    fn a_green_answer_from_an_older_restore_test_is_not_trusted() {
        let d = tmp("old-green");
        std::fs::write(d.join("hello.txt"), "hi").unwrap();
        backup::run_backup_with_config(&d, &backup::BackupConfig { enabled: true, ..Default::default() }, None).unwrap();
        let t = now();
        // What earlier versions wrote: green, fresh, from a test that never ran the real restore.
        std::fs::write(restore_cache(&d), json!({"name": "x.zip", "ms": t, "ok": true, "files": 1, "of_files": 1, "bytes": 2}).to_string()).unwrap();
        assert_eq!(status(&collect(&inputs(&d), t), "restore"), "warn");
        run_restore_test(&d, t);
        assert_eq!(status(&collect(&inputs(&d), t), "restore"), "ok");
    }

    #[test]
    fn restore_drill_runs_weekly_says_how_much_it_restored_and_a_damaged_backup_goes_red() {
        let d = tmp("drill");
        for i in 0..60 {
            std::fs::write(d.join(format!("f{i}.txt")), format!("file {i}")).unwrap();
        }
        backup::run_backup_with_config(&d, &backup::BackupConfig { enabled: true, ..Default::default() }, None).unwrap();
        let (t, day) = (now(), DAY_MS);
        let drilled_at = || serde_json::from_slice::<Value>(&std::fs::read(restore_cache(&d)).unwrap()).unwrap()["ms"].as_u64().unwrap();

        run_restore_test(&d, t);
        let r = collect(&inputs(&d), t);
        let line = r["checks"].as_array().unwrap().iter().find(|c| c["id"] == "restore").unwrap()["detail"].as_str().unwrap().to_string();
        assert!(line.starts_with("Weekly drill: 50 of 60 files"), "{line}");
        run_restore_test(&d, t + 6 * day);
        assert_eq!(drilled_at(), t, "a week has not passed");
        assert_eq!(status(&collect(&inputs(&d), t + 8 * day), "restore"), "ok");
        run_restore_test(&d, t + 8 * day);
        assert_eq!(drilled_at(), t + 8 * day);
        assert_eq!(status(&collect(&inputs(&d), t + 20 * day), "restore"), "warn", "a drill that stops running turns amber");

        // The newest backup rots on disk: the next weekly drill says so, and a failed one is retried daily.
        let zip = newest_backup(&d).unwrap();
        let mut bytes = std::fs::read(&zip).unwrap();
        bytes[60] ^= 0xFF;
        std::fs::write(&zip, bytes).unwrap();
        run_restore_test(&d, t + 16 * day);
        assert_eq!(status(&collect(&inputs(&d), t + 16 * day), "restore"), "bad");
        run_restore_test(&d, t + 16 * day + 3_600_000);
        assert_eq!(drilled_at(), t + 16 * day, "same backup, under a day");
        run_restore_test(&d, t + 17 * day + 3_600_000);
        assert_eq!(drilled_at(), t + 17 * day + 3_600_000);
    }
}
