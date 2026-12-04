//! Linux desktop driver: Wayland (`grim` / `hyprctl` / `ydotool` / `wtype` / `gdbus` portal)
//! and X11 (`import` / `scrot` / `xdotool`), with privacy blanking for lockscreen/password windows.

#![cfg(not(windows))]

use super::{encode_base64, is_sensitive_window, PRIVACY_BLANK_PNG_BYTES};
use crate::tools::truncate;
use serde_json::{json, Value};
use std::process::{Command, Stdio};

fn run_prog(prog: &str, argv: &[&str]) -> Result<String, String> {
    let out = Command::new(prog)
        .args(argv)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{prog} unavailable: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{prog} failed: {}", truncate(err.trim(), 200)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_prog_bytes(prog: &str, argv: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new(prog)
        .args(argv)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{prog} unavailable: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{prog} failed: {}", truncate(err.trim(), 200)));
    }
    Ok(out.stdout)
}

fn detect_wayland_active_window() -> Option<(String, String)> {
    if let Ok(raw) = run_prog("hyprctl", &["-j", "activewindow"]) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            let title = v["title"].as_str().unwrap_or("").to_string();
            let class = v["class"].as_str().unwrap_or("").to_string();
            if !title.is_empty() || !class.is_empty() {
                return Some((title, class));
            }
        }
    }
    None
}

fn list_wayland_windows() -> Vec<Value> {
    if let Ok(raw) = run_prog("hyprctl", &["-j", "clients"]) {
        if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&raw) {
            let active = detect_wayland_active_window();
            return arr
                .into_iter()
                .take(40)
                .map(|c| {
                    let title = c["title"].as_str().unwrap_or("").to_string();
                    let app = c["class"].as_str().unwrap_or("").to_string();
                    let focused = active
                        .as_ref()
                        .is_some_and(|(at, ac)| at == &title && ac == &app);
                    let sensitive = is_sensitive_window(&title, &app);
                    json!({
                        "id": c["address"].as_str().unwrap_or(""),
                        "title": if sensitive.is_some() { "[REDACTED_SENSITIVE_WINDOW]" } else { &title },
                        "app": app,
                        "focused": focused,
                        "privacy_blanked": sensitive.is_some(),
                        "at": c["at"],
                        "size": c["size"],
                    })
                })
                .collect();
        }
    }
    Vec::new()
}

pub fn execute_action(action: &str, args: &Value) -> Result<Value, String> {
    let clean = action.trim().to_ascii_lowercase();
    let normalized = match clean.as_str() {
        "screen.capture" | "view_screen" => "screenshot",
        "a11y.tree" => "a11y_tree",
        "session.status" => "status",
        other => other.strip_prefix("input.").unwrap_or(other),
    };
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let has_x11 = std::env::var_os("DISPLAY").is_some();
    if !has_wayland && !has_x11 {
        return Err(
            "no live desktop display (DISPLAY/WAYLAND_DISPLAY unset; set ERGON_DESKTOP_DRIVER=sim for simulated mode)"
                .to_string(),
        );
    }

    let drv = if has_wayland { "wayland" } else { "x11" };

    match normalized {
        "status" => Ok(json!({
            "driver": drv,
            "status": "online",
            "wayland": has_wayland,
            "x11": has_x11,
        })),
        "screenshot" => {
            // Check privacy blanking before capturing screen
            if has_wayland {
                if let Some((title, app)) = detect_wayland_active_window() {
                    if let Some(reason) = is_sensitive_window(&title, &app) {
                        return Ok(json!({
                            "driver": "wayland",
                            "mime_type": "image/png",
                            "image_base64": encode_base64(PRIVACY_BLANK_PNG_BYTES),
                            "privacy_blanked": true,
                            "privacy_reason": reason,
                        }));
                    }
                }
                if let Ok(bytes) = run_prog_bytes("grim", &["-t", "png", "-"]) {
                    return Ok(json!({
                        "driver": "wayland",
                        "mime_type": "image/png",
                        "image_base64": encode_base64(&bytes),
                        "privacy_blanked": false,
                    }));
                }
                // Fallback: xdg-desktop-portal screenshot via gdbus
                let portal_out = run_prog(
                    "gdbus",
                    &[
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.portal.Desktop",
                        "--object-path",
                        "/org/freedesktop/portal/desktop",
                        "--method",
                        "org.freedesktop.portal.Screenshot.Screenshot",
                        "",
                        "{}",
                    ],
                );
                if portal_out.is_err() {
                    return Err("Wayland screenshot failed (grim and xdg-desktop-portal unavailable)".to_string());
                }
                return Err("Wayland grim unavailable; portal returned async handle".to_string());
            }

            // X11: check active window title via xdotool before capturing
            if let Ok(active_title) = run_prog("xdotool", &["getactivewindow", "getwindowname"]) {
                if let Some(reason) = is_sensitive_window(active_title.trim(), "") {
                    return Ok(json!({
                        "driver": "x11",
                        "mime_type": "image/png",
                        "image_base64": encode_base64(PRIVACY_BLANK_PNG_BYTES),
                        "privacy_blanked": true,
                        "privacy_reason": reason,
                    }));
                }
            }
            let bytes = run_prog_bytes("import", &["-window", "root", "png:-"])
                .or_else(|_| run_prog_bytes("scrot", &["-o", "-"]))?;
            Ok(json!({
                "driver": "x11",
                "mime_type": "image/png",
                "image_base64": encode_base64(&bytes),
                "privacy_blanked": false,
            }))
        }
        "list_windows" | "a11y_tree" => {
            let windows = if has_wayland {
                list_wayland_windows()
            } else {
                let ids = run_prog("xdotool", &["search", "--onlyvisible", "--name", ".*"])?;
                let mut list = Vec::new();
                for wid in ids.lines().take(25) {
                    let title = run_prog("xdotool", &["getwindowname", wid.trim()])
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    if !title.is_empty() {
                        let sensitive = is_sensitive_window(&title, "");
                        list.push(json!({
                            "id": wid.trim(),
                            "title": if sensitive.is_some() { "[REDACTED_SENSITIVE_WINDOW]" } else { &title },
                            "privacy_blanked": sensitive.is_some(),
                        }));
                    }
                }
                list
            };
            if normalized == "a11y_tree" {
                Ok(json!({
                    "driver": drv,
                    "tree": windows,
                }))
            } else {
                Ok(json!({
                    "driver": drv,
                    "windows": windows,
                }))
            }
        }
        "focus_window" => {
            let target = args["window"]
                .as_str()
                .or_else(|| args["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("focus_window needs window")?;
            if has_wayland {
                let selector = format!("title:{target}");
                run_prog("hyprctl", &["dispatch", "focuswindow", &selector])?;
                return Ok(json!({ "driver": "wayland", "focused": target }));
            }
            let ids = run_prog("xdotool", &["search", "--name", target])?;
            let first = ids
                .lines()
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("window '{target}' not found"))?;
            run_prog("xdotool", &["windowactivate", first])?;
            Ok(json!({ "driver": "x11", "focused_window_id": first }))
        }
        "click" | "double_click" => {
            let x = args["x"].as_i64().unwrap_or(0).to_string();
            let y = args["y"].as_i64().unwrap_or(0).to_string();
            if has_wayland {
                let _ = run_prog("ydotool", &["mousemove", "--absolute", "-x", &x, "-y", &y])
                    .or_else(|_| run_prog("hyprctl", &["dispatch", "movecursor", &x, &y]))?;
                let code = match args["button"].as_str().unwrap_or("left") {
                    "right" => "0xC1",
                    "middle" => "0xC2",
                    _ => "0xC0",
                };
                run_prog("ydotool", &["click", code])?;
                if normalized == "double_click" {
                    run_prog("ydotool", &["click", code])?;
                }
                return Ok(json!({ "driver": "wayland", "action": normalized, "x": x, "y": y }));
            }
            let btn = match args["button"].as_str().unwrap_or("left") {
                "right" => "3",
                "middle" => "2",
                _ => "1",
            };
            run_prog("xdotool", &["mousemove", &x, &y])?;
            if normalized == "double_click" {
                run_prog("xdotool", &["click", "--repeat", "2", btn])?;
            } else {
                run_prog("xdotool", &["click", btn])?;
            }
            Ok(json!({ "driver": "x11", "action": normalized, "x": x, "y": y }))
        }
        "type_text" => {
            let text = args["text"].as_str().ok_or("type_text needs text")?;
            if has_wayland {
                run_prog("wtype", &[text])
                    .or_else(|_| run_prog("ydotool", &["type", text]))?;
                return Ok(json!({ "driver": "wayland", "typed_chars": text.chars().count() }));
            }
            run_prog("xdotool", &["type", "--clearmodifiers", "--", text])?;
            Ok(json!({ "driver": "x11", "typed_chars": text.chars().count() }))
        }
        "hotkey" => {
            let keys = args["hotkey"]
                .as_str()
                .or_else(|| args["keys"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("hotkey needs keys")?;
            if has_wayland {
                run_prog("wtype", &[keys])
                    .or_else(|_| run_prog("ydotool", &["key", keys]))?;
                return Ok(json!({ "driver": "wayland", "hotkey": keys }));
            }
            run_prog("xdotool", &["key", "--clearmodifiers", keys])?;
            Ok(json!({ "driver": "x11", "hotkey": keys }))
        }
        "scroll" => {
            let delta = args["delta_y"]
                .as_i64()
                .or_else(|| args["amount"].as_i64())
                .unwrap_or(3);
            if has_wayland {
                let amt = (-delta).to_string();
                run_prog("ydotool", &["mousemove", "-w", "--", "0", &amt])?;
                return Ok(json!({ "driver": "wayland", "delta_y": delta }));
            }
            let btn = if delta < 0 { "4" } else { "5" };
            let count = delta.unsigned_abs().clamp(1, 20).to_string();
            run_prog("xdotool", &["click", "--repeat", &count, btn])?;
            Ok(json!({ "driver": "x11", "delta_y": delta }))
        }
        other => Err(format!("unsupported linux desktop action '{other}'")),
    }
}
