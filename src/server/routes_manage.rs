use super::*;
use std::time::Duration;

struct ServerTunnelIo<'a>(&'a mut ConnStream);

impl Read for ServerTunnelIo<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for ServerTunnelIo<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl crate::remote_tunnel::TunnelIo for ServerTunnelIo<'_> {
    fn set_tunnel_read_timeout(&self, dur: Option<Duration>) {
        let _ = self.0.tcp().set_read_timeout(dur);
    }
}

pub(super) fn is_manage_admin(
    state: &AppState,
    req: &Request,
    person: &Person,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> bool {
    if auth_enforced {
        principal.is_some_and(|p| p.role.is_admin())
    } else {
        let env_manager =
            std::env::var("ERGON_MODE").ok().as_deref() == Some("manager");
        state.gate_token.is_none()
            && host_allowed(req.host.as_deref().unwrap_or(""), &[])
            && (env_manager || desktop_control::is_caller_admin(&state.cfg.data_dir, &person.id))
    }
}

/// Employee whose agent a management key call is about: their account and workspace.
fn key_target(state: &AppState, body: &Value) -> Option<(auth::AuthUser, Arc<PersonRuntime>)> {
    let id = body["user_id"].as_str()?.trim();
    let user = state.auth.list_users().into_iter().find(|u| u.id == id)?;
    let person = state.people.read().unwrap().people.iter().find(|p| p.id == user.person_id).cloned()?;
    Some((user, runtime_for(state, &person)))
}

fn watch_inputs(state: &AppState) -> watch::Inputs {
    let (failed_hour, throttled_day) = state.auth.sign_in_trouble();
    let keys = state
        .auth
        .list_users()
        .iter()
        .filter_map(|u| key_target(state, &json!({"user_id": u.id})))
        .filter(|(_, rt)| load_person_model_override(&rt.cfg.data_dir).is_some_and(|o| o.api_key.is_some()))
        .map(|(u, rt)| (u.display_name.clone(), key_row(&u, &rt)["check"].clone()))
        .collect();
    watch::Inputs {
        data_dir: state.cfg.data_dir.clone(),
        update: state.updater.snapshot(),
        failed_hour,
        throttled_day,
        cert: state.tls.as_ref().map(|t| t.cert_path.clone()),
        keys,
        uptime_secs: state.started_at.elapsed().as_secs(),
        model_base_url: state.model_cfg.lock().unwrap_or_else(|p| p.into_inner()).model_base_url.clone(),
    }
}

/// Every few minutes: look at the box, drill the newest backup when it is due, and tell the admins what turned amber or red.
pub(super) fn start_watch_thread(state: &Arc<AppState>) {
    let weak = Arc::downgrade(state);
    let tick = std::env::var("ERGON_WATCH_TICK_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(300u64).max(1);
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(tick));
        let Some(st) = weak.upgrade() else { break };
        if shutdown_requested() {
            break;
        }
        let now = watch::now();
        // The drill reads the whole backup, so it runs on its own thread and never holds up the checks.
        let dir = st.cfg.data_dir.clone();
        std::thread::spawn(move || watch::run_restore_test(&dir, now));
        let report = watch::collect(&watch_inputs(&st), now);
        let admins: Vec<_> = st.auth.list_users().into_iter().filter(|u| u.role.is_admin() && !u.disabled).collect();
        watch::alert_changes(&st.cfg.data_dir, &report, |id, title, body| {
            for u in &admins {
                let person = st.people.read().unwrap().people.iter().find(|p| p.id == u.person_id).cloned();
                if let Some(p) = person {
                    watch::notify_admin(&runtime_for(&st, &p).cfg.data_dir, Some(&st.events), &p.id, id, title, body);
                }
            }
        });
        let duties = crate::it_duties::Ctx { root: &st.cfg, auth: &st.auth, people: &st.people };
        crate::it_duties::run_due(&duties, now, |pid, title, body| {
            let person = st.people.read().unwrap().people.iter().find(|p| p.id == pid).cloned();
            if let Some(p) = person {
                watch::notify_admin(&runtime_for(&st, &p).cfg.data_dir, Some(&st.events), pid, "it_duty", title, body);
            }
        });
        // Tools the company added: a new version is checked from scratch first (it takes a while, so on its own thread).
        if crate::tool_vet::due(&st.cfg.data_dir, now) {
            let (root, co, events) = (st.cfg.clone(), crate::tool_vet::Company::load(&st.cfg), st.events.clone());
            let model = {
                let live = st.model_cfg.lock().unwrap();
                let mut m = st.cfg.clone();
                (m.model_base_url, m.model_id, m.api_key) = (live.model_base_url.clone(), live.model_id.clone(), live.api_key.clone());
                m
            };
            std::thread::spawn(move || {
                crate::tool_vet::run_due(&root, &model, &co.admin_dirs, &crate::tool_vet::Sources::live(), now, |title, body| {
                    for (pid, p) in &co.people {
                        if co.admin_dirs.contains(&p.data_dir) {
                            watch::notify_admin(&p.data_dir, Some(&events), pid, "tool_update", title, body);
                        }
                    }
                });
            });
        }
        let office = crate::duties::Ctx { root: &st.cfg, auth: &st.auth, people: &st.people };
        crate::duties::run_due(&office, now, |pid, title, body| {
            let person = st.people.read().unwrap().people.iter().find(|p| p.id == pid).cloned();
            if let Some(p) = person {
                watch::notify_admin(&runtime_for(&st, &p).cfg.data_dir, Some(&st.events), pid, "duty", title, body);
            }
        });
        crate::duties::improve_cycle(&office, now);
        super::routes_improve::library_cycle(&st, now, false);
        // The nightly check of the company's notes reads them all and asks the model, so it runs on its own thread.
        if crate::memory_keeper::due(&st.cfg.data_dir, now) {
            let st = st.clone();
            std::thread::spawn(move || {
                let mut model = st.cfg.clone();
                {
                    let live = st.model_cfg.lock().unwrap();
                    (model.model_base_url, model.model_id, model.api_key) = (live.model_base_url.clone(), live.model_id.clone(), live.api_key.clone());
                }
                let keeper = crate::memory_keeper::Ctx { root: &st.cfg, auth: &st.auth, people: &st.people };
                crate::memory_keeper::run(&keeper, &model, now, |pid, title, body| {
                    let person = st.people.read().unwrap().people.iter().find(|p| p.id == pid).cloned();
                    if let Some(p) = person {
                        watch::notify_admin(&runtime_for(&st, &p).cfg.data_dir, Some(&st.events), pid, "memory", title, body);
                    }
                });
            });
        }
        if let Some(admin) = admins.first().and_then(|u| st.people.read().unwrap().people.iter().find(|p| p.id == u.person_id).cloned()) {
            let (rt, root) = (runtime_for(&st, &admin), effective_cfg(&st, &runtime_for(&st, &Person { id: "default".into(), name: String::new(), role: String::new() })));
            if let Some((title, body)) = crate::company_map::first_day(&root, &st.cfg.data_dir, &rt.cfg.data_dir, now) {
                watch::notify_admin(&rt.cfg.data_dir, Some(&st.events), &admin.id, "company_map", &title, &body);
            }
        }
        // Anything that arrived while no one was looking (or that the model could not file earlier) gets its category.
        let mut model = st.cfg.clone();
        {
            let live = st.model_cfg.lock().unwrap();
            (model.model_base_url, model.model_id, model.api_key) = (live.model_base_url.clone(), live.model_id.clone(), live.api_key.clone());
        }
        crate::filing::kick(&model, &st.cfg.data_dir);
        crate::import::sync_due(&st.cfg.data_dir, now, |title, body| {
            for u in &admins {
                let person = st.people.read().unwrap().people.iter().find(|p| p.id == u.person_id).cloned();
                if let Some(p) = person {
                    watch::notify_admin(&runtime_for(&st, &p).cfg.data_dir, Some(&st.events), &p.id, "import_sync", title, body);
                }
            }
        });
    });
}

fn key_check_path(rt: &PersonRuntime) -> PathBuf {
    rt.cfg.data_dir.join("model_key_check.json")
}

/// Asks the model one tiny question with this employee's key and remembers the answer.
/// The provider's text is kept only after the key itself is scrubbed out of it.
fn check_model_key(state: &AppState, rt: &PersonRuntime) -> Value {
    let cfg = effective_cfg(state, rt);
    let ask = [json!({"role": "user", "content": "Reply with only this JSON: {\"ok\":true}"})];
    let err = llm::call_model(&cfg, "model-key-check", &ask).err().map(|e| {
        let e = cfg.api_key.as_deref().filter(|k| !k.is_empty()).map_or(e.clone(), |k| e.replace(k, "[key]"));
        e.chars().take(300).collect::<String>()
    });
    let res = json!({"ok": err.is_none(), "error": err, "checked_ms": records::now_millis()});
    let _ = tools::atomic_write_bytes_with_mode(&key_check_path(rt), res.to_string().as_bytes(), Some(0o600));
    res
}

/// One row of the admin key list. Only the last four characters of a key ever leave the server.
fn key_row(u: &auth::AuthUser, rt: &PersonRuntime) -> Value {
    let ov = load_person_model_override(&rt.cfg.data_dir);
    let key = ov.as_ref().and_then(|o| o.api_key.as_deref());
    let check: Value = std::fs::read_to_string(key_check_path(rt))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    json!({
        "user_id": u.id,
        "username": u.username,
        "display_name": u.display_name,
        "disabled": u.disabled,
        "has_key": key.is_some(),
        "key_hint": key.map(|k| format!("…{}", &k[k.len().saturating_sub(4)..])),
        "model_base_url": ov.as_ref().and_then(|o| o.model_base_url.clone()),
        "model_id": ov.as_ref().and_then(|o| o.model_id.clone()),
        "check": if key.is_some() { check } else { Value::Null },
    })
}

fn promotions_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("library_promotions.json")
}

fn load_promotions_json(root_data_dir: &Path) -> Value {
    std::fs::read_to_string(promotions_path(root_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(|v| v["promotions"].is_array())
        .unwrap_or_else(|| json!({ "promotions": [] }))
}

fn save_promotions_json(root_data_dir: &Path, val: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(val)
        .map_err(|e| format!("serialize library_promotions: {e}"))?;
    crate::tools::atomic_write_bytes_with_mode(&promotions_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save library_promotions: {e}"))
}

fn resolve_staged_windows_exe(root_data_dir: &Path) -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("ERGON_WINDOWS_BIN") {
        let p = PathBuf::from(raw.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let staged = root_data_dir.join("installers").join("ergon.exe");
    if staged.is_file() {
        return Some(staged);
    }
    if cfg!(windows) {
        if let Ok(cur) = std::env::current_exe() {
            if cur.is_file() {
                return Some(cur);
            }
        }
    }
    None
}

fn resolve_staged_windows_setup_exe(root_data_dir: &Path) -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("ERGON_WINDOWS_SETUP_EXE") {
        let p = PathBuf::from(raw.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let staged = root_data_dir.join("installers").join("Ergon-Setup.exe");
    if staged.is_file() {
        return Some(staged);
    }
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join("Ergon-Setup.exe");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    None
}

fn append_setup_trailer(
    base: &[u8],
    hub_url: &str,
    hub_pubkey_hex: &str,
    token: &str,
    port: u16,
    phone_access: bool,
) -> Result<Vec<u8>, String> {
    const MAGIC: &[u8; 9] = b"ERGONCFG1";
    let cfg_bytes = serde_json::to_vec(&json!({
        "role": "employee",
        "hub_url": hub_url.trim(),
        "hub_pubkey_hex": hub_pubkey_hex.trim(),
        "pair_token": token.trim(),
        "port": port,
        "phone_access": phone_access,
    }))
    .map_err(|e| format!("serialize setup trailer: {e}"))?;
    if cfg_bytes.len() > 4096 {
        return Err("setup trailer configuration exceeds 4096 bytes".to_string());
    }
    let mut out = Vec::with_capacity(base.len() + cfg_bytes.len() + 4 + MAGIC.len());
    out.extend_from_slice(base);
    out.extend_from_slice(&cfg_bytes);
    out.extend_from_slice(&(cfg_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(MAGIC);
    Ok(out)
}

fn sanitize_url_component(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 200 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '_' | '/'))
    {
        Some(trimmed.trim_end_matches('/').to_string())
    } else {
        None
    }
}

fn derive_hub_urls(state: &AppState, req: &Request, override_hub: Option<String>) -> (String, Vec<String>) {
    let scheme = if state.tls.is_some() { "https" } else { "http" };
    let mut urls = Vec::new();
    if let Some(ov) = override_hub.as_deref().and_then(sanitize_url_component) {
        if ov.starts_with("http://") || ov.starts_with("https://") {
            urls.push(ov);
        }
    }
    if let Some(pub_url) = state.public_url.as_deref().and_then(sanitize_url_component) {
        if !urls.contains(&pub_url) {
            urls.push(pub_url);
        }
    }
    if let Some(host_hdr) = req.host.as_deref().and_then(sanitize_url_component) {
        let candidate = format!("{scheme}://{host_hdr}");
        if !urls.contains(&candidate) {
            urls.push(candidate);
        }
    }
    for ip in &state.local_ips {
        let candidate = format!("{scheme}://{ip}:{}", state.listen_port);
        if !urls.contains(&candidate) {
            urls.push(candidate);
        }
    }
    if urls.is_empty() {
        urls.push(format!("{scheme}://127.0.0.1:{}", state.listen_port));
    }
    let urls = order_hub_urls(urls);
    let primary = urls[0].clone();
    (primary, urls)
}

fn is_loopback_hub_url(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split('/').next().unwrap_or("");
    let host = if let Some(stripped) = host.strip_prefix('[') {
        stripped.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "::1" || host.starts_with("127.")
}

/// An address that only works on the hub PC itself (`127.0.0.1`, `localhost`) must never be
/// the one handed to an employee PC, where it would point back at that PC. The console is
/// usually opened on the hub PC, so its own `Host` header is loopback; sort those last.
fn order_hub_urls(urls: Vec<String>) -> Vec<String> {
    let (mut reachable, loopback): (Vec<String>, Vec<String>) =
        urls.into_iter().partition(|u| !is_loopback_hub_url(u));
    reachable.extend(loopback);
    reachable
}

/// The local port an employee install should use: the requested one, unless it is the hub's
/// own port (an employee sharing the hub PC would collide), in which case the next default.
fn employee_port_for(requested: Option<u16>, hub_listen: u16) -> u16 {
    match requested.filter(|p| *p > 0) {
        Some(p) if p != hub_listen => p,
        _ => {
            if hub_listen == 8787 {
                8788
            } else {
                8787
            }
        }
    }
}

/// Everything the installer needs in one pasteable line:
/// `ergonpair1.` + base64url(JSON {v, hub, token, key}), plus `net` {server, key} when the hub is
/// only reachable over the company network: setup joins it with that one-time key first.
fn pairing_code(hub_url: &str, token: &str, hub_pubkey_hex: &str, net: Option<(&str, &str)>) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut body = json!({"v": 1, "hub": hub_url.trim(), "token": token.trim(), "key": hub_pubkey_hex.trim()});
    if let Some((server, key)) = net {
        body["net"] = json!({"server": server, "key": key});
    }
    let body = body.to_string();
    let bytes = body.as_bytes();
    let mut out = String::with_capacity("ergonpair1.".len() + bytes.len() * 4 / 3 + 3);
    out.push_str("ergonpair1.");
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

fn render_windows_bootstrap_ps1(
    hub_url: &str,
    hub_pubkey_hex: &str,
    token: &str,
    port: u16,
    phone_access: bool,
) -> String {
    let bind_host = if phone_access { "0.0.0.0" } else { "127.0.0.1" };
    let firewall_block = if phone_access {
        format!(
            "Get-NetFirewallRule -DisplayName \"Ergon Server (TCP {port})\" -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue\r\n\
             New-NetFirewallRule -DisplayName \"Ergon Server (TCP {port})\" -Direction Inbound -Action Allow -Protocol TCP -LocalPort {port} -Program $DestExe -Profile Private,Domain | Out-Null\r\n"
        )
    } else {
        String::new()
    };
    let pub_flag = if hub_pubkey_hex.trim().is_empty() {
        String::new()
    } else {
        format!(" --hub-pubkey \"{}\"", hub_pubkey_hex.trim())
    };
    let agent_task_block = format!(
        "# Enroll identity once with pinned Hub key without storing pairing token in Task Scheduler XML\r\n\
         & $DestExe node-agent --enroll --hub \"{hub_url}\"{pub_flag} --token \"{token}\" --data $DataDir --name $env:COMPUTERNAME\r\n\
         if ($LASTEXITCODE -ne 0) {{ throw \"ergon node-agent enrollment failed ($LASTEXITCODE)\" }}\r\n\
         Unregister-ScheduledTask -TaskName \"ErgonNodeAgent\" -Confirm:$false -ErrorAction SilentlyContinue\r\n\
         $NodeArgs = 'node-agent --hub \"{hub_url}\"{pub_flag} --data \"' + $DataDir + '\" --name \"' + $env:COMPUTERNAME + '\" --e2ee'\r\n\
         $Action = New-ScheduledTaskAction -Execute $DestExe -Argument $NodeArgs\r\n\
         $Trigger = New-ScheduledTaskTrigger -AtLogOn\r\n\
         $Principal = New-ScheduledTaskPrincipal -UserId \"$env:USERDOMAIN\\$env:USERNAME\" -LogonType Interactive -RunLevel Highest\r\n\
         $Settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1)\r\n\
         Register-ScheduledTask -TaskName \"ErgonNodeAgent\" -Action $Action -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null\r\n\
         Start-ScheduledTask -TaskName \"ErgonNodeAgent\" -ErrorAction SilentlyContinue\r\n"
    );

    format!(
        "#Requires -Version 5.1\r\n\
         # Ergon Employee Workstation Installer (pinned to Management Hub)\r\n\
         $ErrorActionPreference = \"Stop\"\r\n\
         $ProgressPreference = \"SilentlyContinue\"\r\n\
         if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {{\r\n\
             $ScriptCopy = Join-Path $env:TEMP (\"Ergon-Install-\" + [Guid]::NewGuid().ToString(\"N\") + \".ps1\")\r\n\
             if ($MyInvocation.MyCommand.Path) {{ Copy-Item -LiteralPath $MyInvocation.MyCommand.Path -Destination $ScriptCopy -Force }}\r\n\
             else {{ Invoke-WebRequest -UseBasicParsing -Uri \"{hub_url}/api/install/windows?token={token}&role=employee&port={port}\" -OutFile $ScriptCopy }}\r\n\
             Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList @(\"-NoProfile\",\"-ExecutionPolicy\",\"Bypass\",\"-File\",$ScriptCopy)\r\n\
             exit $LASTEXITCODE\r\n\
         }}\r\n\
         $InstallDir = \"$env:ProgramFiles\\Ergon\"\r\n\
         $DataDir = \"$env:ProgramData\\Ergon\\data\"\r\n\
         $DestExe = Join-Path $InstallDir \"ergon.exe\"\r\n\
         New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null\r\n\
         New-Item -ItemType Directory -Path $DataDir -Force | Out-Null\r\n\
         [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12\r\n\
         Write-Host \"Downloading Ergon Employee runtime from {hub_url}...\"\r\n\
         Invoke-WebRequest -UseBasicParsing -Uri \"{hub_url}/api/install/ergon.exe?token={token}\" -OutFile \"$DestExe.tmp\"\r\n\
         $ExistingSvc = Get-Service -Name \"ErgonService\" -ErrorAction SilentlyContinue\r\n\
         if ($null -ne $ExistingSvc -and $ExistingSvc.Status -ne \"Stopped\") {{ Stop-Service -Name \"ErgonService\" -Force -ErrorAction SilentlyContinue; Start-Sleep -Seconds 2 }}\r\n\
         Stop-ScheduledTask -TaskName \"ErgonNodeAgent\" -ErrorAction SilentlyContinue\r\n\
         Get-Process -Name \"ergon\" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue\r\n\
         Start-Sleep -Milliseconds 400\r\n\
         if (Test-Path -LiteralPath $DestExe) {{ Remove-Item -LiteralPath $DestExe -Force }}\r\n\
         Move-Item -LiteralPath \"$DestExe.tmp\" -Destination $DestExe -Force\r\n\
         $verOut = & $DestExe --version\r\n\
         Write-Host \"Installed: $DestExe ($verOut)\"\r\n\
         $EnvLines = @(\"ERGON_DATA_DIR=$DataDir\",\"ERGON_HOST={bind_host}\",\"ERGON_PORT={port}\",\"ERGON_MODE=employee\",\"ERGON_HUB_URL={hub_url}\",\"ERGON_HUB_PUBKEY={hub_pubkey_hex}\",\"ERGON_NO_OPEN=1\")\r\n\
         [System.IO.File]::WriteAllLines((Join-Path $DataDir \"ergon.env\"), $EnvLines, (New-Object System.Text.UTF8Encoding($false)))\r\n\
         & $DestExe service install --name \"ErgonService\" --data $DataDir --host \"{bind_host}\" --port {port}\r\n\
         if ($LASTEXITCODE -ne 0) {{ throw \"ergon service install failed ($LASTEXITCODE)\" }}\r\n\
         {firewall_block}\
         {agent_task_block}\
         $WshShell = New-Object -ComObject WScript.Shell\r\n\
         foreach ($ScDir in @((Join-Path $env:ProgramData \"Microsoft\\Windows\\Start Menu\\Programs\\Ergon\"), ([Environment]::GetFolderPath(\"CommonDesktopDirectory\")))) {{\r\n\
             if (-not (Test-Path -LiteralPath $ScDir)) {{ New-Item -ItemType Directory -Path $ScDir -Force | Out-Null }}\r\n\
             $sc = $WshShell.CreateShortcut((Join-Path $ScDir \"Ergon.lnk\"))\r\n\
             $sc.TargetPath = $DestExe\r\n\
             $sc.Arguments = \"--app --host 127.0.0.1 --port {port}\"\r\n\
             $sc.WorkingDirectory = $InstallDir\r\n\
             $sc.Save()\r\n\
         }}\r\n\
         Start-Sleep -Seconds 2\r\n\
         try {{ $h = Invoke-WebRequest -UseBasicParsing -Uri \"http://127.0.0.1:{port}/api/health\" -TimeoutSec 5; Write-Host \"HEALTH_OK=$($h.StatusCode)\" }} catch {{ Write-Host \"HEALTH_WARN=$($_.Exception.Message)\" }}\r\n\
         Write-Host \"ERGON_INSTALL_COMPLETE role=employee url=http://127.0.0.1:{port}/\"\r\n"
    )
}

fn render_unix_bootstrap_sh(
    hub_url: &str,
    hub_pubkey_hex: &str,
    token: &str,
    port: u16,
    phone_access: bool,
) -> String {
    let bind_host = if phone_access { "0.0.0.0" } else { "127.0.0.1" };
    format!(
        "#!/usr/bin/env bash\nset -euo pipefail\n\
         echo \"Ergon Employee setup -> Hub: {hub_url}\"\n\
         DATA_DIR=\"${{ERGON_DATA_DIR:-$HOME/.local/share/ergon}}\"\n\
         mkdir -p \"$DATA_DIR\"\n\
         echo \"Configure local binary install or run: ERGON_MODE=employee ERGON_HOST={bind_host} ERGON_PORT={port} ERGON_HUB_URL={hub_url} ERGON_HUB_PUBKEY={hub_pubkey_hex} ERGON_PAIR_TOKEN={token}\"\n"
    )
}

fn is_forbidden_network_role(req: &Request) -> bool {
    matches!(
        query_param(&req.query, "role")
            .map(|r| r.trim().to_ascii_lowercase())
            .as_deref(),
        Some("host" | "manager" | "admin")
    )
}

fn collect_management_swarms(root_data_dir: &Path, runtime_data_dir: &Path) -> Vec<Value> {
    use crate::swarm::board;
    let mut seen = std::collections::HashSet::<String>::new();
    let mut out = Vec::new();

    let mut push_swarm_dir = |dir: &Path, id: String, scope: &str, ticket_id: Option<String>| {
        if !dir.exists() || !seen.insert(id.clone()) {
            return;
        }
        let Some(meta) = board::load_meta(dir) else {
            return;
        };
        let members_map = board::load_members(dir);
        let plan = board::load_plan(dir);
        let total_workers = members_map
            .iter()
            .filter(|(n, m)| *n != "coordinator" && m.state != "killed")
            .count();
        let active_workers = members_map
            .iter()
            .filter(|(n, m)| *n != "coordinator" && m.state == "working")
            .count();
        let mut item = meta.to_json();
        item["id"] = json!(meta.swarm_id);
        item["scope"] = json!(scope);
        item["ticket_id"] = json!(ticket_id.or(meta.ticket_id));
        item["worker_count"] = json!(total_workers);
        item["active_workers"] = json!(active_workers);
        item["plan_version"] = json!(plan.version);
        item["goal"] = json!({ "title": plan.goal.title, "line": plan.goal.line });
        let members_summary: Vec<Value> = members_map
            .iter()
            .filter(|(n, _)| *n != "coordinator")
            .map(|(n, m)| {
                json!({
                    "name": n,
                    "role": m.role,
                    "state": m.state,
                    "model": m.model,
                    "workspace_mode": m.workspace_mode,
                })
            })
            .collect();
        item["members"] = json!(members_summary);
        out.push(item);
    };

    for base in [root_data_dir, runtime_data_dir] {
        let sw_dir = board::person_swarms_dir(base);
        if let Ok(entries) = std::fs::read_dir(&sw_dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    let id = entry.file_name().to_string_lossy().into_owned();
                    let scope = if id.starts_with("sw-mgmt-") {
                        "management"
                    } else {
                        "workspace"
                    };
                    push_swarm_dir(&entry.path(), id, scope, None);
                }
            }
        }
    }

    let people_dir = root_data_dir.join("people");
    if let Ok(ppl) = std::fs::read_dir(&people_dir) {
        for p_ent in ppl.flatten() {
            let sw_dir = board::person_swarms_dir(&p_ent.path());
            if let Ok(entries) = std::fs::read_dir(&sw_dir) {
                for entry in entries.flatten() {
                    if entry.path().is_dir() {
                        let id = entry.file_name().to_string_lossy().into_owned();
                        push_swarm_dir(&entry.path(), id, "employee", None);
                    }
                }
            }
        }
    }

    let t_root = root_data_dir.join("management").join("tickets");
    if let Ok(entries) = std::fs::read_dir(&t_root) {
        for entry in entries.flatten() {
            let tid = entry.file_name().to_string_lossy().into_owned();
            let sw_dir = entry.path().join("swarm");
            push_swarm_dir(&sw_dir, format!("ticket-{tid}"), "ticket", Some(tid));
        }
    }

    out.sort_by(|a, b| {
        let ta = a["updated_ms"].as_u64().unwrap_or(0);
        let tb = b["updated_ms"].as_u64().unwrap_or(0);
        tb.cmp(&ta)
    });
    out
}

/// Routes Management App (`/api/management/*`), Installer Hub (`/api/install/*`), and Reverse Tunnel WebSocket (`/api/tunnel/ws`).
#[allow(clippy::too_many_arguments)]
pub fn try_route_manage(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
    runtime: &Arc<PersonRuntime>,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> Option<std::io::Result<()>> {
    let root_cfg = &state.cfg;
    Some(match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/tunnel/ws") => {
            KEEP_ALIVE_CONN.set(false);
            let node_id = req
                .node_id
                .clone()
                .or_else(|| query_param(&req.query, "node_id"))
                .or_else(|| req.api_token.clone())
                .unwrap_or_default();
            let ts_str = req
                .hook_timestamp
                .clone()
                .or_else(|| query_param(&req.query, "ts"))
                .unwrap_or_default();
            let nonce = req
                .hook_delivery
                .clone()
                .or_else(|| query_param(&req.query, "nonce"))
                .unwrap_or_default();
            let sig = req
                .hook_signature
                .clone()
                .or_else(|| query_param(&req.query, "sig"))
                .unwrap_or_default();
            let ws_key = req
                .sec_websocket_key
                .clone()
                .or_else(|| query_param(&req.query, "ws_key"))
                .or_else(|| req.hook_delivery.clone())
                .unwrap_or_else(|| "dGhlIHNhbXBsZSBub25jZQ==".to_string());
            let e2ee_pub = req
                .e2ee_pub
                .clone()
                .or_else(|| query_param(&req.query, "e2ee_pub"));

            match crate::remote_tunnel::verify_node_ws_auth(
                &root_cfg.data_dir,
                &node_id,
                &ts_str,
                &nonce,
                &sig,
            ) {
                Ok(node) => match live::take(format!("node:{}", node.id)) {
                    Ok(_place) => crate::remote_tunnel::upgrade_and_serve_tunnel_io_with_nonce(
                        ServerTunnelIo(stream),
                        &ws_key,
                        &nonce,
                        root_cfg.data_dir.clone(),
                        node,
                        Some(state.events.clone()),
                        e2ee_pub.as_deref(),
                    ),
                    Err((status, msg)) => respond_err(stream, status, msg),
                },
                Err(msg) => respond_err(stream, 401, &msg),
            }
        }
        ("GET", "/api/management/watch") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            respond_json(stream, 200, &watch::collect(&watch_inputs(state), watch::now()))
        }
        // An admin says the recovery code is written down. The code itself never goes over HTTP.
        ("POST", "/api/management/watch/recovery-saved") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let by = principal.map(|p| p.display_name.clone()).unwrap_or_else(|| person.name.clone());
            match watch::confirm_recovery_saved(&state.cfg.data_dir, &by, watch::now()) {
                Ok(()) => respond_json(stream, 200, &watch::collect(&watch_inputs(state), watch::now())),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // An admin says the AI service's no-training setting is on. Ergon cannot see that setting, so this is their word.
        ("POST", "/api/management/watch/provider-confirmed") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let by = principal.map(|p| p.display_name.clone()).unwrap_or_else(|| person.name.clone());
            let url = state.model_cfg.lock().unwrap_or_else(|p| p.into_inner()).model_base_url.clone();
            match watch::confirm_provider_no_training(&state.cfg.data_dir, &url, &by, watch::now()) {
                Ok(()) => respond_json(stream, 200, &watch::collect(&watch_inputs(state), watch::now())),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Who joined and left, what was done, and what each new person still owes.
        ("GET", "/api/management/it/changes") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let library = state.library.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let ctx = it_desk::Ctx { root: root_cfg, auth: &state.auth, people: &state.people, library: &library, updater: Some(state.updater.clone()), tell: None };
            respond_json(stream, 200, &it_desk::status(&ctx))
        }
        // The People page asks for a joiner, leaver or restore: the same frozen checklist and single
        // approval the IT desk agent gets, parked in this admin's own decisions.
        ("POST", "/api/management/it/changes") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let library = state.library.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let ctx = it_desk::Ctx { root: root_cfg, auth: &state.auth, people: &state.people, library: &library, updater: Some(state.updater.clone()), tell: None };
            match it_desk::request(&ctx, &person.id, &root_cfg.person_config(person).data_dir, &body, "") {
                Ok(v) => respond_json(stream, 200, &v),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // One-tap sign-in: for a new person, or one who has no password and signs in by link. Never into an administrator,
        // a company (SSO) account or a working password account.
        ("POST", "/api/management/people/invite") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(user) = state.auth.list_users().into_iter().find(|u| body["user_id"] == u.id.as_str() && !u.disabled && !u.role.is_admin() && u.oidc_sub.is_none() && (u.password_hash.is_none() || u.last_login_ms.is_none())) else {
                return Some(respond_err(stream, 400, "this person signs in another way, so no link was made"));
            };
            match state.auth.mint_invite(&user.id, 7 * 86_400_000) {
                Ok((token, expires_at_ms)) => respond_json(stream, 200, &json!({"token": token, "expires_at_ms": expires_at_ms, "public_url": state.public_url})),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        // A phone-only employee cannot open Ergon until the phone is on the company network, so an admin adds it.
        ("POST", "/api/management/people/phone") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(user) = state.auth.list_users().into_iter().find(|u| !u.disabled && body["user_id"] == u.id.as_str()) else {
                return Some(respond_err(stream, 400, "employee account not found or turned off"));
            };
            match crate::tailnet::add_device(&user, body["code"].as_str().unwrap_or("")) {
                Ok(outcome) => respond_json(stream, 200, &json!({"outcome": outcome})),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Employee model keys: assigned here and nowhere else.
        ("GET", "/api/management/model-keys") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let rows: Vec<Value> = state
                .auth
                .list_users()
                .iter()
                .filter_map(|u| key_target(state, &json!({"user_id": u.id})).map(|(u, rt)| key_row(&u, &rt)))
                .collect();
            respond_json(stream, 200, &json!({"keys": rows, "company_key": state.model_cfg.lock().unwrap().api_key.is_some()}))
        }
        ("POST", "/api/management/model-keys" | "/api/management/model-keys/revoke" | "/api/management/model-keys/check") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some((user, rt)) = key_target(state, &body) else {
                return Some(respond_err(stream, 404, "employee not found"));
            };
            let dir = &rt.cfg.data_dir;
            match req.path.as_str() {
                "/api/management/model-keys/revoke" => {
                    if let Err(e) = clear_person_model_override(dir) {
                        return Some(respond_err(stream, 500, &e));
                    }
                    let _ = std::fs::remove_file(key_check_path(&rt));
                }
                "/api/management/model-keys/check" => {
                    if load_person_model_override(dir).and_then(|o| o.api_key).is_none() {
                        return Some(respond_err(stream, 400, "this employee has no key assigned"));
                    }
                    check_model_key(state, &rt);
                }
                _ => {
                    let text = |k: &str| body[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                    let Some(api_key) = text("api_key") else {
                        return Some(respond_err(stream, 400, "api_key is required"));
                    };
                    let base = text("model_base_url").map(|b| b.trim_end_matches('/').to_string());
                    if base.as_deref().is_some_and(|b| !(b.starts_with("http://") || b.starts_with("https://")) || parse_url_host_port(b).is_none()) {
                        return Some(respond_err(stream, 400, "model_base_url must be a valid http:// or https:// URL"));
                    }
                    let ov = PersonModelOverride { model_base_url: base, model_id: text("model_id"), api_key: Some(api_key) };
                    if let Err(e) = save_person_model_override(dir, &ov) {
                        return Some(respond_err(stream, 500, &e));
                    }
                    check_model_key(state, &rt);
                }
            }
            respond_json(stream, 200, &key_row(&user, &rt))
        }
        ("GET", "/api/management/security") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to inspect management security posture",
                ));
            }
            let hub_id = crate::remote_tunnel::load_or_init_hub_identity(&root_cfg.data_dir).ok();
            let boundary_mode = if state.mgmt_allow_ips.is_empty() {
                "loopback_only"
            } else {
                "allowlist"
            };
            let allowed_ips: Vec<String> = state
                .mgmt_allow_ips
                .iter()
                .map(|e| format!("{}/{}", e.network, e.prefix_len))
                .collect();
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "edition": "management",
                    "management_compiled": cfg!(feature = "management"),
                    "hub_pubkey_hex": hub_id.as_ref().map(|h| h.ed25519_pubkey_hex.as_str()),
                    "hub_fingerprint": hub_id.as_ref().map(|h| h.fingerprint.as_str()),
                    "mgmt_ip_boundary": boundary_mode,
                    "allowed_ips": allowed_ips,
                    "auth_enforced": auth_enforced,
                    "has_admin_users": state.auth.has_users(),
                    "tls_enabled": state.tls.is_some(),
                    "e2ee_enforced": true,
                    "network_host_installers_disabled": true,
                    "set_aside_notes": crate::tripwire::set_aside_for_admin(&root_cfg.data_dir, &person.id, 20),
                }),
            )
        }
        ("GET", "/api/management/swarms") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to list management swarms",
                ));
            }
            let swarms = collect_management_swarms(&root_cfg.data_dir, &runtime.cfg.data_dir);
            respond_json(stream, 200, &json!({ "ok": true, "swarms": swarms }))
        }
        ("POST", "/api/management/delegate") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to delegate operational swarms",
                ));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let objective = parsed["objective"]
                .as_str()
                .or_else(|| parsed["brief"].as_str())
                .map(str::trim)
                .unwrap_or("");
            if objective.is_empty() {
                return Some(respond_err(stream, 400, "delegation objective is required"));
            }
            let title = parsed["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| crate::tools::truncate(objective, 64));
            let scope = parsed["scope"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("company");
            let target_node_id = parsed["target_node_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let requested_model = parsed["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            static MGMT_SWARM_SEQ: AtomicU64 = AtomicU64::new(1);
            let sw_id = format!(
                "sw-mgmt-{}-{}",
                records::now_millis(),
                MGMT_SWARM_SEQ.fetch_add(1, Ordering::SeqCst)
            );
            let sw_dir = match crate::swarm::board::person_swarm_dir(&runtime.cfg.data_dir, &sw_id) {
                Ok(d) => d,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let eff_cfg = effective_cfg(state, runtime);
            let handle = match crate::swarm::scheduler::open_or_create_swarm(
                &sw_dir,
                &sw_id,
                &title,
                &person.id,
                None,
                &eff_cfg,
                &root_cfg.data_dir,
                Some(state.events.clone()),
                None,
            ) {
                Ok(h) => h,
                Err(e) => return Some(respond_err(stream, 500, &e)),
            };

            let node_note = target_node_id
                .map(|nid| format!(" (target workstation: {nid})"))
                .unwrap_or_default();
            let plan_patch = json!({
                "goal": {
                    "title": title,
                    "line": format!("[scope:{scope}]{node_note} {objective}"),
                },
                "tasks": [
                    { "id": "t-scout", "title": "Gather live fleet & workspace context", "owner": "scout", "status": "in_progress" },
                    { "id": "t-execute", "title": "Execute delegated operational workflow", "owner": "operator", "status": "pending", "depends_on": ["t-scout"] },
                    { "id": "t-verify", "title": "Cold verify outputs & audit integrity", "owner": "verifier", "status": "pending", "depends_on": ["t-execute"] },
                ],
                "threads": [
                    { "id": "main", "title": title, "channel": "main", "owner": "coordinator", "status": "active" }
                ]
            });
            if let Ok(updated_plan) =
                crate::swarm::board::update_plan_cas(&handle.swarm_dir, None, &plan_patch)
            {
                let mut st = handle.lock_state();
                st.plan = updated_plan;
            }

            let custom_workers = parsed["workers"].as_array().cloned().unwrap_or_default();
            if custom_workers.is_empty() {
                let _ = handle.add_workers(
                    "coordinator",
                    "scout",
                    &format!("Scout context for management directive [{scope}]{node_note}: {objective}. Summarize state cleanly to @operator."),
                    None,
                    Some("inherit"),
                    None,
                    None,
                    None,
                    requested_model,
                    None,
                    target_node_id,
                    Some("scout"),
                );
                let _ = handle.add_workers(
                    "coordinator",
                    "operator",
                    &format!("Carry out management directive [{scope}]{node_note}: {objective}. Coordinate with @scout and hand off verification to @verifier."),
                    None,
                    Some("share"),
                    None,
                    None,
                    None,
                    requested_model,
                    None,
                    target_node_id,
                    Some("worker"),
                );
                let _ = handle.add_workers(
                    "coordinator",
                    "verifier",
                    &format!("Cold-verify results for [{scope}]{node_note}: {objective}. Confirm evidence and edge cases before signoff."),
                    None,
                    Some("inherit"),
                    None,
                    None,
                    None,
                    requested_model,
                    None,
                    target_node_id,
                    Some("verifier"),
                );
            } else {
                for (idx, w) in custom_workers.iter().enumerate() {
                    let fallback_name = format!("worker-{}", idx + 1);
                    let w_name = w["name"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(&fallback_name);
                    let w_brief = w["brief"].as_str().unwrap_or(objective);
                    let _ = handle.add_workers(
                        "coordinator",
                        w_name,
                        w_brief,
                        None,
                        w["workspace"].as_str(),
                        None,
                        None,
                        None,
                        w["model"].as_str().or(requested_model),
                        None,
                        target_node_id,
                        w["role"].as_str(),
                    );
                }
            }

            let _ = desktop_control::record_audit_entry(
                &root_cfg.data_dir,
                &person.id,
                "admin",
                true,
                target_node_id.unwrap_or("hub"),
                &person.id,
                "management.delegate",
                &format!("Delegated swarm {sw_id} [{scope}]: {}", crate::tools::truncate(objective, 120)),
                true,
                None,
                None,
                None,
            );

            let st = handle.lock_state();
            let members: serde_json::Map<String, Value> = st
                .members
                .iter()
                .map(|(k, m)| (k.clone(), m.to_json()))
                .collect();
            let board_vals: Vec<Value> = st.board.iter().map(|m| m.to_json()).collect();
            let captures: Vec<Value> = st
                .board
                .iter()
                .flat_map(|m| m.captures.iter().map(|c| c.to_json()))
                .collect();
            let channels: Vec<Value> = st
                .channels
                .channels
                .values()
                .map(|c| c.to_json())
                .collect();
            respond_json(
                stream,
                201,
                &json!({
                    "ok": true,
                    "swarm_id": sw_id,
                    "scope": scope,
                    "target_node_id": target_node_id,
                    "swarm": st.meta.to_json(),
                    "plan": st.plan.to_json(),
                    "members": Value::Object(members),
                    "board": board_vals,
                    "captures": captures,
                    "channels": channels,
                }),
            )
        }
        ("GET", "/api/management/growth") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to inspect company growth engine",
                ));
            }
            let people = state.people.read().unwrap().people.clone();
            let bottlenecks = crate::growth_engine::load_bottlenecks(&root_cfg.data_dir)
                .into_iter()
                .map(|b| b.to_json())
                .collect::<Vec<_>>();
            let experiments = crate::growth_engine::experiments_for(&root_cfg.data_dir, &person.id)
                .into_iter()
                .map(|e| e.to_json())
                .collect::<Vec<_>>();
            let pulse =
                crate::growth_engine::institutional_pulse(&root_cfg.data_dir, &people).to_json();
            let breakthroughs = crate::playbooks::load_breakthroughs(&root_cfg.data_dir)
                .into_iter()
                .map(|b| b.to_json())
                .collect::<Vec<_>>();
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "bottlenecks": bottlenecks,
                    "experiments": experiments,
                    "pulse": pulse,
                    "breakthroughs": breakthroughs,
                }),
            )
        }
        ("POST", "/api/management/growth/bottlenecks") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to manage economic leverage bottlenecks",
                ));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            match crate::growth_engine::upsert_bottleneck(
                &root_cfg.data_dir,
                parsed["id"].as_str(),
                parsed["title"].as_str().unwrap_or(""),
                parsed["category"].as_str().unwrap_or("operations"),
                parsed["north_star_metric"].as_str().unwrap_or(""),
                parsed["unit"].as_str().unwrap_or("units"),
                parsed["baseline_value"].as_f64().unwrap_or(0.0),
                parsed["current_value"].as_f64(),
                parsed["target_value"].as_f64().unwrap_or(100.0),
                parsed["owner_role"].as_str(),
                parsed["cadence"].as_str(),
                parsed["auto_iterate"].as_bool().unwrap_or(true),
                parsed["status"].as_str(),
            ) {
                Ok(bn) => {
                    respond_json(stream, 200, &json!({ "ok": true, "bottleneck": bn.to_json() }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/management/growth/sprint") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to launch growth sprint swarms",
                ));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let bottleneck_id = parsed["bottleneck_id"].as_str().unwrap_or("").trim();
            let bn = crate::growth_engine::load_bottlenecks(&root_cfg.data_dir)
                .into_iter()
                .find(|b| b.id == bottleneck_id)
                .ok_or_else(|| format!("bottleneck '{bottleneck_id}' not found"));
            let bn = match bn {
                Ok(b) => b,
                Err(e) => return Some(respond_err(stream, 404, &e)),
            };
            let variants: Vec<String> = parsed["variants"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            let exp_title = parsed["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("{} Sprint", bn.title));
            let exp_hyp = parsed["hypothesis"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    format!(
                        "Remove the highest-friction conversion step blocking {} and test challenger assets.",
                        bn.north_star_metric
                    )
                });
            let exp = match crate::growth_engine::create_experiment(
                &root_cfg.data_dir,
                &bn.id,
                &exp_title,
                &exp_hyp,
                parsed["channel"].as_str().unwrap_or("landing_page"),
                variants,
                Some(&bn.north_star_metric),
                Some(bn.current_value),
                None,
                &person.id,
            ) {
                Ok(e) => e,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };

            static GROWTH_SWARM_SEQ: AtomicU64 = AtomicU64::new(1);
            let sw_id = format!(
                "sw-growth-{}-{}",
                records::now_millis(),
                GROWTH_SWARM_SEQ.fetch_add(1, Ordering::SeqCst)
            );
            let sw_dir = match crate::swarm::board::person_swarm_dir(&runtime.cfg.data_dir, &sw_id) {
                Ok(d) => d,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let eff_cfg = effective_cfg(state, runtime);
            let handle = match crate::swarm::scheduler::open_or_create_swarm(
                &sw_dir,
                &sw_id,
                &exp.title,
                &person.id,
                None,
                &eff_cfg,
                &root_cfg.data_dir,
                Some(state.events.clone()),
                None,
            ) {
                Ok(h) => h,
                Err(e) => return Some(respond_err(stream, 500, &e)),
            };
            let brief = crate::growth_engine::build_growth_sprint_brief(&bn, &exp);
            let plan_patch = json!({
                "goal": { "title": exp.title, "line": exp.hypothesis },
                "tasks": [
                    { "id": "t-scout", "title": "Audit funnel friction & baseline metrics", "owner": "research-scout", "status": "in_progress" },
                    { "id": "t-build", "title": "Draft challenger copy/assets in workspace", "owner": "variant-builder", "status": "pending", "depends_on": ["t-scout"] },
                    { "id": "t-critic", "title": "Score clarity & conversion lift likelihood", "owner": "conversion-critic", "status": "pending", "depends_on": ["t-build"] },
                    { "id": "t-verify", "title": "Verify citations, claims & measurement setup", "owner": "cold-verifier", "status": "pending", "depends_on": ["t-critic"] },
                ],
                "threads": [{ "id": "main", "title": exp.title, "channel": "main", "owner": "coordinator", "status": "active" }]
            });
            if let Ok(updated_plan) =
                crate::swarm::board::update_plan_cas(&handle.swarm_dir, None, &plan_patch)
            {
                let mut st = handle.lock_state();
                st.plan = updated_plan;
            }
            let req_model = parsed["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let _ = handle.add_workers(
                "coordinator",
                "research-scout",
                &brief,
                None,
                Some("inherit"),
                None,
                None,
                None,
                req_model,
                None,
                None,
                Some("scout"),
            );
            let _ = handle.add_workers(
                "coordinator",
                "variant-builder",
                &format!("Build concrete challenger variants for {} and hand off to @conversion-critic.", exp.title),
                None,
                Some("share"),
                None,
                None,
                None,
                req_model,
                None,
                None,
                Some("worker"),
            );
            let _ = handle.add_workers(
                "coordinator",
                "conversion-critic",
                &format!("Critique challenger variants against {} ({}) and select top candidates.", bn.north_star_metric, exp.hypothesis),
                None,
                Some("inherit"),
                None,
                None,
                None,
                req_model,
                None,
                None,
                Some("reviewer"),
            );
            let _ = handle.add_workers(
                "coordinator",
                "cold-verifier",
                &format!("Cold-verify assets, claims, and readiness before testing {}.", exp.title),
                None,
                Some("inherit"),
                None,
                None,
                None,
                req_model,
                None,
                None,
                Some("verifier"),
            );
            let exp = crate::growth_engine::attach_experiment_swarm(&root_cfg.data_dir, &exp.id, &sw_id)
                .unwrap_or(exp);
            let st = handle.lock_state();
            respond_json(
                stream,
                201,
                &json!({
                    "ok": true,
                    "experiment": exp.to_json(),
                    "swarm_id": sw_id,
                    "swarm": st.meta.to_json(),
                }),
            )
        }
        ("POST", path)
            if path.starts_with("/api/management/growth/experiments/")
                && path.ends_with("/outcome") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to record experiment outcomes",
                ));
            }
            let exp_id = path
                .strip_prefix("/api/management/growth/experiments/")
                .and_then(|s| s.strip_suffix("/outcome"))
                .map(percent_decode)
                .unwrap_or_default();
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let Some(metric_after) = parsed["metric_after"].as_f64() else {
                return Some(respond_err(stream, 400, "numeric metric_after is required"));
            };
            let verdict = parsed["verdict"].as_str().unwrap_or("winner");
            let promote_to_playbook = parsed["promote_to_playbook"].as_bool().unwrap_or(true);
            let deliverables: Vec<String> = parsed["deliverables"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            match crate::growth_engine::record_experiment_outcome(
                &root_cfg.data_dir,
                &exp_id,
                metric_after,
                verdict,
                deliverables,
                promote_to_playbook,
                &person.id,
                &person.name,
            ) {
                Ok(exp) => {
                    respond_json(stream, 200, &json!({ "ok": true, "experiment": exp.to_json() }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/management/context/synthesize-all") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to synthesize workspace contexts",
                ));
            }
            let ppl = state.people.read().unwrap().people.clone();
            let mut updated = 0usize;
            for p in &ppl {
                let p_cfg = root_cfg.person_config(p);
                if crate::context_synthesis::synthesize_person_context(
                    &root_cfg.data_dir,
                    &p_cfg.data_dir,
                    p,
                )
                .is_ok()
                {
                    updated += 1;
                }
            }
            respond_json(stream, 200, &json!({ "ok": true, "synthesized_count": updated }))
        }
        ("GET", "/api/management/nodes") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view management nodes",
                ));
            }
            let nodes: Vec<Value> = desktop_control::list_nodes_for(&root_cfg.data_dir, &person.id, true)
                .into_iter()
                .map(|n| {
                    let mut v = n.to_json();
                    if let Some(live) = crate::remote_tunnel::connected_node_summary(&n.id) {
                        v["remote_active"] = live["remote_active"].clone();
                        v["lease_holder"] = live["lease_holder"].clone();
                        v["latency_ms"] = live["latency_ms"].clone();
                        v["status"] = json!("online");
                        // heartbeats live in the tunnel registry, not in the stored node
                        let hb = live["last_heartbeat_ms"].as_u64().unwrap_or(0);
                        if hb > n.last_seen_ms {
                            v["last_seen_ms"] = json!(hb);
                        }
                    } else if n.pubkey_hex.is_some() {
                        v["status"] = json!("offline");
                    }
                    v
                })
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "nodes": nodes }))
        }
        ("GET", "/api/management/tickets") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view management tickets",
                ));
            }
            let tickets: Vec<Value> =
                support_tickets::list_tickets(&root_cfg.data_dir, &person.id, true)
                    .into_iter()
                    .map(|t| t.to_json())
                    .collect();
            respond_json(stream, 200, &json!({ "ok": true, "tickets": tickets }))
        }
        ("POST", path)
            if path.starts_with("/api/management/tickets/") && path.ends_with("/delegate") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to delegate tickets",
                ));
            }
            let ticket_id = path
                .strip_prefix("/api/management/tickets/")
                .and_then(|s| s.strip_suffix("/delegate"))
                .unwrap_or("")
                .trim();
            if ticket_id.is_empty() {
                return Some(respond_err(stream, 400, "ticket id is required"));
            }
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                serde_json::from_slice(&req.body).unwrap_or(json!({}))
            };
            let eff_cfg = effective_cfg(state, runtime);
            if parsed["sync"].as_bool() == Some(true) {
                match crate::ticket_solver::solve_ticket_sync(
                    &root_cfg.data_dir,
                    &eff_cfg,
                    ticket_id,
                    &person.id,
                    Some(&state.events),
                    Some(&parsed),
                ) {
                    Ok(res) => respond_json(stream, 200, &res),
                    Err((status, msg)) => respond_err(stream, status, &msg),
                }
            } else {
                match crate::ticket_solver::delegate_ticket_async(
                    root_cfg.data_dir.clone(),
                    eff_cfg,
                    ticket_id.to_string(),
                    person.id.clone(),
                    Some(state.events.clone()),
                    parsed,
                ) {
                    Ok(res) => respond_json(stream, 202, &res),
                    Err((status, msg)) => respond_err(stream, status, &msg),
                }
            }
        }
        ("GET", path)
            if path.starts_with("/api/management/tickets/") && path.ends_with("/swarm") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view ticket solver swarm",
                ));
            }
            let ticket_id = path
                .strip_prefix("/api/management/tickets/")
                .and_then(|s| s.strip_suffix("/swarm"))
                .unwrap_or("")
                .trim();
            if ticket_id.is_empty() {
                return Some(respond_err(stream, 400, "ticket id is required"));
            }
            match crate::ticket_solver::get_ticket_swarm_snapshot(&root_cfg.data_dir, ticket_id) {
                Ok(snap) => respond_json(stream, 200, &snap),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", path)
            if path.starts_with("/api/management/tickets/") && path.contains("/swarm/captures/") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view solver captures",
                ));
            }
            let rest = path.trim_start_matches("/api/management/tickets/");
            let Some((ticket_id, cap_rel)) = rest.split_once("/swarm/captures/") else {
                return Some(respond_err(stream, 404, "capture not found"));
            };
            let Some((worker, file)) = cap_rel.split_once('/') else {
                return Some(respond_err(stream, 404, "capture not found"));
            };
            if ticket_id.contains("..")
                || worker.contains("..")
                || file.contains("..")
                || worker.contains('/')
                || file.contains('/')
            {
                return Some(respond_err(stream, 400, "invalid capture path"));
            }
            let cap_path = crate::ticket_solver::swarm_dir(&root_cfg.data_dir, ticket_id)
                .join("captures")
                .join(worker)
                .join(file);
            match std::fs::read(&cap_path) {
                Ok(bytes) => respond_bytes(stream, 200, "image/png", &bytes, &[]),
                Err(_) => respond_err(stream, 404, "capture not found"),
            }
        }
        ("POST", path)
            if path.starts_with("/api/management/nodes/") && path.ends_with("/action") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to run remote node actions",
                ));
            }
            let node_id = path
                .strip_prefix("/api/management/nodes/")
                .and_then(|s| s.strip_suffix("/action"))
                .unwrap_or("")
                .trim();
            if node_id.is_empty() {
                return Some(respond_err(stream, 400, "node id is required"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(action) = parsed["action"]
                .as_str()
                .or_else(|| parsed["method"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return Some(respond_err(stream, 400, "action or method is required"));
            };

            if crate::remote_tunnel::is_node_connected(node_id) {
                let rpc_method = match action {
                    "screenshot" | "view_screen" => "screen.capture",
                    "list_windows" | "a11y_tree" => "a11y.tree",
                    "status" => "session.status",
                    "exec" | "shell" | "run" => "exec.run",
                    other => other,
                };
                let rpc_params = if parsed["params"].is_object() {
                    parsed["params"].clone()
                } else {
                    parsed.clone()
                };
                match crate::remote_tunnel::rpc_call(
                    &root_cfg.data_dir,
                    node_id,
                    rpc_method,
                    rpc_params,
                    &person.id,
                    "admin",
                    parsed["ticket_id"].as_str(),
                    12_000,
                    None,
                    None,
                ) {
                    Ok(result) => respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "node_id": node_id,
                            "action": action,
                            "via": "remote_tunnel",
                            "result": result,
                        }),
                    ),
                    Err(e) => respond_err(stream, 502, &e),
                }
            } else {
                if let Some(node) = desktop_control::get_node(&root_cfg.data_dir, node_id) {
                    let is_remote_node = node.pubkey_hex.is_some()
                        || (node.driver != "sim"
                            && !node.os.eq_ignore_ascii_case(std::env::consts::OS));
                    if is_remote_node {
                        return Some(respond_err(
                            stream,
                            503,
                            "remote workstation is offline (tunnel not connected)",
                        ));
                    }
                }
                match desktop_control::execute_desktop_action(
                    &root_cfg.data_dir,
                    &person.id,
                    true,
                    Some(node_id),
                    action,
                    &parsed,
                ) {
                    Ok(out) => respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "node_id": out.node_id,
                            "owner_person_id": out.owner_person_id,
                            "action": out.action,
                            "is_admin_remote": out.is_admin_remote,
                            "audit_seq": out.audit_seq,
                            "via": "local_driver",
                            "result": out.result,
                        }),
                    ),
                    Err(e) => respond_err(stream, e.status_code(), e.message()),
                }
            }
        }
        ("POST", path)
            if path.starts_with("/api/management/nodes/") && path.ends_with("/disconnect") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to disconnect nodes",
                ));
            }
            let node_id = path
                .strip_prefix("/api/management/nodes/")
                .and_then(|s| s.strip_suffix("/disconnect"))
                .unwrap_or("")
                .trim();
            if node_id.is_empty() {
                return Some(respond_err(stream, 400, "node id is required"));
            }
            let res = crate::remote_tunnel::disconnect_node_emergency(
                &root_cfg.data_dir,
                node_id,
                &person.id,
                Some(&state.events),
            );
            respond_json(stream, 200, &res)
        }
        ("GET", "/api/management/audit") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view management audit log",
                ));
            }
            respond_json(
                stream,
                200,
                &desktop_control::get_sessions_and_audit(&root_cfg.data_dir),
            )
        }
        ("GET", "/api/management/promotions") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view library promotions",
                ));
            }
            let mut v = load_promotions_json(&root_cfg.data_dir);
            v["ok"] = json!(true);
            respond_json(stream, 200, &v)
        }
        ("POST", path)
            if path.starts_with("/api/management/promotions/")
                && (path.ends_with("/approve") || path.ends_with("/reject")) =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to decide library promotions",
                ));
            }
            let approve = path.ends_with("/approve");
            let suffix = if approve { "/approve" } else { "/reject" };
            let promo_id = path
                .strip_prefix("/api/management/promotions/")
                .and_then(|s| s.strip_suffix(suffix))
                .unwrap_or("")
                .trim();
            if promo_id.is_empty() {
                return Some(respond_err(stream, 400, "promotion id is required"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(json!({}));
            let mut promos_doc = load_promotions_json(&root_cfg.data_dir);
            let Some(arr) = promos_doc["promotions"].as_array_mut() else {
                return Some(respond_err(stream, 404, "promotion not found"));
            };
            let Some(promo) = arr
                .iter_mut()
                .find(|p| p["id"].as_str() == Some(promo_id))
            else {
                return Some(respond_err(stream, 404, "promotion not found"));
            };
            let item_id = promo["item_id"].as_str().unwrap_or("").to_string();
            let author = promo["author_person_id"]
                .as_str()
                .or_else(|| promo["author"].as_str())
                .unwrap_or(&person.id)
                .to_string();
            let kind = promo["kind"].as_str().unwrap_or("skill").to_string();
            let desc = promo["description"].as_str().unwrap_or("").to_string();
            let content = promo["source"]
                .as_str()
                .or_else(|| promo["content"].as_str())
                .unwrap_or("")
                .to_string();
            let extra_tests = promo["tests"].as_array().cloned();
            let params: Vec<String> = promo["params"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let now_ms = records::now_millis();
            let new_status = if approve { "approved" } else { "rejected" };
            promo["status"] = json!(new_status);
            promo["decided_by"] = json!(person.id);
            promo["decided_ms"] = json!(now_ms);
            promo["resolved_by"] = json!(person.id);
            promo["resolved_ms"] = json!(now_ms);
            if let Some(reason) = parsed["reason"].as_str() {
                promo["reason"] = json!(reason);
            }
            let promo_copy = promo.clone();
            if let Err(e) = save_promotions_json(&root_cfg.data_dir, &promos_doc) {
                return Some(respond_err(stream, 500, &e));
            }

            let mut promoted_version = 1u32;
            if approve && !item_id.is_empty() && !content.is_empty() {
                let mut lib = state.library.lock().unwrap();
                if let Some(existing) = lib.get(&item_id) {
                    let next_ver = existing.version + 1;
                    if lib
                        .update_item_for_evolution(&item_id, &content, next_ver, None)
                        .is_ok()
                    {
                        promoted_version = next_ver;
                        let desc_opt = (!desc.trim().is_empty()).then_some(desc.as_str());
                        let _ = lib.update_item_meta(&item_id, desc_opt, extra_tests);
                        lib.save(&root_cfg.data_dir);
                    }
                } else {
                    let res = match kind.as_str() {
                        "tool" => lib.publish_tool(
                            &item_id,
                            &desc,
                            params,
                            content,
                            extra_tests.unwrap_or_default(),
                            Value::Null,
                            &author,
                        ),
                        _ => lib.publish_skill(&item_id, &desc, params, content, &author),
                    };
                    if let Ok(item) = res {
                        promoted_version = item.version;
                        lib.save(&root_cfg.data_dir);
                    }
                }
            }

            state.events.publish(
                "harness_updated",
                &author,
                "",
                "",
                json!({
                    "person_id": author,
                    "scope": if approve { "company" } else { "promotion_rejected" },
                    "item_id": item_id,
                    "version": promoted_version,
                    "summary": format!("Promotion {} {}", promo_id, new_status),
                    "rolled_back": false,
                }),
            );

            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "promotion": promo_copy,
                    "status": new_status,
                }),
            )
        }
        ("POST", "/api/management/installer/token") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: management console requires admin privileges"));
            }
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                Value::Null
            } else {
                serde_json::from_slice(&req.body).unwrap_or(Value::Null)
            };
            let label = parsed["label"].as_str().unwrap_or("workstation");
            let owner = match parsed.get("owner_person_id") {
                Some(value) => {
                    let Some(id) = value.as_str().map(str::trim).filter(|id| !id.is_empty()) else {
                        return Some(respond_err(stream, 400, "select an employee account"));
                    };
                    if !state.auth.list_users().iter().any(|u| !u.disabled && u.person_id == id) {
                        return Some(respond_err(stream, 400, "employee account not found or disabled"));
                    }
                    id
                }
                None => &person.id,
            };
            let expires_secs = parsed["expires_secs"].as_u64().unwrap_or(86_400);
            let target_port = employee_port_for(
                parsed["port"].as_u64().map(|p| p.clamp(1, 65535) as u16),
                state.listen_port,
            );
            let hub_id = crate::remote_tunnel::load_or_init_hub_identity(&root_cfg.data_dir).ok();
            // On a box whose hub answers only on the company network, the code also carries a
            // one-time network key for this employee, so the PC can reach the hub at all.
            let net = match crate::tailnet::login_server() {
                None => None,
                Some(server) => {
                    let Some(user) = state.auth.list_users().into_iter().find(|u| u.person_id == owner) else {
                        return Some(respond_err(stream, 400, "select an employee account"));
                    };
                    match crate::tailnet::join_key(&user) {
                        Ok(key) => Some((server, key)),
                        Err(e) => return Some(respond_err(stream, 502, &e)),
                    }
                }
            };
            match desktop_control::mint_pair_token(
                &root_cfg.data_dir,
                owner,
                &person.id,
                label,
                Some(expires_secs),
            ) {
                Ok(tok_json) => {
                    let token = tok_json["token"].as_str().unwrap_or("").to_string();
                    let (hub_url, hub_urls) = derive_hub_urls(
                        state,
                        req,
                        parsed["hub_url"].as_str().map(str::to_string),
                    );
                    let win_ready = resolve_staged_windows_exe(&root_cfg.data_dir).is_some();
                    let setup_exe_ready =
                        resolve_staged_windows_setup_exe(&root_cfg.data_dir).is_some();
                    let win_emp_exe = format!(
                        "{hub_url}/api/install/Ergon-Setup.exe?token={token}&role=employee&port={target_port}"
                    );
                    let win_emp = format!(
                        "{hub_url}/api/install/windows?token={token}&role=employee&port={target_port}"
                    );
                    let unix_emp = format!(
                        "{hub_url}/api/install/unix?token={token}&role=employee&port={target_port}"
                    );
                    let scheme = if state.tls.is_some() { "https" } else { "http" };
                    let phone_urls: Vec<String> = state
                        .local_ips
                        .iter()
                        .map(|ip| format!("{scheme}://{ip}:{}", state.listen_port))
                        .collect();
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "token": token,
                            "token_id": tok_json["token_id"],
                            "expires_ms": tok_json["expires_ms"],
                            "hub_url": hub_url,
                            "hub_urls": hub_urls,
                            "hub_pubkey_hex": hub_id.as_ref().map(|h| h.ed25519_pubkey_hex.as_str()),
                            "hub_fingerprint": hub_id.as_ref().map(|h| h.fingerprint.as_str()),
                            "employee_port": target_port,
                            "pairing_code": pairing_code(
                                &hub_url,
                                &token,
                                hub_id.as_ref().map(|h| h.ed25519_pubkey_hex.as_str()).unwrap_or(""),
                                net.as_ref().map(|(s, k)| (s.as_str(), k.as_str())),
                            ),
                            "windows_binary_ready": win_ready,
                            "windows_setup_exe_ready": setup_exe_ready,
                            "phone_urls": phone_urls,
                            "installers": {
                                "windows_employee_exe_url": win_emp_exe,
                                "windows_employee_url": win_emp,
                                "windows_employee_cmd": format!("irm \"{win_emp}\" | iex"),
                                "unix_employee_url": unix_emp,
                                "unix_employee_cmd": format!("curl -fsSL \"{unix_emp}\" | bash"),
                            }
                        }),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/install/Ergon-Setup.exe") => {
            if is_forbidden_network_role(req) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: management console installers are never served over the network",
                ));
            }
            let tok = query_param(&req.query, "token").unwrap_or_default();
            if !desktop_control::is_active_pair_token(&root_cfg.data_dir, &tok) {
                return Some(respond_err(stream, 401, "valid active installer token required"));
            }
            let Some(setup_path) = resolve_staged_windows_setup_exe(&root_cfg.data_dir) else {
                return Some(respond_err(
                    stream,
                    404,
                    "Ergon-Setup.exe is not staged on this hub (set ERGON_WINDOWS_SETUP_EXE or place Ergon-Setup.exe in data/installers/)",
                ));
            };
            let hub_pubkey_hex = crate::remote_tunnel::load_or_init_hub_identity(&root_cfg.data_dir)
                .map(|h| h.ed25519_pubkey_hex)
                .unwrap_or_default();
            let port = employee_port_for(
                query_param(&req.query, "port").and_then(|s| s.parse::<u16>().ok()),
                state.listen_port,
            );
            let phone = query_param(&req.query, "phone").as_deref() == Some("1");
            let (hub_url, _) = derive_hub_urls(state, req, query_param(&req.query, "hub"));
            match std::fs::read(&setup_path)
                .map_err(|e| format!("failed to read staged installer: {e}"))
                .and_then(|base| {
                    append_setup_trailer(
                        &base,
                        &hub_url,
                        &hub_pubkey_hex,
                        tok.trim(),
                        port,
                        phone,
                    )
                }) {
                Ok(bytes) => respond_bytes(
                    stream,
                    200,
                    "application/octet-stream",
                    &bytes,
                    &[(
                        "Content-Disposition",
                        "attachment; filename=\"Ergon-Setup.exe\"".to_string(),
                    )],
                ),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("GET", "/api/install/ergon.exe") => {
            let tok = query_param(&req.query, "token").unwrap_or_default();
            if !desktop_control::is_active_pair_token(&root_cfg.data_dir, &tok) {
                return Some(respond_err(stream, 401, "valid active installer token required"));
            }
            let Some(exe_path) = resolve_staged_windows_exe(&root_cfg.data_dir) else {
                return Some(respond_err(
                    stream,
                    404,
                    "ergon.exe binary is not staged on this hub (set ERGON_WINDOWS_BIN or place ergon.exe in data/installers/)",
                ));
            };
            match std::fs::read(&exe_path) {
                Ok(bytes) => respond_bytes(
                    stream,
                    200,
                    "application/octet-stream",
                    &bytes,
                    &[(
                        "Content-Disposition",
                        "attachment; filename=\"ergon.exe\"".to_string(),
                    )],
                ),
                Err(e) => respond_err(stream, 500, &format!("failed to read staged binary: {e}")),
            }
        }
        ("GET", "/api/install/windows") => {
            if is_forbidden_network_role(req) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: management console installers are never served over the network",
                ));
            }
            let tok = query_param(&req.query, "token").unwrap_or_default();
            if !desktop_control::is_active_pair_token(&root_cfg.data_dir, &tok) {
                return Some(respond_err(stream, 401, "valid active installer token required"));
            }
            let hub_pubkey_hex = crate::remote_tunnel::load_or_init_hub_identity(&root_cfg.data_dir)
                .map(|h| h.ed25519_pubkey_hex)
                .unwrap_or_default();
            let port = employee_port_for(
                query_param(&req.query, "port").and_then(|s| s.parse::<u16>().ok()),
                state.listen_port,
            );
            let phone = query_param(&req.query, "phone").as_deref() == Some("1");
            let (hub_url, _) = derive_hub_urls(state, req, query_param(&req.query, "hub"));
            let script = render_windows_bootstrap_ps1(
                &hub_url,
                &hub_pubkey_hex,
                tok.trim(),
                port,
                phone,
            );
            respond_bytes(
                stream,
                200,
                "text/plain; charset=utf-8",
                script.as_bytes(),
                &[(
                    "Content-Disposition",
                    "attachment; filename=\"Ergon-Install-employee.ps1\"".to_string(),
                )],
            )
        }
        ("GET", "/api/install/unix") => {
            if is_forbidden_network_role(req) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: management console installers are never served over the network",
                ));
            }
            let tok = query_param(&req.query, "token").unwrap_or_default();
            if !desktop_control::is_active_pair_token(&root_cfg.data_dir, &tok) {
                return Some(respond_err(stream, 401, "valid active installer token required"));
            }
            let hub_pubkey_hex = crate::remote_tunnel::load_or_init_hub_identity(&root_cfg.data_dir)
                .map(|h| h.ed25519_pubkey_hex)
                .unwrap_or_default();
            let port = employee_port_for(
                query_param(&req.query, "port").and_then(|s| s.parse::<u16>().ok()),
                state.listen_port,
            );
            let phone = query_param(&req.query, "phone").as_deref() == Some("1");
            let (hub_url, _) = derive_hub_urls(state, req, query_param(&req.query, "hub"));
            let script = render_unix_bootstrap_sh(
                &hub_url,
                &hub_pubkey_hex,
                tok.trim(),
                port,
                phone,
            );
            respond_bytes(
                stream,
                200,
                "text/x-shellscript; charset=utf-8",
                script.as_bytes(),
                &[(
                    "Content-Disposition",
                    "attachment; filename=\"ergon-install-employee.sh\"".to_string(),
                )],
            )
        }
        _ => return None,
    })
}

#[cfg(test)]
mod pairing_tests {
    use super::*;

    fn b64url_decode(s: &str) -> Vec<u8> {
        let val = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => panic!("not base64url: {}", c as char),
        } as u32;
        let mut out = Vec::new();
        for chunk in s.as_bytes().chunks(4) {
            let n = chunk.iter().enumerate().fold(0u32, |a, (i, c)| a | val(*c) << (18 - 6 * i as u32));
            out.push((n >> 16) as u8);
            if chunk.len() > 2 {
                out.push((n >> 8) as u8);
            }
            if chunk.len() > 3 {
                out.push(n as u8);
            }
        }
        out
    }

    #[test]
    fn pairing_code_carries_hub_token_and_key_in_one_line() {
        let key = "ab".repeat(32);
        for hub in ["http://10.0.0.5:8473", "http://hub.example.test:8473", "https://h.test"] {
            let code = pairing_code(hub, "ergd_Tok-en_123", &key, None);
            let body = code.strip_prefix("ergonpair1.").expect("prefix");
            assert!(!body.contains(['=', '+', '/', ' ', '\n']), "{code}");
            let v: Value = serde_json::from_slice(&b64url_decode(body)).expect("json");
            assert_eq!(v["v"], 1);
            assert_eq!(v["hub"], hub);
            assert_eq!(v["token"], "ergd_Tok-en_123");
            assert_eq!(v["key"], key.as_str());
            assert!(v.get("net").is_none());
        }
        let code = pairing_code("https://ergon.box.test", "ergd_x", &key, Some(("https://hs.box.test", "hskey-auth-1")));
        let v: Value = serde_json::from_slice(&b64url_decode(code.strip_prefix("ergonpair1.").unwrap())).unwrap();
        assert_eq!(v["net"], json!({"server": "https://hs.box.test", "key": "hskey-auth-1"}));
    }

    #[test]
    fn loopback_addresses_never_lead_the_hub_url_list() {
        let ordered = order_hub_urls(vec![
            "http://127.0.0.1:8473".into(),
            "http://localhost:8473".into(),
            "http://[::1]:8473".into(),
            "http://192.168.1.50:8473".into(),
            "http://100.64.0.10:8473".into(),
        ]);
        assert_eq!(ordered[0], "http://192.168.1.50:8473");
        assert_eq!(ordered[1], "http://100.64.0.10:8473");
        assert!(ordered[2..].iter().all(|u| is_loopback_hub_url(u)));
        assert_eq!(order_hub_urls(vec!["http://127.0.0.1:1".into()]), vec!["http://127.0.0.1:1".to_string()]);
    }

    #[test]
    fn employee_port_never_collides_with_the_hub_port() {
        assert_eq!(employee_port_for(None, 8473), 8787);
        assert_eq!(employee_port_for(Some(8787), 8787), 8788);
        assert_eq!(employee_port_for(None, 8787), 8788);
        assert_eq!(employee_port_for(Some(0), 8787), 8788);
        assert_eq!(employee_port_for(Some(9000), 8787), 9000);
        assert_eq!(employee_port_for(Some(8473), 8473), 8787);
    }
}
