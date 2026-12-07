//! Virtual desktop simulator (`ERGON_DESKTOP_DRIVER=sim`) for deterministic multi-host tests.

use super::{
    encode_base64, is_sensitive_window, sanitize_exec_output, PRIVACY_BLANK_PNG_BYTES,
    SIM_PNG_BYTES,
};
use crate::tools::truncate;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualWindow {
    pub id: String,
    pub title: String,
    pub app: String,
    pub focused: bool,
    pub bounds: [i64; 4], // x, y, w, h
}

impl VirtualWindow {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "app": self.app,
            "focused": self.focused,
            "bounds": {
                "x": self.bounds[0],
                "y": self.bounds[1],
                "w": self.bounds[2],
                "h": self.bounds[3],
            }
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            title: v["title"].as_str().unwrap_or("").to_string(),
            app: v["app"].as_str().unwrap_or("").to_string(),
            focused: v["focused"].as_bool().unwrap_or(false),
            bounds: [
                v["bounds"]["x"].as_i64().unwrap_or(40),
                v["bounds"]["y"].as_i64().unwrap_or(40),
                v["bounds"]["w"].as_i64().unwrap_or(900),
                v["bounds"]["h"].as_i64().unwrap_or(620),
            ],
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualDesktop {
    pub windows: Vec<VirtualWindow>,
    pub cursor_x: i64,
    pub cursor_y: i64,
    pub scroll_y: i64,
    pub last_typed: String,
    pub last_hotkey: String,
    pub action_count: u64,
    pub services: HashMap<String, String>,
}

impl Default for VirtualDesktop {
    fn default() -> Self {
        let mut services = HashMap::new();
        services.insert("cups".to_string(), "degraded".to_string());
        services.insert("print-spooler".to_string(), "degraded".to_string());
        services.insert("ergon-network".to_string(), "active".to_string());
        Self {
            windows: vec![
                VirtualWindow {
                    id: "win-1".to_string(),
                    title: "Workspace Documents".to_string(),
                    app: "Files".to_string(),
                    focused: true,
                    bounds: [40, 40, 820, 580],
                },
                VirtualWindow {
                    id: "win-2".to_string(),
                    title: "Spreadsheet Editor".to_string(),
                    app: "Calc".to_string(),
                    focused: false,
                    bounds: [120, 80, 960, 680],
                },
                VirtualWindow {
                    id: "win-3".to_string(),
                    title: "Terminal".to_string(),
                    app: "Terminal".to_string(),
                    focused: false,
                    bounds: [200, 120, 800, 540],
                },
            ],
            cursor_x: 320,
            cursor_y: 240,
            scroll_y: 0,
            last_typed: String::new(),
            last_hotkey: String::new(),
            action_count: 0,
            services,
        }
    }
}

impl VirtualDesktop {
    pub fn to_json(&self) -> Value {
        json!({
            "windows": self.windows.iter().map(VirtualWindow::to_json).collect::<Vec<_>>(),
            "cursor_x": self.cursor_x,
            "cursor_y": self.cursor_y,
            "scroll_y": self.scroll_y,
            "last_typed": self.last_typed,
            "last_hotkey": self.last_hotkey,
            "action_count": self.action_count,
            "services": self.services,
        })
    }

    pub fn from_json(v: &Value) -> Self {
        if !v.is_object() {
            return Self::default();
        }
        let windows: Vec<VirtualWindow> = v["windows"]
            .as_array()
            .map(|arr| arr.iter().filter_map(VirtualWindow::from_json).collect())
            .filter(|w: &Vec<VirtualWindow>| !w.is_empty())
            .unwrap_or_else(|| Self::default().windows);
        let services = v["services"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_else(|| Self::default().services);
        Self {
            windows,
            cursor_x: v["cursor_x"].as_i64().unwrap_or(320),
            cursor_y: v["cursor_y"].as_i64().unwrap_or(240),
            scroll_y: v["scroll_y"].as_i64().unwrap_or(0),
            last_typed: v["last_typed"].as_str().unwrap_or("").to_string(),
            last_hotkey: v["last_hotkey"].as_str().unwrap_or("").to_string(),
            action_count: v["action_count"].as_u64().unwrap_or(0),
            services,
        }
    }
}

static GLOBAL_SIM: OnceLock<Mutex<VirtualDesktop>> = OnceLock::new();

pub fn global_sim() -> &'static Mutex<VirtualDesktop> {
    GLOBAL_SIM.get_or_init(|| Mutex::new(VirtualDesktop::default()))
}

pub fn reset_global_sim() {
    let mut g = global_sim().lock().unwrap_or_else(|p| p.into_inner());
    *g = VirtualDesktop::default();
}

/// Deterministic simulated service execution for `sim:*` commands. Returns `None`
/// for normal OS commands so tests can run real bounded processes and test PID kill.
pub fn try_sim_exec(args: &Value) -> Option<Value> {
    let cmd = args["command"]
        .as_str()
        .or_else(|| args["cmd"].as_str())
        .or_else(|| args["program"].as_str())
        .map(str::trim)?;
    if !cmd.starts_with("sim:") {
        return None;
    }
    let rest = cmd.trim_start_matches("sim:").trim();
    let elevated = args["elevated"].as_bool().unwrap_or(false);
    let mut g = global_sim().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(svc) = rest.strip_prefix("status ") {
        let name = svc.trim();
        let state = g
            .services
            .get(name)
            .cloned()
            .unwrap_or_else(|| "unknown".to_string());
        let ok = state == "active";
        return Some(json!({
            "ok": ok,
            "driver": "sim",
            "exit_code": if ok { 0 } else { 3 },
            "elevated": elevated,
            "stdout": sanitize_exec_output(&format!("service {name}: {state}")),
            "stderr": if ok { "" } else { "service degraded" },
            "duration_ms": 4,
        }));
    }
    if let Some(svc) = rest.strip_prefix("restart ") {
        let name = svc.trim().to_string();
        g.services.insert(name.clone(), "active".to_string());
        return Some(json!({
            "ok": true,
            "driver": "sim",
            "exit_code": 0,
            "elevated": elevated,
            "stdout": sanitize_exec_output(&format!("restarted {name}: active")),
            "stderr": "",
            "duration_ms": 8,
        }));
    }
    if rest == "fail" {
        return Some(json!({
            "ok": false,
            "driver": "sim",
            "exit_code": 1,
            "elevated": elevated,
            "stdout": "",
            "stderr": "simulated execution failure",
            "duration_ms": 2,
        }));
    }
    Some(json!({
        "ok": true,
        "driver": "sim",
        "exit_code": 0,
        "elevated": elevated,
        "stdout": sanitize_exec_output(&format!("sim executed: {rest}")),
        "stderr": "",
        "duration_ms": 3,
    }))
}

pub fn execute_action(
    state: &mut VirtualDesktop,
    action: &str,
    args: &Value,
) -> Result<Value, String> {
    let clean = action.trim().to_ascii_lowercase();
    let normalized = match clean.as_str() {
        "screen.capture" | "view_screen" => "screenshot",
        "a11y.tree" => "a11y_tree",
        "session.status" => "status",
        other => other.strip_prefix("input.").unwrap_or(other),
    };
    state.action_count += 1;
    let active_win = state.windows.iter().find(|w| w.focused).cloned();
    let active_title = active_win.as_ref().map(|w| w.title.clone()).unwrap_or_default();
    let active_app = active_win.as_ref().map(|w| w.app.clone()).unwrap_or_default();
    let privacy_reason = is_sensitive_window(&active_title, &active_app);

    match normalized {
        "status" => Ok(json!({
            "driver": "sim",
            "status": "online",
            "active_window": active_title,
            "privacy_blanked": privacy_reason.is_some(),
            "cursor": { "x": state.cursor_x, "y": state.cursor_y },
            "action_count": state.action_count,
            "services": state.services,
        })),
        "list_windows" => Ok(json!({
            "driver": "sim",
            "windows": state.windows.iter().map(VirtualWindow::to_json).collect::<Vec<_>>(),
        })),
        "a11y_tree" => {
            let nodes: Vec<Value> = state
                .windows
                .iter()
                .map(|w| {
                    let sensitive = is_sensitive_window(&w.title, &w.app);
                    json!({
                        "id": w.id,
                        "role": "window",
                        "name": if sensitive.is_some() { "[REDACTED_SENSITIVE_WINDOW]" } else { w.title.as_str() },
                        "app": w.app,
                        "focused": w.focused,
                        "privacy_blanked": sensitive.is_some(),
                        "bounds": {
                            "x": w.bounds[0],
                            "y": w.bounds[1],
                            "w": w.bounds[2],
                            "h": w.bounds[3],
                        },
                        "children": if sensitive.is_some() {
                            vec![]
                        } else {
                            vec![json!({
                                "role": "document",
                                "name": format!("{} content", w.title),
                                "interactive": true,
                            })]
                        }
                    })
                })
                .collect();
            Ok(json!({
                "driver": "sim",
                "privacy_blanked": privacy_reason.is_some(),
                "privacy_reason": privacy_reason,
                "tree": nodes,
            }))
        }
        "open_window" => {
            let title = args["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("open_window requires title")?;
            let app = args["app"].as_str().unwrap_or("App").trim().to_string();
            for w in &mut state.windows {
                w.focused = false;
            }
            let win = VirtualWindow {
                id: format!("win-{}", state.windows.len() + 1),
                title: title.to_string(),
                app,
                focused: true,
                bounds: [80, 80, 720, 480],
            };
            state.windows.push(win.clone());
            Ok(json!({ "driver": "sim", "window": win.to_json() }))
        }
        "focus_window" => {
            let target = args["window"]
                .as_str()
                .or_else(|| args["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("focus_window needs window or title")?;
            let t_low = target.to_ascii_lowercase();
            let mut matched = None;
            for w in &mut state.windows {
                let is_match = w.id.eq_ignore_ascii_case(target)
                    || w.title.to_ascii_lowercase().contains(&t_low)
                    || w.app.to_ascii_lowercase().contains(&t_low);
                w.focused = is_match && matched.is_none();
                if w.focused {
                    matched = Some(w.clone());
                }
            }
            if let Some(w) = matched {
                Ok(json!({
                    "driver": "sim",
                    "focused_window": w.to_json(),
                }))
            } else {
                if let Some(first) = state.windows.first_mut() {
                    first.focused = true;
                }
                Err(format!("window matching '{target}' not found"))
            }
        }
        "click" | "double_click" => {
            let x = args["x"].as_i64().unwrap_or(state.cursor_x);
            let y = args["y"].as_i64().unwrap_or(state.cursor_y);
            let button = args["button"].as_str().unwrap_or("left");
            state.cursor_x = x;
            state.cursor_y = y;
            Ok(json!({
                "driver": "sim",
                "action": normalized,
                "x": x,
                "y": y,
                "button": button,
            }))
        }
        "type_text" => {
            let text = args["text"]
                .as_str()
                .ok_or("type_text needs args.text")?;
            state.last_typed = truncate(text, 500);
            Ok(json!({
                "driver": "sim",
                "typed_chars": text.chars().count(),
                "active_window": active_title,
            }))
        }
        "hotkey" => {
            let keys = args["hotkey"]
                .as_str()
                .or_else(|| args["keys"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("hotkey needs args.hotkey or args.keys")?;
            state.last_hotkey = truncate(keys, 64);
            Ok(json!({
                "driver": "sim",
                "hotkey": state.last_hotkey,
            }))
        }
        "scroll" => {
            let delta = args["delta_y"]
                .as_i64()
                .or_else(|| args["amount"].as_i64())
                .unwrap_or_else(|| match args["direction"].as_str() {
                    Some("up") => -3,
                    _ => 3,
                });
            state.scroll_y += delta;
            Ok(json!({
                "driver": "sim",
                "delta_y": delta,
                "scroll_y": state.scroll_y,
            }))
        }
        "screenshot" => {
            let (png_bytes, blanked) = if privacy_reason.is_some() {
                (PRIVACY_BLANK_PNG_BYTES, true)
            } else {
                (SIM_PNG_BYTES, false)
            };
            let b64 = encode_base64(png_bytes);
            Ok(json!({
                "driver": "sim",
                "mime_type": "image/png",
                "width": 1280,
                "height": 800,
                "image_base64": b64,
                "privacy_blanked": blanked,
                "privacy_reason": privacy_reason,
                "active_window": if blanked { "[PRIVACY_BLANKED]".to_string() } else { active_title },
                "windows": state.windows.iter().map(VirtualWindow::to_json).collect::<Vec<_>>(),
            }))
        }
        other => Err(format!("unsupported sim desktop action '{other}'")),
    }
}

/// A stand-in app for `ui.*`: one mail window, with the same rule on what waits.
pub fn background(method: &str, args: &Value) -> Result<Value, String> {
    let (role, name) = match args["element"].as_str() {
        Some("e1") => ("edit", "Subject"),
        Some("e2") => ("button", "Send"),
        _ => ("window", ""),
    };
    match method {
        "windows" => Ok(json!({"ok": true, "screen": "1 | New message - Mail | mail.exe"})),
        "read_window" => Ok(json!({"ok": true, "screen": "e1 edit \"Subject\"\ne2 button \"Send\""})),
        "open_app" => Ok(json!({"ok": true, "window": "1"})),
        "screenshot" => Ok(json!({"ok": true, "frame": super::encode_base64(super::SIM_PNG_BYTES)})),
        "click" | "type_text" | "press" => {
            if let Some(question) = super::ui::needs_yes(method, role, name, "New message - Mail", args) {
                if args["confirmed"].as_str() != Some(question.as_str()) {
                    return Ok(super::ui::waiting(&question));
                }
            }
            Ok(json!({"ok": true, "did": method, "control": name, "frame": super::encode_base64(super::SIM_PNG_BYTES)}))
        }
        other => Err(format!("unsupported background action '{other}'")),
    }
}
