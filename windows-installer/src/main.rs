#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod config;
mod install;
mod pairing;

#[cfg(target_os = "windows")]
use config::{is_management_edition, normalize_role};
use config::{load_self_trailer, merge_config, parse_cli_args, PreconfiguredSetup};
use install::{
    default_data_dir, default_install_dir, launch_desktop_app, run_install, run_uninstall,
};
#[cfg(target_os = "windows")]
use serde_json::{json, Value};
use std::path::PathBuf;

#[cfg(target_os = "windows")]
enum UserEvent {
    JsEvent(Value),
    CloseApp,
}

#[cfg(target_os = "windows")]
fn run_gui_wizard(
    initial: PreconfiguredSetup,
    preconfigured: bool,
    uninstall_mode: bool,
    purge_default: bool,
    install_dir: PathBuf,
    data_dir: PathBuf,
) {
    use std::sync::{Arc, Mutex};
    use tao::dpi::{LogicalSize, PhysicalPosition};
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::{Icon, WindowBuilder};
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
    use windows_core::Interface;
    use wry::{WebContext, WebViewBuilder, WebViewExtWindows};

    const WIZARD_HTML: &str = include_str!("wizard.html");
    const ICON_RGBA: &[u8] = include_bytes!("../../packaging/windows/ergon-icon-64.rgba");

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let title = if uninstall_mode {
        if is_management_edition() {
            "Uninstall Ergon Management Console"
        } else {
            "Uninstall Ergon"
        }
    } else if is_management_edition() {
        "Install Ergon Management Console"
    } else {
        "Install Ergon"
    };
    let icon = Icon::from_rgba(ICON_RGBA.to_vec(), 64, 64).ok();
    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(LogicalSize::new(640.0, 660.0))
        .with_resizable(false)
        .with_window_icon(icon)
        .with_visible(true)
        .build(&event_loop)
        .expect("create Ergon setup wizard window");

    if let Some(mon) = window.current_monitor().or_else(|| window.primary_monitor()) {
        let m_pos = mon.position();
        let m_size = mon.size();
        let w_size = window.outer_size();
        let x = m_pos.x + ((m_size.width as i32 - w_size.width as i32) / 2).max(0);
        let y = m_pos.y + ((m_size.height as i32 - w_size.height as i32) / 2).max(0);
        window.set_outer_position(PhysicalPosition::new(x, y));
    }

    let wv_dir = std::env::temp_dir().join("ErgonSetup-WebView2");
    let _ = std::fs::create_dir_all(&wv_dir);
    let mut web_ctx = WebContext::new(Some(wv_dir));

    let init_payload = json!({
        "edition": if is_management_edition() { "management" } else { "employee" },
        "version": env!("CARGO_PKG_VERSION"),
        "role": initial.role,
        "hub_url": initial.hub_url,
        "hub_pubkey_hex": initial.hub_pubkey_hex,
        "pair_token": initial.pair_token,
        "port": initial.port,
        "phone_access": initial.phone_access,
        "preconfigured": preconfigured,
        "uninstall": uninstall_mode,
        "purge": purge_default,
    });
    let init_script = format!("window.__ERGON_INIT__ = {init_payload};");

    let done_info: Arc<Mutex<(String, u16)>> =
        Arc::new(Mutex::new((initial.role.clone(), initial.port)));
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));

    let proxy_ipc = proxy.clone();
    let done_info_ipc = done_info.clone();
    let busy_ipc = busy.clone();
    let inst_dir_ipc = install_dir.clone();
    let data_dir_ipc = data_dir.clone();

    let webview_res = WebViewBuilder::new_with_web_context(&mut web_ctx)
        .with_html(WIZARD_HTML)
        .with_initialization_script(&init_script)
        .with_ipc_handler(move |req| {
            let Ok(v) = serde_json::from_str::<Value>(req.body()) else {
                return;
            };
            match v["action"].as_str().unwrap_or("") {
                "close" => {
                    let _ = proxy_ipc.send_event(UserEvent::CloseApp);
                }
                "launch_ergon" => {
                    let (role, port) = done_info_ipc.lock().unwrap().clone();
                    let _ = launch_desktop_app(&inst_dir_ipc, &data_dir_ipc, &role, port);
                    let _ = proxy_ipc.send_event(UserEvent::CloseApp);
                }
                "install" => {
                    if busy_ipc.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    let cfg = PreconfiguredSetup {
                        role: normalize_role(v["role"].as_str().unwrap_or("employee")),
                        hub_url: v["hub_url"].as_str().unwrap_or("").trim().to_string(),
                        hub_pubkey_hex: v["hub_pubkey_hex"]
                            .as_str()
                            .unwrap_or("")
                            .trim()
                            .to_ascii_lowercase(),
                        pair_token: v["pair_token"].as_str().unwrap_or("").trim().to_string(),
                        pair_code: v["pair_code"].as_str().unwrap_or("").trim().to_string(),
                        port: v["port"]
                            .as_u64()
                            .and_then(|p| u16::try_from(p).ok())
                            .filter(|&p| p > 0)
                            .unwrap_or(8787),
                        phone_access: v["phone_access"].as_bool().unwrap_or(is_management_edition()),
                        admin_user: v["admin_user"].as_str().unwrap_or("").trim().to_string(),
                        admin_password: v["admin_password"].as_str().unwrap_or("").to_string(),
                    };
                    let p_bg = proxy_ipc.clone();
                    let inst = inst_dir_ipc.clone();
                    let data = data_dir_ipc.clone();
                    let di = done_info_ipc.clone();
                    let b_done = busy_ipc.clone();
                    std::thread::spawn(move || {
                        let p_prog = p_bg.clone();
                        let res = run_install(&cfg, &inst, &data, |pct, msg| {
                            let _ = p_prog.send_event(UserEvent::JsEvent(json!({
                                "type": "progress",
                                "percent": pct,
                                "message": msg,
                            })));
                        });
                        b_done.store(false, std::sync::atomic::Ordering::SeqCst);
                        match res {
                            Ok(info) => {
                                *di.lock().unwrap() = (info.role.clone(), info.port);
                                let _ = p_bg.send_event(UserEvent::JsEvent(json!({
                                    "type": "done",
                                    "mode": "install",
                                    "edition": if is_management_edition() { "management" } else { "employee" },
                                    "local_url": info.local_url,
                                    "phone_urls": info.phone_urls,
                                    "hub_fingerprint": info.hub_fingerprint,
                                    // A re-install with no code keeps the identity from the first one.
                                    "connected": info.enrolled_node || info.data_dir.join("node_identity.json").exists(),
                                })));
                            }
                            Err(err) => {
                                let _ = p_bg.send_event(UserEvent::JsEvent(json!({
                                    "type": "error",
                                    "message": err,
                                })));
                            }
                        }
                    });
                }
                "uninstall" => {
                    if busy_ipc.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    let purge = v["purge"].as_bool().unwrap_or(false);
                    let p_bg = proxy_ipc.clone();
                    let inst = inst_dir_ipc.clone();
                    let data = data_dir_ipc.clone();
                    let b_done = busy_ipc.clone();
                    std::thread::spawn(move || {
                        let p_prog = p_bg.clone();
                        let res = run_uninstall(&inst, &data, purge, None, |pct, msg| {
                            let _ = p_prog.send_event(UserEvent::JsEvent(json!({
                                "type": "progress",
                                "percent": pct,
                                "message": msg,
                            })));
                        });
                        b_done.store(false, std::sync::atomic::Ordering::SeqCst);
                        match res {
                            Ok(()) => {
                                let _ = p_bg.send_event(UserEvent::JsEvent(json!({
                                    "type": "done",
                                    "mode": "uninstall",
                                })));
                            }
                            Err(err) => {
                                let _ = p_bg.send_event(UserEvent::JsEvent(json!({
                                    "type": "error",
                                    "message": err,
                                })));
                            }
                        }
                    });
                }
                _ => {}
            }
        })
        .build(&window);

    let webview = webview_res.expect("initialize WebView2 wizard UI");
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
        }
    }

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::CloseApp) => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(UserEvent::JsEvent(payload)) => {
                let js = format!("window.onSetupEvent && window.onSetupEvent({payload});");
                let _ = webview.evaluate_script(&js);
            }
            _ => {}
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn run_gui_wizard(
    _initial: PreconfiguredSetup,
    _preconfigured: bool,
    _uninstall_mode: bool,
    _purge_default: bool,
    _install_dir: PathBuf,
    _data_dir: PathBuf,
) {
    eprintln!("Ergon-Setup GUI requires Windows; run with --silent for headless CLI tests.");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = parse_cli_args(&args);
    let embedded = std::env::current_exe().ok().and_then(|p| load_self_trailer(&p));
    let merged = merge_config(embedded.as_ref(), &cli);
    let install_dir = cli
        .install_dir
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(default_install_dir);
    let data_dir = cli
        .data_dir
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(default_data_dir);

    if cli.silent {
        if cli.uninstall {
            match run_uninstall(&install_dir, &data_dir, cli.purge, cli.port, |_, _| {}) {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    eprintln!("ergon uninstall failed: {e}");
                    std::process::exit(1);
                }
            }
        } else {
            match run_install(&merged, &install_dir, &data_dir, |_, _| {}) {
                Ok(res) => {
                    if !cli.no_launch {
                        let _ = launch_desktop_app(&res.install_dir, &res.data_dir, &res.role, res.port);
                    }
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("ergon install failed: {e}");
                    std::process::exit(1);
                }
            }
        }
    }

    run_gui_wizard(
        merged,
        embedded.is_some(),
        cli.uninstall,
        cli.purge,
        install_dir,
        data_dir,
    );
}
