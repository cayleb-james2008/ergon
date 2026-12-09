#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Default, PartialEq, Eq)]
struct DesktopOpts {
    host: String,
    port: u16,
    mode: Option<String>,
    data_dir: Option<String>,
    explicit_url: Option<String>,
    run_node_agent: bool,
    node_agent_args: Vec<String>,
}

fn parse_args(args: &[String]) -> DesktopOpts {
    if args.first().map(String::as_str) == Some("--run-node-agent") {
        return DesktopOpts {
            run_node_agent: true,
            node_agent_args: args.iter().skip(1).cloned().collect(),
            ..DesktopOpts::default()
        };
    }

    let mut opts = DesktopOpts {
        host: "127.0.0.1".to_string(),
        port: 8787,
        ..DesktopOpts::default()
    };

    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if let Some(v) = a.strip_prefix("--host=") {
            if !v.trim().is_empty() {
                opts.host = v.trim().to_string();
            }
        } else if a == "--host" {
            if let Some(v) = args.get(i + 1) {
                if !v.trim().is_empty() {
                    opts.host = v.trim().to_string();
                }
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--port=") {
            if let Ok(p) = v.trim().parse::<u16>() {
                if p > 0 {
                    opts.port = p;
                }
            }
        } else if a == "--port" {
            if let Some(v) = args.get(i + 1) {
                if let Ok(p) = v.trim().parse::<u16>() {
                    if p > 0 {
                        opts.port = p;
                    }
                }
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--mode=") {
            opts.mode = Some(v.trim().to_ascii_lowercase());
        } else if a == "--mode" {
            if let Some(v) = args.get(i + 1) {
                opts.mode = Some(v.trim().to_ascii_lowercase());
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--data=") {
            if !v.trim().is_empty() {
                opts.data_dir = Some(v.trim().to_string());
            }
        } else if a == "--data" {
            if let Some(v) = args.get(i + 1) {
                if !v.trim().is_empty() {
                    opts.data_dir = Some(v.trim().to_string());
                }
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--url=") {
            if !v.trim().is_empty() {
                opts.explicit_url = Some(v.trim().to_string());
            }
        } else if a == "--url" {
            if let Some(v) = args.get(i + 1) {
                if !v.trim().is_empty() {
                    opts.explicit_url = Some(v.trim().to_string());
                }
                i += 1;
            }
        }
        i += 1;
    }

    opts
}

fn find_sibling_ergon_cli(is_manager: bool) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if is_manager {
                let mgr_name = if cfg!(windows) {
                    "ergon-manager.exe"
                } else {
                    "ergon-manager"
                };
                let mgr_cand = dir.join(mgr_name);
                if mgr_cand.is_file() {
                    return mgr_cand;
                }
            }
            let emp_name = if cfg!(windows) { "ergon.exe" } else { "ergon" };
            let emp_cand = dir.join(emp_name);
            if emp_cand.is_file() {
                return emp_cand;
            }
            let mgr_name = if cfg!(windows) {
                "ergon-manager.exe"
            } else {
                "ergon-manager"
            };
            let mgr_cand = dir.join(mgr_name);
            if mgr_cand.is_file() {
                return mgr_cand;
            }
        }
    }
    PathBuf::from(if cfg!(windows) {
        if is_manager {
            r"C:\Program Files\Ergon Management\ergon-manager.exe"
        } else {
            r"C:\Program Files\Ergon\ergon.exe"
        }
    } else if is_manager {
        "ergon-manager"
    } else {
        "ergon"
    })
}

fn apply_hidden_flags(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd;
}

fn probe_health_mode(base_origin: &str) -> Option<String> {
    let url = format!("{}/api/health", base_origin.trim_end_matches('/'));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(350))
        .timeout(Duration::from_millis(500))
        .build();
    let resp = agent.get(&url).call().ok()?;
    if resp.status() != 200 {
        return None;
    }
    let body = resp.into_string().ok()?;
    if body.contains("\"mode\":\"manager\"") || body.contains("\"mode\": \"manager\"") {
        Some("manager".to_string())
    } else {
        Some("employee".to_string())
    }
}

fn base_origin_for(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    let h = match trimmed {
        "" | "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
        other => other,
    };
    format!("http://{h}:{port}")
}

/// A paired employee signs in to the hub, not to a separate local workspace.
/// Never send login credentials over cleartext to a remote machine.
fn workspace_url(raw: &str) -> Result<url::Url, &'static str> {
    let url = url::Url::parse(raw).map_err(|_| "The paired hub address is invalid.")?;
    if !url.username().is_empty() || url.password().is_some() || url.host_str().is_none() {
        return Err("The paired hub address is invalid.");
    }
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && local) {
        return Err("The paired hub must use HTTPS. Ask your administrator for a secure hub address.");
    }
    Ok(url)
}

fn paired_hub(opts: &DesktopOpts) -> Result<Option<url::Url>, &'static str> {
    use std::io::Read;
    if opts.mode.as_deref() == Some("manager") {
        return Ok(None);
    }
    let data = opts.data_dir.as_ref().map(PathBuf::from).or_else(|| {
        std::env::var_os("ProgramData").map(|root| PathBuf::from(root).join("Ergon").join("data"))
    });
    let Some(path) = data.map(|p| p.join("node_identity.json")) else { return Ok(None); };
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("The paired workstation identity could not be read. Ask your administrator for help."),
    };
    let mut bytes = Vec::new();
    file.take(65_537).read_to_end(&mut bytes)
        .map_err(|_| "The paired workstation identity could not be read. Ask your administrator for help.")?;
    if bytes.len() > 65_536 {
        return Err("The paired workstation identity is invalid. Ask your administrator for help.");
    }
    let identity: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| "The paired workstation identity is invalid. Ask your administrator for help.")?;
    if identity["node_id"].as_str().is_none_or(|s| s.trim().is_empty()) {
        return Err("The paired workstation identity is invalid. Ask your administrator for help.");
    }
    let raw = identity["hub_url"].as_str().ok_or("The paired hub address is missing.")?;
    let url = workspace_url(raw)?;
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err("The paired hub address is invalid.");
    }
    Ok(Some(url))
}

fn show_start_error(message: &str) {
    #[cfg(target_os = "windows")]
    {
        use windows::core::{w, HSTRING};
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        unsafe { let _ = MessageBoxW(None, &HSTRING::from(message), w!("Ergon could not open"), MB_OK | MB_ICONERROR); }
    }
    #[cfg(not(target_os = "windows"))]
    eprintln!("Ergon could not open: {message}");
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn same_app_origin(raw_url: &str, app_origin: &str) -> bool {
    let (Ok(target), Ok(app)) = (url::Url::parse(raw_url), url::Url::parse(app_origin)) else {
        return false;
    };
    if !matches!(target.scheme(), "http" | "https")
        || !matches!(app.scheme(), "http" | "https")
        || !target.username().is_empty() || target.password().is_some()
    {
        return false;
    }
    if target.origin() == app.origin() {
        return true;
    }
    // Preserve the existing localhost/127.0.0.1 alias, but only for the same
    // scheme and port and only when the app itself runs on loopback.
    let is_local = |host: Option<&str>| matches!(host, Some("localhost" | "127.0.0.1"));
    is_local(target.host_str()) && is_local(app.host_str())
        && target.scheme() == app.scheme()
        && target.port_or_known_default() == app.port_or_known_default()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn is_allowed_in_app_url(raw_url: &str, app_origin: &str) -> bool {
    let raw = raw_url.trim();
    if raw.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    if let Some(inner) = raw.strip_prefix("blob:") {
        return same_app_origin(inner, app_origin);
    }
    same_app_origin(raw, app_origin)
}

/// Connecting Microsoft or Google, or signing in with the company's account, happens in this window, because
/// the answer must come back to the session signed in here. From the provider's sign-in page the company's
/// own sign-in pages may follow, until the app is back.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn stays_in_window(raw_url: &str, app_origin: &str, signing_in: &mut bool) -> bool {
    if is_allowed_in_app_url(raw_url, app_origin) {
        if same_app_origin(raw_url, app_origin) {
            // The company sign-in starts at the app's own address, then goes on to whichever provider it names.
            *signing_in = url::Url::parse(raw_url.trim()).is_ok_and(|u| u.path() == "/api/auth/oidc/login");
        }
        return true;
    }
    let Ok(url) = url::Url::parse(raw_url.trim()) else { return false };
    // A provider on this same computer (a test setup) may speak plain http; nothing else may.
    let plain_ok = *signing_in && url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    if !(url.scheme() == "https" || plain_ok) || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    *signing_in |= matches!(url.host_str(), Some("login.microsoftonline.com" | "accounts.google.com"));
    *signing_in
}

#[allow(dead_code)]
fn open_external_url(url: &str) {
    let trimmed = url.trim();
    if !url::Url::parse(trimmed).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some()) {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        use windows::core::{w, HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        // Do not pass a URL through cmd.exe: query strings can contain shell metacharacters.
        unsafe {
            let _ = ShellExecuteW(None, w!("open"), &HSTRING::from(trimmed), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new("xdg-open")
            .arg(trimmed)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn run_node_agent_wrapper(extra_args: &[String]) -> i32 {
    loop {
        let cli = find_sibling_ergon_cli(false);
        let mut cmd = Command::new(&cli);
        cmd.arg("node-agent")
            .args(extra_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_hidden_flags(&mut cmd);
        match cmd.status() {
            Ok(st) if st.code() == Some(0) => return 0,
            Ok(_) | Err(_) => std::thread::sleep(Duration::from_secs(2)),
        }
    }
}

fn ensure_backend_running(opts: &DesktopOpts, origin: &str) -> (Option<Child>, Option<String>) {
    if let Some(live_mode) = probe_health_mode(origin) {
        return (None, Some(live_mode));
    }

    let is_mgr = opts.mode.as_deref() == Some("manager");
    let cli = find_sibling_ergon_cli(is_mgr);
    if !cli.exists() {
        return (None, opts.mode.clone());
    }

    let mut cmd = Command::new(&cli);
    cmd.args(["--no-open", "--host", &opts.host, "--port", &opts.port.to_string()]);
    if let Some(ref mode) = opts.mode {
        cmd.args(["--mode", mode]);
    }
    if let Some(ref data) = opts.data_dir {
        cmd.args(["--data", data]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    apply_hidden_flags(&mut cmd);

    let child = cmd.spawn().ok();

    if child.is_some() {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Some(mode) = probe_health_mode(origin) {
                return (child, Some(mode));
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    }

    (child, opts.mode.clone())
}

#[cfg(target_os = "windows")]
fn run_windows_window(target_url: &str, origin: &str, is_manager: bool, mut owned_server: Option<Child>) {
    use tao::dpi::{LogicalSize, PhysicalPosition};
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::{Icon, WindowBuilder};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Settings4, COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::PermissionRequestedEventHandler;
    use windows_core::Interface;
    use wry::{WebContext, WebViewBuilder, WebViewExtWindows};

    const ICON_RGBA: &[u8] = include_bytes!("../../packaging/windows/ergon-icon-64.rgba");

    let event_loop = EventLoop::new();
    let title = if is_manager {
        "Ergon Control Center"
    } else {
        "Ergon"
    };
    let icon = Icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok();
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(1280.0, 840.0))
        .with_min_inner_size(LogicalSize::new(420.0, 640.0))
        .with_window_icon(icon)
        .with_visible(true)
        .build(&event_loop)
        .expect("create Ergon desktop window");

    if let Some(mon) = window.current_monitor().or_else(|| window.primary_monitor()) {
        let m_pos = mon.position();
        let m_size = mon.size();
        let w_size = window.outer_size();
        let x = m_pos.x + ((m_size.width as i32 - w_size.width as i32) / 2).max(0);
        let y = m_pos.y + ((m_size.height as i32 - w_size.height as i32) / 2).max(0);
        window.set_outer_position(PhysicalPosition::new(x, y));
        // On a small screen the window would run under the taskbar.
        if m_size.height < w_size.height + (60.0 * mon.scale_factor()) as u32 || m_size.width < w_size.width {
            window.set_maximized(true);
        }
    }

    let data_root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Ergon")
        .join("WebView2");
    let _ = std::fs::create_dir_all(&data_root);
    let mut web_ctx = WebContext::new(Some(data_root));

    let origin_nav = origin.to_string();
    let signing_in = std::cell::RefCell::new(false);
    let origin_pop = origin.to_string();
    let origin_perm = origin.to_string();

    let webview_res = WebViewBuilder::new_with_web_context(&mut web_ctx)
        .with_url(target_url)
        .with_navigation_handler(move |url| {
            if stays_in_window(&url, &origin_nav, &mut signing_in.borrow_mut()) {
                true
            } else {
                open_external_url(&url);
                false
            }
        })
        .with_new_window_req_handler(move |url, _features| {
            if is_allowed_in_app_url(&url, &origin_pop) {
                wry::NewWindowResponse::Allow
            } else {
                open_external_url(&url);
                wry::NewWindowResponse::Deny
            }
        })
        .build(&window);

    let webview = match webview_res {
        Ok(wv) => wv,
        Err(_) => {
            open_external_url(target_url);
            if let Some(mut c) = owned_server.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            return;
        }
    };

    unsafe {
        if let Ok(core) = webview.controller().CoreWebView2() {
            if let Ok(settings) = core.Settings() {
                let _ = settings.SetIsStatusBarEnabled(false);
                let _ = settings.SetIsZoomControlEnabled(false);
                if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                    let _ = s4.SetIsPasswordAutosaveEnabled(false);
                    let _ = s4.SetIsGeneralAutofillEnabled(false);
                }
            }
            let mut token = 0i64;
            let handler = PermissionRequestedEventHandler::create(Box::new(move |_sender, args| {
                if let Some(args) = args {
                    let mut kind = Default::default();
                    if args.PermissionKind(&mut kind).is_ok()
                        && (kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE
                            || kind == COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ)
                    {
                        let mut uri = windows_core::PWSTR::null();
                        if args.Uri(&mut uri).is_ok() && !uri.is_null() {
                            let s = webview2_com::take_pwstr(uri);
                            if same_app_origin(&s, &origin_perm) {
                                let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                            }
                        }
                    }
                }
                Ok(())
            }));
            let _ = core.add_PermissionRequested(&handler, &mut token);
        }
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            let _ = &webview;
            if let Some(mut c) = owned_server.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            *control_flow = ControlFlow::Exit;
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn run_windows_window(target_url: &str, _origin: &str, _is_manager: bool, _owned_server: Option<Child>) {
    eprintln!("ergon-desktop targets Windows desktop WebView2 ({target_url})");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = parse_args(&args);

    if opts.run_node_agent {
        std::process::exit(run_node_agent_wrapper(&opts.node_agent_args));
    }

    let remote = if let Some(ref raw) = opts.explicit_url {
        workspace_url(raw).map(Some)
    } else {
        paired_hub(&opts)
    };
    match remote {
        Ok(Some(target)) => {
            let origin = target.origin().ascii_serialization();
            run_windows_window(target.as_str(), &origin, opts.mode.as_deref() == Some("manager"), None);
            return;
        }
        Err(message) => {
            show_start_error(message);
            std::process::exit(1);
        }
        Ok(None) => {}
    }

    let origin = base_origin_for(&opts.host, opts.port);
    let (owned_server, detected_mode) = ensure_backend_running(&opts, &origin);
    let effective_mode = opts
        .mode
        .as_deref()
        .or(detected_mode.as_deref())
        .unwrap_or("employee");
    let is_manager = effective_mode == "manager";
    let target_url = {
        if is_manager {
            format!("{origin}/manage")
        } else {
            format!("{origin}/")
        }
    };

    run_windows_window(&target_url, &origin, is_manager, owned_server);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_and_node_agent_flags() {
        let args = vec![
            "--host".to_string(),
            "127.0.0.1".to_string(),
            "--port=8788".to_string(),
            "--mode".to_string(),
            "manager".to_string(),
        ];
        let o = parse_args(&args);
        assert_eq!(o.host, "127.0.0.1");
        assert_eq!(o.port, 8788);
        assert_eq!(o.mode.as_deref(), Some("manager"));

        let na = parse_args(&[
            "--run-node-agent".to_string(),
            "--hub".to_string(),
            "http://10.0.2.2:18411".to_string(),
            "--e2ee".to_string(),
        ]);
        assert!(na.run_node_agent);
        assert_eq!(na.node_agent_args, vec!["--hub", "http://10.0.2.2:18411", "--e2ee"]);
    }

    #[test]
    fn validates_in_app_loopback_navigation() {
        assert!(is_allowed_in_app_url("http://127.0.0.1:8787/manage", "http://127.0.0.1:8787"));
        assert!(is_allowed_in_app_url("http://localhost:8787/", "http://127.0.0.1:8787"));
        assert!(!is_allowed_in_app_url("https://example.com/docs", "http://127.0.0.1:8787"));
        assert!(!is_allowed_in_app_url("http://127.0.0.1:8787.evil.example/", "http://127.0.0.1:8787"));
        assert!(!is_allowed_in_app_url("http://127.0.0.1:8787@evil.example/", "http://127.0.0.1:8787"));
        assert!(!is_allowed_in_app_url("https://hub.example.evil.test/", "https://hub.example"));
        assert!(!is_allowed_in_app_url("https://hub.example:444/", "https://hub.example"));
        assert!(is_allowed_in_app_url("https://hub.example/work", "https://hub.example"));
        assert!(!is_allowed_in_app_url("http://hub.example/", "https://hub.example"));
        assert!(is_allowed_in_app_url("blob:https://hub.example/123", "https://hub.example"));
        assert!(!is_allowed_in_app_url("blob:https://evil.test/123", "https://hub.example"));
        assert!(!same_app_origin("data:text/html,example", "https://hub.example"));
        assert!(!is_allowed_in_app_url("data:text/html,example", "https://hub.example"));
        assert!(!same_app_origin("about:blank", "https://hub.example"));
    }

    #[test]
    fn provider_sign_in_stays_in_the_window_until_the_app_is_back() {
        let app = "https://hub.example";
        let mut on = false;
        assert!(!stays_in_window("https://sso.company.example/login", app, &mut on));
        assert!(!stays_in_window("http://login.microsoftonline.com/", app, &mut on));
        assert!(!stays_in_window("https://login.microsoftonline.com.evil.test/", app, &mut on));
        assert!(stays_in_window("https://login.microsoftonline.com/t/oauth2/v2.0/authorize", app, &mut on));
        assert!(stays_in_window("https://sso.company.example/login", app, &mut on));
        assert!(!stays_in_window("http://sso.company.example/login", app, &mut on));
        assert!(stays_in_window("https://hub.example/api/plugins/oauth/callback?code=1", app, &mut on));
        assert!(!stays_in_window("https://sso.company.example/login", app, &mut on));
    }

    #[test]
    fn company_sign_in_goes_to_any_provider_and_back() {
        let app = "https://hub.example";
        let mut on = false;
        assert!(!stays_in_window("https://id.acme.example/auth", app, &mut on));
        assert!(stays_in_window("https://hub.example/api/auth/oidc/login?next=%2F", app, &mut on));
        assert!(stays_in_window("https://id.acme.example/auth", app, &mut on));
        assert!(!stays_in_window("http://id.acme.example/auth", app, &mut on));
        assert!(stays_in_window("https://hub.example/api/auth/oidc/callback?code=1", app, &mut on));
        assert!(!stays_in_window("https://id.acme.example/auth", app, &mut on));
        // A provider on this computer may use plain http, but only during a company sign-in.
        let local = "http://127.0.0.1:8788";
        let mut on = false;
        assert!(!stays_in_window("http://127.0.0.1:8081/realms/acme/auth", local, &mut on));
        assert!(stays_in_window("http://127.0.0.1:8788/api/auth/oidc/login", local, &mut on));
        assert!(stays_in_window("http://127.0.0.1:8081/realms/acme/auth", local, &mut on));
    }
}
