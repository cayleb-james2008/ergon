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

fn is_manage_admin(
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
    role: &str,
    hub_url: &str,
    token: &str,
    port: u16,
    phone_access: bool,
) -> Result<Vec<u8>, String> {
    const MAGIC: &[u8; 9] = b"ERGONCFG1";
    let cfg_bytes = serde_json::to_vec(&json!({
        "role": role,
        "hub_url": hub_url.trim(),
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
    let primary = urls[0].clone();
    (primary, urls)
}

fn render_windows_bootstrap_ps1(hub_url: &str, token: &str, role: &str, port: u16, phone_access: bool) -> String {
    let is_host = role == "host";
    let role_mode = if is_host { "manager" } else { "employee" };
    let bind_host = if is_host || phone_access { "0.0.0.0" } else { "127.0.0.1" };
    let firewall_block = if is_host || phone_access {
        format!(
            "Get-NetFirewallRule -DisplayName \"Ergon Server (TCP {port})\" -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue\r\n\
             New-NetFirewallRule -DisplayName \"Ergon Server (TCP {port})\" -Direction Inbound -Action Allow -Protocol TCP -LocalPort {port} -Program $DestExe -Profile Private,Domain | Out-Null\r\n"
        )
    } else {
        String::new()
    };
    let mode_flag = if is_host { " --mode manager" } else { "" };
    let shortcut_label = if is_host { "Ergon Management Console" } else { "Ergon" };
    let agent_task_block = if is_host {
        String::new()
    } else {
        format!(
            "# Enroll identity once without storing pairing token in Task Scheduler XML\r\n\
             & $DestExe node-agent --enroll --hub \"{hub_url}\" --token \"{token}\" --data $DataDir --name $env:COMPUTERNAME\r\n\
             if ($LASTEXITCODE -ne 0) {{ throw \"ergon node-agent enrollment failed ($LASTEXITCODE)\" }}\r\n\
             Unregister-ScheduledTask -TaskName \"ErgonNodeAgent\" -Confirm:$false -ErrorAction SilentlyContinue\r\n\
             $NodeArgs = 'node-agent --hub \"{hub_url}\" --data \"' + $DataDir + '\" --name \"' + $env:COMPUTERNAME + '\" --e2ee'\r\n\
             $Action = New-ScheduledTaskAction -Execute $DestExe -Argument $NodeArgs\r\n\
             $Trigger = New-ScheduledTaskTrigger -AtLogOn\r\n\
             $Principal = New-ScheduledTaskPrincipal -UserId \"$env:USERDOMAIN\\$env:USERNAME\" -LogonType Interactive -RunLevel Highest\r\n\
             $Settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -RestartCount 999 -RestartInterval (New-TimeSpan -Minutes 1)\r\n\
             Register-ScheduledTask -TaskName \"ErgonNodeAgent\" -Action $Action -Trigger $Trigger -Principal $Principal -Settings $Settings -Force | Out-Null\r\n\
             Start-ScheduledTask -TaskName \"ErgonNodeAgent\" -ErrorAction SilentlyContinue\r\n"
        )
    };

    format!(
        "#Requires -Version 5.1\r\n\
         # Ergon One-Click Windows Installer (Role: {role})\r\n\
         $ErrorActionPreference = \"Stop\"\r\n\
         $ProgressPreference = \"SilentlyContinue\"\r\n\
         if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {{\r\n\
             $ScriptCopy = Join-Path $env:TEMP (\"Ergon-Install-\" + [Guid]::NewGuid().ToString(\"N\") + \".ps1\")\r\n\
             if ($MyInvocation.MyCommand.Path) {{ Copy-Item -LiteralPath $MyInvocation.MyCommand.Path -Destination $ScriptCopy -Force }}\r\n\
             else {{ Invoke-WebRequest -UseBasicParsing -Uri \"{hub_url}/api/install/windows?token={token}&role={role}&port={port}\" -OutFile $ScriptCopy }}\r\n\
             Start-Process powershell.exe -Verb RunAs -Wait -ArgumentList @(\"-NoProfile\",\"-ExecutionPolicy\",\"Bypass\",\"-File\",$ScriptCopy)\r\n\
             exit $LASTEXITCODE\r\n\
         }}\r\n\
         $InstallDir = \"$env:ProgramFiles\\Ergon\"\r\n\
         $DataDir = \"$env:ProgramData\\Ergon\\data\"\r\n\
         $DestExe = Join-Path $InstallDir \"ergon.exe\"\r\n\
         New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null\r\n\
         New-Item -ItemType Directory -Path $DataDir -Force | Out-Null\r\n\
         [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12\r\n\
         Write-Host \"Downloading Ergon runtime from {hub_url}...\"\r\n\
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
         $EnvLines = @(\"ERGON_DATA_DIR=$DataDir\",\"ERGON_HOST={bind_host}\",\"ERGON_PORT={port}\",\"ERGON_MODE={role_mode}\",\"ERGON_HUB_URL={hub_url}\",\"ERGON_NO_OPEN=1\")\r\n\
         [System.IO.File]::WriteAllLines((Join-Path $DataDir \"ergon.env\"), $EnvLines, (New-Object System.Text.UTF8Encoding($false)))\r\n\
         & $DestExe service install --name \"ErgonService\" --data $DataDir --host \"{bind_host}\" --port {port}{mode_flag}\r\n\
         if ($LASTEXITCODE -ne 0) {{ throw \"ergon service install failed ($LASTEXITCODE)\" }}\r\n\
         {firewall_block}\
         {agent_task_block}\
         $WshShell = New-Object -ComObject WScript.Shell\r\n\
         foreach ($ScDir in @((Join-Path $env:ProgramData \"Microsoft\\Windows\\Start Menu\\Programs\\Ergon\"), ([Environment]::GetFolderPath(\"CommonDesktopDirectory\")))) {{\r\n\
             if (-not (Test-Path -LiteralPath $ScDir)) {{ New-Item -ItemType Directory -Path $ScDir -Force | Out-Null }}\r\n\
             $sc = $WshShell.CreateShortcut((Join-Path $ScDir \"{shortcut_label}.lnk\"))\r\n\
             $sc.TargetPath = $DestExe\r\n\
             $sc.Arguments = \"--app --host 127.0.0.1 --port {port}{mode_flag}\"\r\n\
             $sc.WorkingDirectory = $InstallDir\r\n\
             $sc.Save()\r\n\
         }}\r\n\
         Start-Sleep -Seconds 2\r\n\
         try {{ $h = Invoke-WebRequest -UseBasicParsing -Uri \"http://127.0.0.1:{port}/api/health\" -TimeoutSec 5; Write-Host \"HEALTH_OK=$($h.StatusCode)\" }} catch {{ Write-Host \"HEALTH_WARN=$($_.Exception.Message)\" }}\r\n\
         Write-Host \"ERGON_INSTALL_COMPLETE role={role} url=http://127.0.0.1:{port}/\"\r\n"
    )
}

fn render_unix_bootstrap_sh(hub_url: &str, token: &str, role: &str, port: u16, phone_access: bool) -> String {
    let bind_host = if role == "host" || phone_access { "0.0.0.0" } else { "127.0.0.1" };
    let mode_val = if role == "host" { "manager" } else { "employee" };
    format!(
        "#!/usr/bin/env bash\nset -euo pipefail\n\
         echo \"Ergon setup ({role}) -> Hub: {hub_url}\"\n\
         DATA_DIR=\"${{ERGON_DATA_DIR:-$HOME/.local/share/ergon}}\"\n\
         mkdir -p \"$DATA_DIR\"\n\
         echo \"Configure local binary install or run: ERGON_MODE={mode_val} ERGON_HOST={bind_host} ERGON_PORT={port} ERGON_HUB_URL={hub_url} ERGON_PAIR_TOKEN={token}\"\n"
    )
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
                Ok(node) => crate::remote_tunnel::upgrade_and_serve_tunnel_io(
                    ServerTunnelIo(stream),
                    &ws_key,
                    root_cfg.data_dir.clone(),
                    node,
                    Some(state.events.clone()),
                    e2ee_pub.as_deref(),
                ),
                Err(msg) => respond_err(stream, 401, &msg),
            }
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
            let expires_secs = parsed["expires_secs"].as_u64().unwrap_or(86_400);
            let target_port = parsed["port"].as_u64().map(|p| p.clamp(1, 65535) as u16).unwrap_or(8787);
            match desktop_control::mint_pair_token(
                &root_cfg.data_dir,
                &person.id,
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
                    let win_host_exe = format!(
                        "{hub_url}/api/install/Ergon-Setup.exe?token={token}&role=host&port={target_port}"
                    );
                    let win_emp = format!(
                        "{hub_url}/api/install/windows?token={token}&role=employee&port={target_port}"
                    );
                    let win_host = format!(
                        "{hub_url}/api/install/windows?token={token}&role=host&port={target_port}"
                    );
                    let unix_emp = format!(
                        "{hub_url}/api/install/unix?token={token}&role=employee&port={target_port}"
                    );
                    let unix_host = format!(
                        "{hub_url}/api/install/unix?token={token}&role=host&port={target_port}"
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
                            "windows_binary_ready": win_ready,
                            "windows_setup_exe_ready": setup_exe_ready,
                            "phone_urls": phone_urls,
                            "installers": {
                                "windows_employee_exe_url": win_emp_exe,
                                "windows_host_exe_url": win_host_exe,
                                "windows_employee_url": win_emp,
                                "windows_host_url": win_host,
                                "windows_employee_cmd": format!("irm \"{win_emp}\" | iex"),
                                "windows_host_cmd": format!("irm \"{win_host}\" | iex"),
                                "unix_employee_url": unix_emp,
                                "unix_host_url": unix_host,
                                "unix_employee_cmd": format!("curl -fsSL \"{unix_emp}\" | bash"),
                                "unix_host_cmd": format!("curl -fsSL \"{unix_host}\" | bash"),
                            }
                        }),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/install/Ergon-Setup.exe") => {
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
            let role = match query_param(&req.query, "role").as_deref() {
                Some("host") | Some("manager") => "host",
                _ => "employee",
            };
            let port = query_param(&req.query, "port")
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|&p| p > 0)
                .unwrap_or(8787);
            let phone = query_param(&req.query, "phone").as_deref() != Some("0");
            let (hub_url, _) = derive_hub_urls(state, req, query_param(&req.query, "hub"));
            let filename = if role == "host" {
                "Ergon-Host-Setup.exe"
            } else {
                "Ergon-Setup.exe"
            };
            match std::fs::read(&setup_path)
                .map_err(|e| format!("failed to read staged installer: {e}"))
                .and_then(|base| {
                    append_setup_trailer(&base, role, &hub_url, tok.trim(), port, phone)
                }) {
                Ok(bytes) => respond_bytes(
                    stream,
                    200,
                    "application/octet-stream",
                    &bytes,
                    &[(
                        "Content-Disposition",
                        format!("attachment; filename=\"{filename}\""),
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
            let tok = query_param(&req.query, "token").unwrap_or_default();
            if !desktop_control::is_active_pair_token(&root_cfg.data_dir, &tok) {
                return Some(respond_err(stream, 401, "valid active installer token required"));
            }
            let role = match query_param(&req.query, "role").as_deref() {
                Some("host") | Some("manager") => "host",
                _ => "employee",
            };
            let port = query_param(&req.query, "port")
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|&p| p > 0)
                .unwrap_or(8787);
            let phone = query_param(&req.query, "phone").as_deref() != Some("0");
            let (hub_url, _) = derive_hub_urls(state, req, query_param(&req.query, "hub"));
            let script = render_windows_bootstrap_ps1(&hub_url, tok.trim(), role, port, phone);
            respond_bytes(
                stream,
                200,
                "text/plain; charset=utf-8",
                script.as_bytes(),
                &[(
                    "Content-Disposition",
                    format!("attachment; filename=\"Ergon-Install-{role}.ps1\""),
                )],
            )
        }
        ("GET", "/api/install/unix") => {
            let tok = query_param(&req.query, "token").unwrap_or_default();
            if !desktop_control::is_active_pair_token(&root_cfg.data_dir, &tok) {
                return Some(respond_err(stream, 401, "valid active installer token required"));
            }
            let role = match query_param(&req.query, "role").as_deref() {
                Some("host") | Some("manager") => "host",
                _ => "employee",
            };
            let port = query_param(&req.query, "port")
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|&p| p > 0)
                .unwrap_or(8787);
            let phone = query_param(&req.query, "phone").as_deref() != Some("0");
            let (hub_url, _) = derive_hub_urls(state, req, query_param(&req.query, "hub"));
            let script = render_unix_bootstrap_sh(&hub_url, tok.trim(), role, port, phone);
            respond_bytes(
                stream,
                200,
                "text/x-shellscript; charset=utf-8",
                script.as_bytes(),
                &[(
                    "Content-Disposition",
                    format!("attachment; filename=\"ergon-install-{role}.sh\""),
                )],
            )
        }
        _ => return None,
    })
}
