//! Ergon binary: bind, serve, and optionally open a chromeless desktop app
//! window (Chromium `--app=` on Linux, Edge/Chrome `--app=` on Windows).
//!
//! Configuration via flags or env:
//!   --version / -V          Print version and exit
//!   --help / -h             Print usage and exit
//!   --app / --open          Open chromeless desktop app window
//!   --no-open               Headless/server mode (never open a window)
//!   --host <HOST>           Bind host (default ERGON_HOST or 127.0.0.1)
//!   --port <PORT>           Bind port (default ERGON_PORT or 8787)
//!   ERGON_DATA_DIR, ERGON_WORKSPACE, ERGON_MODEL_BASE_URL,
//!   ERGON_MODEL_ID, ERGON_MODEL_API_KEY, ERGON_NO_OPEN, ERGON_OPEN,
//!   ERGON_DISABLE_SCHEDULER, ERGON_SCHEDULER_TICK_MS.

use std::net::TcpListener;
use std::process::{Command, Stdio};

#[derive(Debug, Default, PartialEq, Eq)]
struct CliOpts {
    show_version: bool,
    show_help: bool,
    force_open: bool,
    no_open: bool,
    tls: bool,
    tls_cert: Option<String>,
    tls_key: Option<String>,
    tls_init_mode: bool,
    tls_sans: Option<String>,
    user_mode: bool,
    user_action: Option<String>,
    user_target: Option<String>,
    user_password: Option<String>,
    user_role: Option<String>,
    user_name: Option<String>,
    user_email: Option<String>,
    verify_mode: bool,
    verify_target: Option<String>,
    verify_workspace: Option<String>,
    export_handoff_mode: bool,
    export_out: Option<String>,
    export_title: Option<String>,
    export_force: bool,
    backup_mode: bool,
    restore_mode: bool,
    restore_archive: Option<String>,
    data_dir: Option<String>,
    backup_offsite: Option<String>,
    backup_keep: Option<usize>,
    diagnostics_mode: bool,
    healthcheck_mode: bool,
    recovery_code_mode: bool,
    test_crash: bool,
    service_mode: bool,
    service_action: Option<String>,
    service_name: Option<String>,
    service_format: Option<String>,
    service_system: bool,
    pair_desktop_mode: bool,
    pair_server: Option<String>,
    pair_token: Option<String>,
    pair_name: Option<String>,
    node_agent_mode: bool,
    node_hub: Option<String>,
    node_hub_pubkey: Option<String>,
    node_e2ee: bool,
    node_once: bool,
    node_enroll: bool,
    app_mode: Option<String>,
    json_output: bool,
    host: Option<String>,
    port: Option<u16>,
}

fn parse_cli_args(args: &[String]) -> CliOpts {
    let mut opts = CliOpts::default();
    let mut i = 0;
    while i < args.len() {
        let no_subcmd = !opts.verify_mode
            && !opts.export_handoff_mode
            && !opts.backup_mode
            && !opts.restore_mode
            && !opts.diagnostics_mode
            && !opts.healthcheck_mode
            && !opts.recovery_code_mode
            && !opts.service_mode
            && !opts.user_mode
            && !opts.tls_init_mode
            && !opts.pair_desktop_mode
            && !opts.node_agent_mode;
        match args[i].as_str() {
            "--version" | "-V" => opts.show_version = true,
            "--help" | "-h" => opts.show_help = true,
            "--app" | "--open" => opts.force_open = true,
            "--no-open" => opts.no_open = true,
            "--tls" => opts.tls = true,
            "--json" => opts.json_output = true,
            "--force" => opts.export_force = true,
            "--test-crash" => opts.test_crash = true,
            "--system" => opts.service_system = true,
            "--e2ee" => opts.node_e2ee = true,
            "--once" => opts.node_once = true,
            "--enroll" => opts.node_enroll = true,
            "verify" if no_subcmd => opts.verify_mode = true,
            "export-handoff" if no_subcmd => opts.export_handoff_mode = true,
            "backup" if no_subcmd => opts.backup_mode = true,
            "restore" if no_subcmd => opts.restore_mode = true,
            "diagnostics" if no_subcmd => opts.diagnostics_mode = true,
            "healthcheck" if no_subcmd => opts.healthcheck_mode = true,
            "recovery-code" if no_subcmd => opts.recovery_code_mode = true,
            "service" if no_subcmd => opts.service_mode = true,
            "user" if no_subcmd => opts.user_mode = true,
            "pair-desktop" if no_subcmd => opts.pair_desktop_mode = true,
            "node-agent" if no_subcmd => opts.node_agent_mode = true,
            "tls" if no_subcmd => {
                if args.get(i + 1).map(String::as_str) == Some("init") {
                    opts.tls_init_mode = true;
                    i += 1;
                }
            }
            "--tls-cert" => {
                if let Some(v) = args.get(i + 1) {
                    opts.tls_cert = Some(v.clone());
                    opts.tls = true;
                    i += 1;
                }
            }
            "--tls-key" => {
                if let Some(v) = args.get(i + 1) {
                    opts.tls_key = Some(v.clone());
                    opts.tls = true;
                    i += 1;
                }
            }
            "--sans" => {
                if let Some(v) = args.get(i + 1) {
                    opts.tls_sans = Some(v.clone());
                    i += 1;
                }
            }
            "--password" => {
                if let Some(v) = args.get(i + 1) {
                    opts.user_password = Some(v.clone());
                    i += 1;
                }
            }
            "--role" => {
                if let Some(v) = args.get(i + 1) {
                    opts.user_role = Some(v.clone());
                    i += 1;
                }
            }
            "--email" => {
                if let Some(v) = args.get(i + 1) {
                    opts.user_email = Some(v.clone());
                    i += 1;
                }
            }
            "--workspace" => {
                if let Some(v) = args.get(i + 1) {
                    opts.verify_workspace = Some(v.clone());
                    i += 1;
                }
            }
            "--name" => {
                if let Some(v) = args.get(i + 1) {
                    if opts.user_mode {
                        opts.user_name = Some(v.clone());
                    } else if opts.pair_desktop_mode || opts.node_agent_mode {
                        opts.pair_name = Some(v.clone());
                    } else {
                        opts.service_name = Some(v.clone());
                    }
                    i += 1;
                }
            }
            "--server" => {
                if let Some(v) = args.get(i + 1) {
                    opts.pair_server = Some(v.clone());
                    i += 1;
                }
            }
            "--hub" => {
                if let Some(v) = args.get(i + 1) {
                    opts.node_hub = Some(v.clone());
                    i += 1;
                }
            }
            "--hub-pubkey" => {
                if let Some(v) = args.get(i + 1) {
                    opts.node_hub_pubkey = Some(v.clone());
                    i += 1;
                }
            }
            "--mode" => {
                if let Some(v) = args.get(i + 1) {
                    opts.app_mode = Some(v.clone());
                    i += 1;
                }
            }
            "--token" => {
                if let Some(v) = args.get(i + 1) {
                    opts.pair_token = Some(v.clone());
                    i += 1;
                }
            }
            "--format" => {
                if let Some(v) = args.get(i + 1) {
                    opts.service_format = Some(v.clone());
                    i += 1;
                }
            }
            "--data" => {
                if let Some(v) = args.get(i + 1) {
                    opts.data_dir = Some(v.clone());
                    i += 1;
                }
            }
            "--out" => {
                if let Some(v) = args.get(i + 1) {
                    opts.export_out = Some(v.clone());
                    i += 1;
                }
            }
            "--offsite" => {
                if let Some(v) = args.get(i + 1) {
                    opts.backup_offsite = Some(v.clone());
                    i += 1;
                }
            }
            "--keep" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
                    opts.backup_keep = Some(v);
                    i += 1;
                }
            }
            "--title" => {
                if let Some(v) = args.get(i + 1) {
                    opts.export_title = Some(v.clone());
                    i += 1;
                }
            }
            "--host" => {
                if let Some(v) = args.get(i + 1) {
                    opts.host = Some(v.clone());
                    i += 1;
                }
            }
            "--port" => {
                if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<u16>().ok()) {
                    opts.port = Some(v);
                    i += 1;
                }
            }
            other => {
                if let Some(v) = other.strip_prefix("--host=") {
                    if !v.is_empty() {
                        opts.host = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--port=").and_then(|s| s.parse::<u16>().ok()) {
                    opts.port = Some(v);
                } else if let Some(v) = other.strip_prefix("--tls-cert=") {
                    if !v.is_empty() {
                        opts.tls_cert = Some(v.to_string());
                        opts.tls = true;
                    }
                } else if let Some(v) = other.strip_prefix("--tls-key=") {
                    if !v.is_empty() {
                        opts.tls_key = Some(v.to_string());
                        opts.tls = true;
                    }
                } else if let Some(v) = other.strip_prefix("--sans=") {
                    if !v.is_empty() {
                        opts.tls_sans = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--password=") {
                    opts.user_password = Some(v.to_string());
                } else if let Some(v) = other.strip_prefix("--role=") {
                    if !v.is_empty() {
                        opts.user_role = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--email=") {
                    if !v.is_empty() {
                        opts.user_email = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--data=") {
                    if !v.is_empty() {
                        opts.data_dir = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--workspace=") {
                    if !v.is_empty() {
                        opts.verify_workspace = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--name=") {
                    if !v.is_empty() {
                        if opts.user_mode {
                            opts.user_name = Some(v.to_string());
                        } else if opts.pair_desktop_mode || opts.node_agent_mode {
                            opts.pair_name = Some(v.to_string());
                        } else {
                            opts.service_name = Some(v.to_string());
                        }
                    }
                } else if let Some(v) = other.strip_prefix("--server=") {
                    if !v.is_empty() {
                        opts.pair_server = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--hub=") {
                    if !v.is_empty() {
                        opts.node_hub = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--hub-pubkey=") {
                    if !v.is_empty() {
                        opts.node_hub_pubkey = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--mode=") {
                    if !v.is_empty() {
                        opts.app_mode = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--token=") {
                    if !v.is_empty() {
                        opts.pair_token = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--format=") {
                    if !v.is_empty() {
                        opts.service_format = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--out=") {
                    if !v.is_empty() {
                        opts.export_out = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--offsite=") {
                    if !v.is_empty() {
                        opts.backup_offsite = Some(v.to_string());
                    }
                } else if let Some(v) = other.strip_prefix("--keep=").and_then(|s| s.parse::<usize>().ok()) {
                    opts.backup_keep = Some(v);
                } else if let Some(v) = other.strip_prefix("--title=") {
                    if !v.is_empty() {
                        opts.export_title = Some(v.to_string());
                    }
                } else if opts.user_mode && !other.starts_with('-') {
                    if opts.user_action.is_none() {
                        opts.user_action = Some(other.to_string());
                    } else if opts.user_target.is_none() {
                        opts.user_target = Some(other.to_string());
                    } else if opts.user_password.is_none() {
                        opts.user_password = Some(other.to_string());
                    }
                } else if opts.verify_mode && !other.starts_with('-') && opts.verify_target.is_none() {
                    opts.verify_target = Some(other.to_string());
                } else if opts.restore_mode
                    && !other.starts_with('-')
                    && opts.restore_archive.is_none()
                {
                    opts.restore_archive = Some(other.to_string());
                } else if (opts.export_handoff_mode || opts.backup_mode || opts.diagnostics_mode)
                    && !other.starts_with('-')
                    && opts.export_out.is_none()
                {
                    opts.export_out = Some(other.to_string());
                } else if opts.service_mode && !other.starts_with('-') && opts.service_action.is_none()
                {
                    opts.service_action = Some(other.to_string());
                }
            }
        }
        i += 1;
    }
    opts
}

fn env_truthy(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .map(|v| {
            let low = v.trim().to_ascii_lowercase();
            matches!(low.as_str(), "1" | "true" | "yes" | "on")
        })
        .unwrap_or(false)
}

fn should_open_desktop_window(
    opts: &CliOpts,
    env_no_open: bool,
    env_force_open: bool,
    env_ci: bool,
    env_invocation_id: bool,
    has_display: bool,
) -> bool {
    if opts.no_open || env_no_open || env_ci || !has_display {
        return false;
    }
    if opts.force_open || env_force_open {
        return true;
    }
    !env_invocation_id
}

fn desktop_url_for_bind(host: &str, port: u16, tls: bool) -> String {
    let scheme = if tls { "https" } else { "http" };
    let trimmed = host.trim();
    let connect_host = match trimmed {
        "" | "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
        h if h.contains(':') && !h.starts_with('[') => return format!("{scheme}://[{h}]:{port}/"),
        h => h,
    };
    format!("{scheme}://{connect_host}:{port}/")
}

fn desktop_url_for_mode(host: &str, port: u16, tls: bool, app_mode: Option<&str>) -> String {
    let base = desktop_url_for_bind(host, port, tls);
    if cfg!(feature = "management")
        && (app_mode == Some("manager")
            || (app_mode.is_none() && std::env::var("ERGON_MODE").ok().as_deref() == Some("manager")))
    {
        format!("{base}manage")
    } else {
        base
    }
}

#[cfg(target_os = "windows")]
fn has_desktop_display() -> bool {
    true
}

#[cfg(target_os = "macos")]
fn has_desktop_display() -> bool {
    true
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn has_desktop_display() -> bool {
    std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn spawn_detached(program: &str, args: &[String]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

#[cfg(target_os = "windows")]
fn launch_chromeless_window(url: &str) {
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            let desktop_exe = dir.join("ergon-desktop.exe");
            if desktop_exe.is_file()
                && spawn_detached(
                    &desktop_exe.to_string_lossy(),
                    &["--url".to_string(), url.to_string()],
                )
            {
                return;
            }
        }
    }

    let app_arg = format!("--app={url}");
    let app_args = vec![app_arg, "--new-window".to_string()];

    let mut candidates: Vec<String> = vec![
        "msedge.exe".to_string(),
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".to_string(),
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe".to_string(),
        "chrome.exe".to_string(),
        r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe".to_string(),
        "brave.exe".to_string(),
    ];
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(format!(r"{local_app}\Google\Chrome\Application\chrome.exe"));
        candidates.push(format!(r"{local_app}\Microsoft\Edge\Application\msedge.exe"));
    }
    for bin in &candidates {
        if spawn_detached(bin, &app_args) {
            return;
        }
    }
    let _ = spawn_detached(
        "cmd",
        &[
            "/C".to_string(),
            "start".to_string(),
            String::new(),
            url.to_string(),
        ],
    );
}

#[cfg(target_os = "macos")]
fn launch_chromeless_window(url: &str) {
    let app_args = vec![format!("--app={url}"), "--new-window".to_string()];
    for bin in [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    ] {
        if spawn_detached(bin, &app_args) {
            return;
        }
    }
    let _ = spawn_detached("open", &[url.to_string()]);
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn launch_chromeless_window(url: &str) {
    let app_args = vec![
        format!("--app={url}"),
        "--class=ergon".to_string(),
        "--new-window".to_string(),
    ];
    for bin in [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
        "brave",
        "brave-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
    ] {
        if spawn_detached(bin, &app_args) {
            return;
        }
    }
    let _ = spawn_detached("xdg-open", &[url.to_string()]);
}

fn maybe_open_desktop_window(opts: &CliOpts, host: &str, port: u16, tls: bool) {
    let env_no_open = std::env::var_os("ERGON_NO_OPEN").is_some_and(|v| {
        let s = v.to_string_lossy().trim().to_ascii_lowercase();
        !s.is_empty() && s != "0" && s != "false"
    });
    let env_force_open = env_truthy("ERGON_OPEN");
    let env_ci = std::env::var_os("CI").is_some();
    let env_invocation_id = std::env::var_os("INVOCATION_ID").is_some();
    let has_display = has_desktop_display();
    if !should_open_desktop_window(
        opts,
        env_no_open,
        env_force_open,
        env_ci,
        env_invocation_id,
        has_display,
    ) {
        return;
    }
    let url = desktop_url_for_mode(host, port, tls, opts.app_mode.as_deref());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        launch_chromeless_window(&url);
    });
}

#[cold]
fn run_export_handoff_cli(opts: &CliOpts) -> i32 {
    let cfg = ergon_rs::Config::from_env();
    let people = ergon_rs::PeopleState::load(&cfg);
    let person = people.active_person();
    let mut p_cfg = cfg.person_config(&person);
    if let Some(ws) = &opts.verify_workspace {
        p_cfg.workspace_dir = std::path::PathBuf::from(ws);
    }
    let policy = ergon_rs::load_workspace_policy(&p_cfg.data_dir);
    let security = ergon_rs::tripwire::audit_section(&cfg.data_dir, &person.id);
    let title = opts.export_title.as_deref().unwrap_or("Client Handoff");
    let summary_md = ergon_rs::server::build_handoff_summary_markdown(&p_cfg, &person, title);

    match ergon_rs::audit_bundle::build_handoff_bundle_zip(
        &p_cfg,
        &person,
        title,
        &summary_md,
        &security,
        &policy,
        opts.export_force,
    ) {
        Err(blocked) => {
            if opts.json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&blocked.to_json()).unwrap_or_default()
                );
            } else {
                eprintln!(
                    "ergon export-handoff: BLOCKED by {} policy ({} finding(s))",
                    blocked.policy.label, blocked.scan.leak_count
                );
                for f in &blocked.scan.findings {
                    eprintln!("  {}:L{} [{}] {}", f.file, f.line, f.kind, f.fix);
                }
                eprintln!("Fix the findings above or pass --force to export anyway.");
            }
            1
        }
        Ok(res) => {
            let out_arg = opts
                .export_out
                .as_deref()
                .unwrap_or("ergon-client-handoff.zip");
            let out_path = std::path::Path::new(out_arg);
            let is_zip = out_arg.to_ascii_lowercase().ends_with(".zip");
            if is_zip {
                if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        eprintln!("ergon export-handoff: cannot create {}: {e}", parent.display());
                        return 2;
                    }
                }
                if let Err(e) = std::fs::write(out_path, &res.zip_bytes) {
                    eprintln!("ergon export-handoff: cannot write {}: {e}", out_path.display());
                    return 2;
                }
            } else {
                if let Err(e) = std::fs::create_dir_all(out_path) {
                    eprintln!("ergon export-handoff: cannot create {}: {e}", out_path.display());
                    return 2;
                }
                for (name, bytes) in [
                    ("CLIENT_SUMMARY.md", res.summary_md.as_bytes()),
                    ("audit_bundle.json", res.audit_bundle_bytes.as_slice()),
                    ("VERIFY.txt", res.verify_txt.as_bytes()),
                    ("SHA256SUMS", res.sha256sums.as_bytes()),
                ] {
                    if let Err(e) = std::fs::write(out_path.join(name), bytes) {
                        eprintln!("ergon export-handoff: cannot write {name}: {e}");
                        return 2;
                    }
                }
            }
            if opts.json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "mode": if is_zip { "zip" } else { "dir" },
                        "output": out_arg,
                        "sha256": res.sha256,
                        "zip_bytes": res.zip_bytes.len(),
                        "policy": policy.profile,
                        "scan": res.scan.to_json(),
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "ergon export-handoff: PASS -> {} ({} bytes, sha256:{}, leaks:{})",
                    out_arg,
                    res.zip_bytes.len(),
                    &res.sha256[..12.min(res.sha256.len())],
                    res.scan.leak_count
                );
            }
            0
        }
    }
}

fn load_cli_config(opts: &CliOpts) -> ergon_rs::Config {
    if let Some(dir) = &opts.data_dir {
        // `--data` must also drive the saved model config (`config.json`, vault)
        // that `Config::from_env` reads from `ERGON_DATA_DIR`. Set once at CLI
        // startup, before any other threads exist.
        std::env::set_var("ERGON_DATA_DIR", dir);
    }
    let mut cfg = ergon_rs::Config::from_env();
    if let Some(dir) = &opts.data_dir {
        let data_dir = std::path::PathBuf::from(dir);
        if std::env::var_os("ERGON_WORKSPACE").is_none() {
            cfg.workspace_dir = data_dir.join("workspace");
        }
        cfg.memory_path = data_dir.join("memory.md");
        cfg.data_dir = data_dir;
    }
    cfg
}

#[cold]
fn run_pair_desktop_cli(opts: &CliOpts) -> i32 {
    let Some(server) = opts.pair_server.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        eprintln!("ergon pair-desktop: --server <url> is required");
        return 2;
    };
    let Some(token) = opts.pair_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        eprintln!("ergon pair-desktop: --token <ergd_...> is required");
        return 2;
    };
    let workstation_name = opts
        .pair_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| std::env::var("COMPUTERNAME").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| format!("{}-workstation", std::env::consts::OS));
    let url = format!("{}/api/desktop/pair", server.trim_end_matches('/'));
    let body = serde_json::json!({
        "token": token,
        "name": workstation_name,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
    });
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(5))
        .timeout(std::time::Duration::from_secs(10))
        .build();
    match agent
        .post(&url)
        .set("Content-Type", "application/json")
        .send_json(body)
    {
        Ok(resp) => {
            let v: serde_json::Value = resp.into_json().unwrap_or_else(|_| serde_json::json!({"ok": true}));
            if opts.json_output {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                println!(
                    "ergon pair-desktop: paired node '{}' ({}) for {}",
                    v["node"]["name"].as_str().unwrap_or(&workstation_name),
                    v["node"]["id"].as_str().unwrap_or(""),
                    v["node"]["owner_person_id"].as_str().unwrap_or("")
                );
            }
            0
        }
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            if opts.json_output {
                println!("{}", serde_json::json!({"ok": false, "status": code, "error": text}));
            } else {
                eprintln!("ergon pair-desktop: server returned HTTP {code}: {text}");
            }
            1
        }
        Err(ureq::Error::Transport(t)) => {
            let msg = format!("connection error: {}", t.kind());
            if opts.json_output {
                println!("{}", serde_json::json!({"ok": false, "error": msg}));
            } else {
                eprintln!("ergon pair-desktop: {msg}");
            }
            1
        }
    }
}

#[cold]
fn run_node_agent_cli(opts: &CliOpts) -> i32 {
    // Taken now: once an update has replaced this file, the system no longer names it.
    let exe = std::env::current_exe().ok();
    let data_dir = resolve_cli_data_dir(opts);
    let existing_hub = ergon_rs::remote_tunnel::NodeIdentity::load(&data_dir).map(|i| i.hub_url);
    let hub_url = opts
        .node_hub
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var("ERGON_HUB_URL")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .or(existing_hub);
    let Some(hub) = hub_url else {
        eprintln!("ergon node-agent: --hub <url> is required on first enrollment");
        return 2;
    };
    let workstation_name = opts
        .pair_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| std::env::var("COMPUTERNAME").ok().filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| format!("{}-workstation", std::env::consts::OS));
    let pinned_hub = opts
        .node_hub_pubkey
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var("ERGON_HUB_PUBKEY")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });
    if opts.node_enroll {
        match ergon_rs::remote_tunnel::enroll_or_load_identity_pinned(
            &data_dir,
            &hub,
            opts.pair_token.as_deref(),
            &workstation_name,
            pinned_hub.as_deref(),
        ) {
            Ok(id) => {
                if opts.json_output {
                    println!(
                        "{}",
                        serde_json::json!({
                            "ok": true,
                            "node_id": id.node_id,
                            "hub_url": id.hub_url,
                            "hub_pubkey_hex": id.hub_pubkey_hex,
                            "name": id.name,
                        })
                    );
                } else {
                    println!("ergon node-agent: enrolled '{}' ({})", id.name, id.node_id);
                }
                return 0;
            }
            Err(e) => {
                eprintln!("ergon node-agent --enroll: {e}");
                return 1;
            }
        }
    }
    let stop_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    ergon_rs::server::install_shutdown_handlers();
    let stop_watch = stop_flag.clone();
    std::thread::spawn(move || {
        while !ergon_rs::server::shutdown_requested() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        stop_watch.store(true, std::sync::atomic::Ordering::Release);
    });
    match ergon_rs::remote_tunnel::run_node_agent_loop_pinned(
        &data_dir,
        &hub,
        opts.pair_token.as_deref(),
        &workstation_name,
        pinned_hub.as_deref(),
        opts.node_e2ee,
        opts.node_once,
        stop_flag,
    ) {
        Ok(()) => {
            if opts.json_output {
                println!(
                    "{}",
                    serde_json::json!({"ok": true, "hub": hub, "name": workstation_name})
                );
            }
            // This PC's Ergon has moved on to a newer version: start over as that one.
            match exe.filter(|_| ergon_rs::update_rings::restart_wanted()) {
                Some(exe) => ergon_rs::update::restart_node_agent(&exe, &std::env::args().skip(1).collect::<Vec<_>>()),
                None => 0,
            }
        }
        Err(e) => {
            if opts.json_output {
                println!("{}", serde_json::json!({"ok": false, "error": e}));
            } else {
                eprintln!("ergon node-agent: {e}");
            }
            1
        }
    }
}

#[cold]
fn run_diagnostics_cli(opts: &CliOpts) -> i32 {
    let cfg = load_cli_config(opts);
    ergon_rs::logging::init(&cfg.data_dir);
    ergon_rs::logging::info("ergon::diagnostics", "generating IT diagnostic bundle via CLI");
    let scheduler_enabled = !ergon_rs::scheduler::is_scheduler_disabled_by_env();
    let res = match ergon_rs::logging::build_diagnostic_bundle_zip(&cfg, 0, scheduler_enabled, None) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("ergon diagnostics: failed to build bundle: {e}");
            return 2;
        }
    };
    let out_arg = opts.export_out.clone().unwrap_or_else(|| res.filename.clone());
    let out_path = std::path::Path::new(&out_arg);
    if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(e) = std::fs::create_dir_all(parent) {
            eprintln!("ergon diagnostics: cannot create {}: {e}", parent.display());
            return 2;
        }
    }
    if let Err(e) = std::fs::write(out_path, &res.zip_bytes) {
        eprintln!("ergon diagnostics: cannot write {}: {e}", out_path.display());
        return 2;
    }
    if opts.json_output {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "output": out_arg,
                "sha256": res.sha256,
                "zip_bytes": res.zip_bytes.len(),
                "log_files": res.log_files,
                "crash_reports": res.crash_reports,
                "security_events": res.security_events,
            }))
            .unwrap_or_default()
        );
    } else {
        println!(
            "ergon diagnostics: PASS -> {} ({} bytes, sha256:{}, logs:{}, crashes:{}, security_events:{})",
            out_arg,
            res.zip_bytes.len(),
            &res.sha256[..12.min(res.sha256.len())],
            res.log_files,
            res.crash_reports,
            res.security_events
        );
    }
    0
}

#[cold]
fn run_user_cli(opts: &CliOpts) -> i32 {
    let cfg = load_cli_config(opts);
    if let Err(e) = cfg.ensure_dirs() {
        eprintln!("ergon user: cannot initialize data directory: {e}");
        return 1;
    }
    let people = std::sync::RwLock::new(ergon_rs::PeopleState::load(&cfg));
    let auth = ergon_rs::auth::AuthStore::load(&cfg.data_dir);
    let action = opts.user_action.as_deref().unwrap_or("list");
    match action {
        "list" => {
            let users = auth.list_users_public();
            if opts.json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({ "users": users }))
                        .unwrap_or_default()
                );
            } else if users.is_empty() {
                println!("No local user accounts configured yet.");
            } else {
                for u in &users {
                    println!(
                        "{}\t{}\t{}\tworkspace={}",
                        u["username"].as_str().unwrap_or(""),
                        u["role"].as_str().unwrap_or(""),
                        u["display_name"].as_str().unwrap_or(""),
                        u["person_id"].as_str().unwrap_or(""),
                    );
                }
            }
            0
        }
        "add" => {
            let Some(username) = opts.user_target.as_deref() else {
                eprintln!("usage: ergon user add <USERNAME> --password <PASS> [--role admin|pm|ae|office|installer|member] [--name NAME] [--email EMAIL]");
                return 2;
            };
            let password = opts
                .user_password
                .clone()
                .or_else(|| std::env::var("ERGON_USER_PASSWORD").ok())
                .unwrap_or_default();
            if password.is_empty() {
                eprintln!("ergon user add: pass --password <PASS> or set ERGON_USER_PASSWORD");
                return 2;
            }
            let default_role = if auth.has_users() { "member" } else { "admin" };
            let role = opts.user_role.as_deref().unwrap_or(default_role);
            match auth.create_user(
                username,
                &password,
                role,
                opts.user_name.as_deref(),
                opts.user_email.as_deref(),
                &people,
                &cfg,
            ) {
                Ok(user) => {
                    if opts.json_output {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "ok": true,
                                "user": user.to_public_json()
                            }))
                            .unwrap_or_default()
                        );
                    } else {
                        println!(
                            "Created user '{}' (role={}, workspace={})",
                            user.username,
                            user.role.as_str(),
                            user.person_id
                        );
                    }
                    0
                }
                Err((_, msg)) => {
                    eprintln!("ergon user add: {msg}");
                    1
                }
            }
        }
        "passwd" => {
            let Some(username) = opts.user_target.as_deref() else {
                eprintln!("usage: ergon user passwd <USERNAME> --password <NEW_PASS>");
                return 2;
            };
            let password = opts
                .user_password
                .clone()
                .or_else(|| std::env::var("ERGON_USER_PASSWORD").ok())
                .unwrap_or_default();
            if password.is_empty() {
                eprintln!("ergon user passwd: pass --password <NEW_PASS> or set ERGON_USER_PASSWORD");
                return 2;
            }
            match auth.set_password_cli(username, &password) {
                Ok(user) => {
                    if opts.json_output {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "ok": true,
                                "user": user.to_public_json()
                            }))
                            .unwrap_or_default()
                        );
                    } else {
                        println!("Updated password for '{}' (existing sessions revoked).", user.username);
                    }
                    0
                }
                Err(msg) => {
                    eprintln!("ergon user passwd: {msg}");
                    1
                }
            }
        }
        other => {
            eprintln!("ergon user: unknown subcommand '{other}' (expected add, passwd, or list)");
            2
        }
    }
}

#[cold]
fn run_healthcheck_cli(opts: &CliOpts) -> i32 {
    use std::io::{Read as _, Write as _};
    let port: u16 = opts
        .port
        .or_else(|| std::env::var("ERGON_PORT").ok().and_then(|p| p.parse().ok()))
        .unwrap_or(8787);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let timeout = std::time::Duration::from_secs(3);
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&addr, timeout) else {
        eprintln!("ergon healthcheck: failed connecting to 127.0.0.1:{port}");
        return 1;
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let req = format!(
        "GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).is_err() {
        eprintln!("ergon healthcheck: write failed");
        return 1;
    }
    let mut buf = [0u8; 512];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => {
            eprintln!("ergon healthcheck: empty response from 127.0.0.1:{port}");
            return 1;
        }
    };
    let head = String::from_utf8_lossy(&buf[..n]);
    let status_line = head.lines().next().unwrap_or("");
    if status_line.contains(" 200 ") || status_line.ends_with(" 200") {
        if opts.json_output {
            println!("{{\"ok\":true,\"port\":{port}}}");
        }
        0
    } else {
        eprintln!("ergon healthcheck: unexpected status from 127.0.0.1:{port}: {status_line}");
        1
    }
}

#[cold]
fn run_tls_init_cli(opts: &CliOpts) -> i32 {
    let cfg = load_cli_config(opts);
    if let Err(e) = cfg.ensure_dirs() {
        eprintln!("ergon tls init: cannot initialize data directory: {e}");
        return 1;
    }
    let mut sans = ergon_rs::allowed_hosts_from(&std::env::var("ERGON_ALLOWED_HOSTS").unwrap_or_default());
    if let Ok(raw_pub) = std::env::var("ERGON_PUBLIC_URL").or_else(|_| std::env::var("SERVICE_URL_ERGON")) {
        if let Some((_, h, _)) = ergon_rs::parse_public_url(&raw_pub) {
            if !sans.iter().any(|x| x.eq_ignore_ascii_case(&h)) {
                sans.push(h);
            }
        }
    }
    if let Some(ref extra) = opts.tls_sans {
        sans.extend(ergon_rs::allowed_hosts_from(extra));
    }
    let tls_dir = cfg.data_dir.join("tls");
    match ergon_rs::tls::ensure_self_signed_cert(&tls_dir, &sans) {
        Ok((cert, key)) => {
            let loaded = ergon_rs::tls::load_tls_config(&cert, &key, true);
            let fp = loaded
                .as_ref()
                .map(|c| c.fingerprint_sha256.as_str())
                .unwrap_or("");
            if opts.json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "cert": cert.display().to_string(),
                        "key": key.display().to_string(),
                        "sha256": fp,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("TLS cert: {}", cert.display());
                println!("TLS key:  {} (mode 0600)", key.display());
                if !fp.is_empty() {
                    println!("SHA-256:  {fp}");
                }
            }
            0
        }
        Err(e) => {
            eprintln!("ergon tls init: {e}");
            1
        }
    }
}

fn print_help() {
    println!(
        "ergon {} - Personal Employee Agent Desk\n\n\
         USAGE:\n  ergon [--app | --no-open] [--mode employee|manager] [--host HOST] [--port PORT] [--data DIR] [--tls] [--tls-cert FILE --tls-key FILE] [--version] [--help]\n  \
         ergon node-agent --hub URL [--token ergd_...] [--name NAME] [--data DIR] [--e2ee] [--once] [--json]\n  \
         ergon user <list | add USERNAME | passwd USERNAME> [--password PASS] [--role ROLE] [--name NAME] [--email EMAIL] [--json]\n  \
         ergon tls init [--sans HOST1,HOST2] [--json]\n  \
         ergon service <install|uninstall|status|run|print-manifest> [--name NAME] [--data DIR] [--host HOST] [--port PORT] [--system] [--format systemd|launchd|windows] [--json]\n  \
         ergon verify <BUNDLE_PACK_OR_BACKUP_ZIP> [--workspace DIR] [--data DIR] [--json]\n  \
         ergon backup [--data DIR] [--out FILE_OR_DIR] [--offsite DIR_OR_S3_URL] [--keep N] [--json]\n  \
         ergon restore <ARCHIVE.ZIP> [--data DIR] [--force] [--json]\n  \
         ergon diagnostics [--data DIR] [--out BUNDLE.zip] [--json]\n  \
         ergon healthcheck [--port PORT] [--json]\n  \
         ergon recovery-code [--data DIR]\n  \
         ergon pair-desktop --server URL --token TOKEN [--name NAME] [--json]\n  \
         ergon export-handoff [--out PATH] [--title TITLE] [--workspace DIR] [--force] [--json]\n\n\
         FLAGS:\n  --app, --open       Open chromeless desktop app window (Chromium/Edge --app)\n  \
         --no-open           Run headless without opening a desktop window\n  \
         --host HOST         Bind address (default: ERGON_HOST or 127.0.0.1)\n  \
         --port PORT         Bind port (default: ERGON_PORT or 8787)\n  \
         --tls               Enable HTTPS/TLS (auto-generates self-signed cert in $ERGON_DATA_DIR/tls)\n  \
         --tls-cert FILE     PEM certificate chain path (or ERGON_TLS_CERT)\n  \
         --tls-key FILE      PEM private key path (or ERGON_TLS_KEY)\n  \
         --data DIR          Override ERGON_DATA_DIR (server, service, backup, restore, verify, diagnostics)\n  \
         --name NAME         Service name/label for `ergon service` (display name for `ergon user`)\n  \
         --system            Install or inspect system-wide daemon instead of user service\n  \
         --format FMT        Manifest format for `ergon service print-manifest` (systemd|launchd|windows)\n  \
         --workspace DIR     Cross-check bundle/pack or override workspace directory\n  \
         --out PATH          Output .zip file or directory for backup, diagnostics, or handoff\n  \
         --offsite TARGET    Offsite folder path or s3://bucket/prefix URL for backup\n  \
         --keep N            Number of local/offsite backups to retain\n  \
         --title TITLE       Handoff bundle title (default: Client Handoff)\n  \
         --force             Override non-empty restore guard or Strict Client leak block\n  \
         --json              Emit machine-readable JSON\n  \
         -V, --version       Print version and exit\n  \
         -h, --help          Print this help and exit",
        env!("CARGO_PKG_VERSION")
    );
}

fn resolve_cli_data_dir(opts: &CliOpts) -> std::path::PathBuf {
    opts.data_dir
        .as_deref()
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var("ERGON_DATA_DIR").ok().map(std::path::PathBuf::from))
        .unwrap_or_else(|| std::path::PathBuf::from("data"))
}

/// Prints the key that unlocks saved secrets as a recovery code the owner can write down.
#[cold]
fn run_recovery_code_cli(opts: &CliOpts) -> i32 {
    use ergon_rs::secret_store::KeySource;
    let data_dir = resolve_cli_data_dir(opts);
    let codes = match ergon_rs::secret_store::recovery_codes(&data_dir) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ergon recovery-code: {e}");
            return 1;
        }
    };
    if codes.is_empty() {
        println!("No passwords or keys are stored yet, so there is no recovery code to save.");
        return 0;
    }
    println!("RECOVERY CODE - write this down or store it in a password manager.");
    println!("Without it, a backup cannot unlock saved passwords.\n");
    for (dir, source, code) in &codes {
        if *source != KeySource::Env {
            println!("{}:", dir.display());
        }
        println!("  {code}");
        if *source == KeySource::OsKeychain {
            println!("  (kept in this computer's keychain, which backups do not include)");
        }
    }
    if codes[0].1 == KeySource::Env {
        println!("\nTo unlock a restored backup, set ERGON_SECRET_KEY to this code.");
    } else if codes.len() == 1 {
        println!("\nTo unlock a restored backup, set ERGON_SECRET_KEY to this code, or save it as the file .vault.key in the folder shown above it.");
    } else {
        println!("\nTo unlock a restored backup, save each code as the file .vault.key in the folder shown above it.");
    }
    0
}

#[cold]
fn run_backup_cli(opts: &CliOpts) -> i32 {
    let data_dir = resolve_cli_data_dir(opts);
    let mut cfg = ergon_rs::backup::load_backup_config(&data_dir);
    if let Some(keep) = opts.backup_keep {
        cfg.retention_count = keep;
    }
    if let Some(ref offsite_raw) = opts.backup_offsite {
        match ergon_rs::backup::parse_offsite_target(offsite_raw) {
            Ok(off) => cfg.offsite = off,
            Err(e) => {
                if opts.json_output {
                    println!("{}", serde_json::json!({"ok": false, "error": e}));
                } else {
                    eprintln!("ergon backup: invalid --offsite target: {e}");
                }
                return 2;
            }
        }
    }
    let out_path = opts.export_out.as_deref().map(std::path::Path::new);
    match ergon_rs::backup::run_backup_with_config(&data_dir, &cfg, out_path) {
        Ok(report) => {
            if opts.json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&report.to_json()).unwrap_or_default()
                );
            } else {
                println!(
                    "PASS [backup] {} ({} files, {} bytes raw, {} bytes zip)",
                    report.path.display(),
                    report.file_count,
                    report.total_bytes,
                    report.zip_bytes
                );
                println!("sha256: {}", report.sha256);
                println!("manifest_sha256: {}", report.manifest_sha256);
                if !report.pruned_local.is_empty() {
                    println!("pruned: {} old backup(s)", report.pruned_local.len());
                }
                if let Some(ref off) = report.offsite {
                    println!("offsite [{}]: {} ({})", off.kind, off.detail, off.target);
                }
            }
            0
        }
        Err(e) => {
            if opts.json_output {
                println!("{}", serde_json::json!({"ok": false, "error": e}));
            } else {
                eprintln!("ergon backup: FAIL: {e}");
            }
            1
        }
    }
}

#[cold]
fn run_restore_cli(opts: &CliOpts) -> i32 {
    let Some(archive) = opts.restore_archive.as_deref() else {
        let msg = "ergon restore requires a path to a backup archive (.zip).";
        if opts.json_output {
            println!("{}", serde_json::json!({"ok": false, "error": msg}));
        } else {
            eprintln!("{msg}");
        }
        return 2;
    };
    let data_dir = resolve_cli_data_dir(opts);
    match ergon_rs::it_desk::restore_from_backup(
        std::path::Path::new(archive),
        &data_dir,
        opts.export_force,
    ) {
        Ok(summary) => {
            if opts.json_output {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&summary.to_json()).unwrap_or_default()
                );
            } else {
                println!(
                    "PASS [restore] restored {} files ({} bytes) into {} (verified on disk)",
                    summary.restored_files,
                    summary.total_bytes,
                    data_dir.display()
                );
                println!("archive_sha256: {}", summary.archive_sha256);
                println!("manifest_sha256: {}", summary.manifest_sha256);
                if let Some(ref snap) = summary.pre_restore_snapshot {
                    println!("pre_restore_snapshot: {snap}");
                }
                println!("Restart Ergon if it is running, so it uses the restored accounts and settings.");
            }
            0
        }
        Err(e) => {
            if opts.json_output {
                println!("{}", serde_json::json!({"ok": false, "error": e}));
            } else {
                eprintln!("ergon restore: FAIL: {e}");
            }
            1
        }
    }
}

#[cold]
fn run_service_cli(opts: &CliOpts) -> i32 {
    let action = opts
        .service_action
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let format = match opts.service_format.as_deref() {
        Some(raw) => match ergon_rs::service::ManifestFormat::parse(raw) {
            Some(f) => f,
            None => {
                eprintln!("ergon service: unsupported --format '{raw}' (use systemd, launchd, or windows)");
                return 2;
            }
        },
        None => ergon_rs::service::ManifestFormat::host_default(),
    };
    let cfg = ergon_rs::service::ServiceConfig::from_host_env(
        opts.service_name.clone(),
        opts.data_dir.as_deref().map(std::path::PathBuf::from),
        opts.host.clone(),
        opts.port,
        opts.service_system,
        &format,
    );
    match action.as_str() {
        "install" => match ergon_rs::service::install_service(&cfg) {
            Ok(msg) => {
                if opts.json_output {
                    println!(
                        "{}",
                        serde_json::json!({
                            "ok": true,
                            "action": "install",
                            "service_name": cfg.service_name,
                            "message": msg,
                        })
                    );
                } else {
                    println!("ergon service install: {msg}");
                }
                0
            }
            Err(e) => {
                eprintln!("ergon service install: {e}");
                1
            }
        },
        "uninstall" => match ergon_rs::service::uninstall_service(&cfg) {
            Ok(msg) => {
                if opts.json_output {
                    println!(
                        "{}",
                        serde_json::json!({
                            "ok": true,
                            "action": "uninstall",
                            "service_name": cfg.service_name,
                            "message": msg,
                        })
                    );
                } else {
                    println!("ergon service uninstall: {msg}");
                }
                0
            }
            Err(e) => {
                eprintln!("ergon service uninstall: {e}");
                1
            }
        },
        "status" => match ergon_rs::service::service_status(&cfg) {
            Ok(rep) => {
                if opts.json_output {
                    println!("{}", serde_json::to_string_pretty(&rep.to_json()).unwrap_or_default());
                } else {
                    println!(
                        "service: {} [{}] state={} installed={} running={}",
                        rep.service_name, rep.platform, rep.state, rep.installed, rep.running
                    );
                    if let Some(p) = &rep.unit_path {
                        println!("unit:    {p}");
                    }
                    if !rep.detail.is_empty() {
                        println!("detail:  {}", rep.detail);
                    }
                }
                0
            }
            Err(e) => {
                eprintln!("ergon service status: {e}");
                1
            }
        },
        "run" => match ergon_rs::service::run_service(&cfg) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("ergon service run: {e}");
                1
            }
        },
        "print-manifest" => match ergon_rs::service::render_manifest(&cfg, &format) {
            Ok(body) => {
                if opts.json_output {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "ok": true,
                            "format": format.label(),
                            "service_name": cfg.service_name,
                            "manifest": body,
                        }))
                        .unwrap_or_default()
                    );
                } else {
                    print!("{body}");
                }
                0
            }
            Err(e) => {
                eprintln!("ergon service print-manifest: {e}");
                1
            }
        },
        _ => {
            eprintln!("usage: ergon service <install|uninstall|status|run|print-manifest> [--name NAME] [--data DIR] [--host HOST] [--port PORT] [--system] [--format systemd|launchd|windows] [--json]");
            2
        }
    }
}

#[cold]
fn run_verify_cli(opts: &CliOpts) -> i32 {
    let Some(target) = opts.verify_target.as_deref() else {
        eprintln!("ergon verify requires a path to a backup archive (.zip), audit bundle (.json), client pack (.md), or playbook pack (.json).");
        return 2;
    };
    // Sniff only the first bytes: a backup can be many GB and is verified streamed.
    let mut magic = [0u8; 4];
    let sniff = std::fs::File::open(target)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut magic));
    if let Err(e) = sniff {
        eprintln!("ergon verify: cannot read {target}: {e}");
        return 2;
    }
    let is_zip = target.to_ascii_lowercase().ends_with(".zip")
        || magic == *b"PK\x03\x04"
        || magic == *b"PK\x05\x06";
    let res = if is_zip {
        let data_check = opts.data_dir.as_deref().map(std::path::Path::new);
        ergon_rs::backup::verify_backup_file(std::path::Path::new(target), data_check)
    } else {
        let raw = match std::fs::read(target) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("ergon verify: cannot read {target}: {e}");
                return 2;
            }
        };
        let content = match String::from_utf8(raw) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("ergon verify: cannot read {target} as UTF-8: {e}");
                return 2;
            }
        };
        let ws = opts.verify_workspace.as_deref().map(std::path::Path::new);
        ergon_rs::audit_bundle::verify_evidence(&content, Some(target), ws)
    };
    if opts.json_output {
        println!("{}", res.to_json());
    } else {
        println!(
            "{} [{}] {}",
            if res.valid { "PASS" } else { "FAIL" },
            res.kind,
            res.summary
        );
        if !res.actual_sha256.is_empty() {
            println!("sha256: {}", res.actual_sha256);
        }
        for err in &res.errors {
            println!("error: {err}");
        }
    }
    if res.valid { 0 } else { 1 }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn tune_allocator_for_low_rss() {
    // Cap glibc per-thread arenas and mmap larger allocations so 16-thread
    // HTTP bursts do not fragment into extra multi-MB resident arenas. One
    // arena per core, not one in all: a single arena made every allocation
    // in every person's run wait on the same lock.
    unsafe extern "C" {
        fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
    }
    const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
    const M_ARENA_MAX: std::ffi::c_int = -8;
    unsafe {
        mallopt(M_ARENA_MAX, std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) as std::ffi::c_int);
        mallopt(M_MMAP_THRESHOLD, 32 * 1024);
    }
}

/// Before serving: if the last start of a newly installed version never got as
/// far as answering, the previous program takes over here.
fn guard_new_version() {
    if let Ok(exe) = std::env::current_exe() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        ergon_rs::update::guard_start(&exe, env!("CARGO_PKG_VERSION"), &args);
    }
}

pub fn run(default_mode: &str) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    tune_allocator_for_low_rss();
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "windows")]
    if let [cmd, dir] = raw_args.as_slice() {
        if cmd == "as-person" {
            std::process::exit(ergon_rs::desktop_driver::ui_windows::as_person_child(std::path::Path::new(dir)));
        }
    }
    if raw_args.first().map(String::as_str) == Some("--internal-pdf-text") {
        use std::io::Read as _;
        let mut buf = Vec::new();
        if std::io::stdin().take(32 * 1024 * 1024).read_to_end(&mut buf).is_err() {
            std::process::exit(1);
        }
        let out = match ergon_rs::docs::pdf_extract_pages_raw(&buf) {
            Ok(pages) => serde_json::json!({"ok": true, "pages": pages}),
            Err(error) => serde_json::json!({"ok": false, "error": error}),
        };
        println!("{out}");
        return;
    }
    let opts = parse_cli_args(&raw_args);
    if opts.show_version {
        println!(
            "{} {}",
            if default_mode == "manager" {
                "ergon-manager"
            } else {
                "ergon"
            },
            env!("CARGO_PKG_VERSION")
        );
        return;
    }
    if opts.show_help {
        print_help();
        return;
    }
    if cfg!(not(feature = "management")) {
        let env_mode = std::env::var("ERGON_MODE").unwrap_or_default();
        let req_mgr = opts
            .app_mode
            .as_deref()
            .is_some_and(|m| m.trim().eq_ignore_ascii_case("manager"))
            || env_mode.trim().eq_ignore_ascii_case("manager")
            || default_mode == "manager";
        if req_mgr {
            eprintln!("ergon: this binary is Ergon Employee Edition (management console not included)");
            std::process::exit(2);
        }
        std::env::set_var("ERGON_MODE", "employee");
    } else if let Some(ref mode) = opts.app_mode {
        let m = mode.trim().to_ascii_lowercase();
        if !matches!(m.as_str(), "employee" | "manager") {
            eprintln!("ergon: unsupported --mode '{mode}' (expected employee or manager)");
            std::process::exit(2);
        }
        std::env::set_var("ERGON_MODE", &m);
    } else if std::env::var("ERGON_MODE")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .is_none()
    {
        std::env::set_var(
            "ERGON_MODE",
            if default_mode == "manager" {
                "manager"
            } else {
                "employee"
            },
        );
    }
    if opts.verify_mode {
        std::process::exit(run_verify_cli(&opts));
    }
    if opts.backup_mode {
        std::process::exit(run_backup_cli(&opts));
    }
    if opts.restore_mode {
        std::process::exit(run_restore_cli(&opts));
    }
    if opts.export_handoff_mode {
        std::process::exit(run_export_handoff_cli(&opts));
    }
    if opts.service_mode {
        std::process::exit(run_service_cli(&opts));
    }
    if opts.user_mode {
        std::process::exit(run_user_cli(&opts));
    }
    if opts.tls_init_mode {
        std::process::exit(run_tls_init_cli(&opts));
    }
    if opts.healthcheck_mode {
        std::process::exit(run_healthcheck_cli(&opts));
    }
    if opts.diagnostics_mode {
        std::process::exit(run_diagnostics_cli(&opts));
    }
    if opts.recovery_code_mode {
        std::process::exit(run_recovery_code_cli(&opts));
    }
    if opts.pair_desktop_mode {
        std::process::exit(run_pair_desktop_cli(&opts));
    }
    if opts.node_agent_mode {
        std::process::exit(run_node_agent_cli(&opts));
    }
    // From here on this process serves, so a new version is on trial.
    guard_new_version();
    if opts.test_crash {
        if !env_truthy("ERGON_ALLOW_TEST_CRASH") {
            eprintln!("ergon: --test-crash is disabled unless ERGON_ALLOW_TEST_CRASH=1 is set");
            std::process::exit(2);
        }
        let cfg = load_cli_config(&opts);
        let _ = cfg.ensure_dirs();
        ergon_rs::logging::init(&cfg.data_dir);
        ergon_rs::logging::install_panic_hook(&cfg.data_dir);
        let msg = std::env::var("ERGON_TEST_CRASH_MSG")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "simulated crash test (Bearer tok-crash-secret-9999)".to_string());
        panic!("{msg}");
    }
    let cfg = load_cli_config(&opts);
    let _ = cfg.ensure_dirs();
    ergon_rs::logging::init(&cfg.data_dir);
    ergon_rs::logging::install_panic_hook(&cfg.data_dir);
    let host = opts
        .host
        .clone()
        .or_else(|| std::env::var("ERGON_HOST").ok())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port: u16 = opts
        .port
        .or_else(|| std::env::var("ERGON_PORT").ok().and_then(|p| p.parse().ok()))
        .unwrap_or(8787);
    let allowed_hosts =
        ergon_rs::allowed_hosts_from(&std::env::var("ERGON_ALLOWED_HOSTS").unwrap_or_default());
    let tls_cfg = match ergon_rs::tls::resolve_tls(
        &cfg.data_dir,
        opts.tls,
        opts.tls_cert.as_deref().map(std::path::Path::new),
        opts.tls_key.as_deref().map(std::path::Path::new),
        &allowed_hosts,
    ) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("ergon: TLS configuration error: {e}");
            std::process::exit(1);
        }
    };
    let tls_active = tls_cfg.is_some();
    let listener = match TcpListener::bind((host.as_str(), port)) {
        Ok(l) => l,
        Err(e) => {
            // A port or address that cannot be opened (taken, or the network not
            // up yet) says nothing about a newly installed version.
            ergon_rs::update::trial_stopped_on_purpose();
            if matches!(
                e.kind(),
                std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
            ) && (opts.force_open || (!opts.no_open && has_desktop_display()))
            {
                let base_url = desktop_url_for_bind(&host, port, tls_active);
                let target_url =
                    desktop_url_for_mode(&host, port, tls_active, opts.app_mode.as_deref());
                let health_ok = if tls_active {
                    opts.force_open
                } else {
                    let agent = ureq::AgentBuilder::new()
                        .timeout(std::time::Duration::from_secs(2))
                        .build();
                    agent
                        .get(&format!("{base_url}api/health"))
                        .call()
                        .is_ok_and(|r| r.status() == 200)
                };
                if health_ok {
                    launch_chromeless_window(&target_url);
                    std::process::exit(0);
                }
            }
            ergon_rs::logging::error("ergon::cli", &format!("ergon: cannot bind {host}:{port}: {e}"));
            std::process::exit(1);
        }
    };
    let scheme = if tls_active { "https" } else { "http" };
    ergon_rs::logging::info(
        "ergon::server",
        &format!(
            "ergon {} listening on {scheme}://{host}:{port} (model_configured={})",
            env!("CARGO_PKG_VERSION"),
            cfg.model_configured()
        ),
    );
    println!("ergon listening on {scheme}://{host}:{port}");
    if let Some(ref tls) = tls_cfg {
        println!(
            "tls: {} ({}, sha256:{})",
            tls.cert_path.display(),
            if tls.self_signed { "self-signed" } else { "custom cert" },
            &tls.fingerprint_sha256[..16.min(tls.fingerprint_sha256.len())]
        );
    }
    println!(
        "model: {} @ {} ({})",
        cfg.model_id,
        cfg.model_base_url,
        if cfg.api_key.is_some() {
            "key configured"
        } else if cfg.model_configured() {
            "local loopback ready"
        } else {
            "NOT configured"
        }
    );
    maybe_open_desktop_window(&opts, &host, port, tls_active);
    ergon_rs::server::install_shutdown_handlers();
    ergon_rs::embed_model::start(&cfg.data_dir);
    if let Err(e) = ergon_rs::serve_with_tls(listener, cfg, tls_cfg, true) {
        ergon_rs::logging::error("ergon::cli", &format!("ergon: server error: {e}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_desktop_flags_and_overrides() {
        let args: Vec<String> = ["--app", "--port", "8473", "--host=0.0.0.0"]
            .into_iter()
            .map(String::from)
            .collect();
        let opts = parse_cli_args(&args);
        assert!(opts.force_open);
        assert!(!opts.no_open);
        assert_eq!(opts.port, Some(8473));
        assert_eq!(opts.host.as_deref(), Some("0.0.0.0"));

        let no_open = parse_cli_args(&["--no-open".to_string(), "--version".to_string()]);
        assert!(no_open.no_open);
        assert!(no_open.show_version);
    }

    #[test]
    fn desktop_window_gating_respects_no_open_headless_ci_and_systemd() {
        let base = CliOpts::default();
        assert!(should_open_desktop_window(&base, false, false, false, false, true));
        assert!(!should_open_desktop_window(&base, false, false, false, true, true));
        assert!(!should_open_desktop_window(&base, false, false, false, false, false));
        assert!(!should_open_desktop_window(&base, true, true, false, false, true));
        assert!(!should_open_desktop_window(&base, false, true, true, false, true));

        let explicit_app = CliOpts {
            force_open: true,
            ..CliOpts::default()
        };
        assert!(should_open_desktop_window(
            &explicit_app,
            false,
            false,
            false,
            true,
            true
        ));

        let conflict = CliOpts {
            force_open: true,
            no_open: true,
            ..CliOpts::default()
        };
        assert!(!should_open_desktop_window(
            &conflict, false, true, false, false, true
        ));
    }

    #[test]
    fn desktop_url_normalizes_wildcard_binds() {
        assert_eq!(desktop_url_for_bind("0.0.0.0", 8473, false), "http://127.0.0.1:8473/");
        assert_eq!(desktop_url_for_bind("::", 8473, false), "http://127.0.0.1:8473/");
        assert_eq!(desktop_url_for_bind("127.0.0.1", 8787, false), "http://127.0.0.1:8787/");
        assert_eq!(desktop_url_for_bind("::1", 8787, false), "http://[::1]:8787/");
        assert_eq!(desktop_url_for_bind("127.0.0.1", 8787, true), "https://127.0.0.1:8787/");
        assert_eq!(desktop_url_for_mode("127.0.0.1", 8787, false, None), "http://127.0.0.1:8787/");
        assert_eq!(
            desktop_url_for_mode("127.0.0.1", 8787, false, Some("employee")),
            "http://127.0.0.1:8787/"
        );
        assert_eq!(
            desktop_url_for_mode("127.0.0.1", 8787, false, Some("manager")),
            "http://127.0.0.1:8787/manage"
        );
    }

    #[test]
    fn cli_parses_tls_and_user_subcommands() {
        let tls_args: Vec<String> = ["--tls", "--port", "8443"].into_iter().map(String::from).collect();
        let tls_opts = parse_cli_args(&tls_args);
        assert!(tls_opts.tls);
        assert_eq!(tls_opts.port, Some(8443));

        let user_args: Vec<String> = [
            "user",
            "add",
            "maya",
            "--role",
            "pm",
            "--password",
            "SecretPass123",
            "--json",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let uo = parse_cli_args(&user_args);
        assert!(uo.user_mode);
        assert_eq!(uo.user_action.as_deref(), Some("add"));
        assert_eq!(uo.user_target.as_deref(), Some("maya"));
        assert_eq!(uo.user_role.as_deref(), Some("pm"));
        assert_eq!(uo.user_password.as_deref(), Some("SecretPass123"));
        assert!(uo.json_output);
    }

    #[test]
    fn cli_parses_verify_subcommand_and_flags() {
        let args: Vec<String> = [
            "verify",
            "ergon-audit-bundle.json",
            "--workspace",
            "./ws",
            "--json",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let opts = parse_cli_args(&args);
        assert!(opts.verify_mode);
        assert_eq!(opts.verify_target.as_deref(), Some("ergon-audit-bundle.json"));
        assert_eq!(opts.verify_workspace.as_deref(), Some("./ws"));
        assert!(opts.json_output);
    }

    #[test]
    fn cli_parses_export_handoff_flags() {
        let args: Vec<String> = [
            "export-handoff",
            "--out",
            "/tmp/out.zip",
            "--title=Q4 Review",
            "--workspace",
            "./ws",
            "--force",
            "--json",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let opts = parse_cli_args(&args);
        assert!(opts.export_handoff_mode);
        assert_eq!(opts.export_out.as_deref(), Some("/tmp/out.zip"));
        assert_eq!(opts.export_title.as_deref(), Some("Q4 Review"));
        assert_eq!(opts.verify_workspace.as_deref(), Some("./ws"));
        assert!(opts.export_force);
        assert!(opts.json_output);
    }

    #[test]
    fn cli_parses_backup_and_restore_flags() {
        let b_args: Vec<String> = [
            "backup",
            "--data",
            "./data-dir",
            "--out",
            "./out/snap.zip",
            "--offsite=s3://company-backups/prod",
            "--keep",
            "7",
            "--json",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let b = parse_cli_args(&b_args);
        assert!(b.backup_mode);
        assert_eq!(b.data_dir.as_deref(), Some("./data-dir"));
        assert_eq!(b.export_out.as_deref(), Some("./out/snap.zip"));
        assert_eq!(
            b.backup_offsite.as_deref(),
            Some("s3://company-backups/prod")
        );
        assert_eq!(b.backup_keep, Some(7));
        assert!(b.json_output);

        let r_args: Vec<String> = [
            "restore",
            "ergon-backup-20261126.zip",
            "--data=./restored",
            "--force",
            "--json",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let r = parse_cli_args(&r_args);
        assert!(r.restore_mode);
        assert_eq!(
            r.restore_archive.as_deref(),
            Some("ergon-backup-20261126.zip")
        );
        assert_eq!(r.data_dir.as_deref(), Some("./restored"));
        assert!(r.export_force);
        assert!(r.json_output);
    }

    #[test]
    fn cli_parses_diagnostics_and_data_flags() {
        let args: Vec<String> = [
            "diagnostics",
            "--data",
            "./my-data",
            "--out",
            "./diag.zip",
            "--json",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let opts = parse_cli_args(&args);
        assert!(opts.diagnostics_mode);
        assert_eq!(opts.data_dir.as_deref(), Some("./my-data"));
        assert_eq!(opts.export_out.as_deref(), Some("./diag.zip"));
        assert!(opts.json_output);

        let eq_args: Vec<String> = [
            "diagnostics",
            "--data=./alt-data",
            "--out=./alt.zip",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let eq_opts = parse_cli_args(&eq_args);
        assert!(eq_opts.diagnostics_mode);
        assert_eq!(eq_opts.data_dir.as_deref(), Some("./alt-data"));
        assert_eq!(eq_opts.export_out.as_deref(), Some("./alt.zip"));
    }

    #[test]
    fn cli_parses_service_subcommand_and_flags() {
        let args: Vec<String> = [
            "service",
            "print-manifest",
            "--name",
            "ErgonService",
            "--data=/var/lib/ergon",
            "--host",
            "127.0.0.1",
            "--port=8787",
            "--format",
            "windows",
            "--system",
            "--json",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let opts = parse_cli_args(&args);
        assert!(opts.service_mode);
        assert_eq!(opts.service_action.as_deref(), Some("print-manifest"));
        assert_eq!(opts.service_name.as_deref(), Some("ErgonService"));
        assert_eq!(opts.data_dir.as_deref(), Some("/var/lib/ergon"));
        assert_eq!(opts.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(opts.port, Some(8787));
        assert_eq!(opts.service_format.as_deref(), Some("windows"));
        assert!(opts.service_system);
        assert!(opts.json_output);
    }

    #[test]
    fn cli_parses_manager_mode_and_node_agent() {
        let mgr = parse_cli_args(&["--mode", "manager", "--no-open"].map(String::from));
        assert_eq!(mgr.app_mode.as_deref(), Some("manager"));
        assert!(mgr.no_open);

        let na = parse_cli_args(
            &[
                "node-agent",
                "--hub",
                "https://hub.example.ts.net:8443",
                "--token",
                "ergd_test123",
                "--name",
                "alice-laptop",
                "--e2ee",
                "--once",
            ]
            .map(String::from),
        );
        assert!(na.node_agent_mode);
        assert_eq!(
            na.node_hub.as_deref(),
            Some("https://hub.example.ts.net:8443")
        );
        assert_eq!(na.pair_token.as_deref(), Some("ergd_test123"));
        assert_eq!(na.pair_name.as_deref(), Some("alice-laptop"));
        assert!(na.node_e2ee);
        assert!(na.node_once);
    }
}
