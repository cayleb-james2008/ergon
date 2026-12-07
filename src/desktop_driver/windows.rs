//! Windows desktop driver via clean Win32 FFI (`user32` / `gdi32`) with zero external C/C++ deps.
//! Supports virtual desktop GDI screen capture (PNG via `miniz_oxide`), `GetForegroundWindow` /
//! `EnumWindows` window & accessibility listing, privacy blanking, and `SendInput` mouse/keyboard.

#![cfg(target_os = "windows")]

use super::{encode_base64, is_sensitive_window, PRIVACY_BLANK_PNG_BYTES};
use serde_json::{json, Value};
use std::ffi::c_void;

type Hwnd = *mut c_void;
type Hdc = *mut c_void;
type Hbitmap = *mut c_void;
type Hgdiobj = *mut c_void;

const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;
const SRCCOPY: u32 = 0x00CC0020;
const DIB_RGB_COLORS: u32 = 0;
const BI_RGB: u32 = 0;

const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;
const MOUSEEVENTF_MOVE: u32 = 0x0001;
const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
const MOUSEEVENTF_WHEEL: u32 = 0x0800;
const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_UNICODE: u32 = 0x0004;

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct BitmapInfoHeader {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct KeybdInput {
    w_vk: u16,
    w_scan: u16,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct HardwareInput {
    u_msg: u32,
    w_param_l: u16,
    w_param_h: u16,
}

#[repr(C)]
#[derive(Copy, Clone)]
union InputUnion {
    mi: MouseInput,
    ki: KeybdInput,
    hi: HardwareInput,
}

#[repr(C)]
#[derive(Copy, Clone)]
struct Input {
    kind: u32,
    u: InputUnion,
}

type EnumWindowsProc = unsafe extern "system" fn(Hwnd, isize) -> i32;

#[link(name = "user32")]
extern "system" {
    fn GetSystemMetrics(index: i32) -> i32;
    fn GetDC(hwnd: Hwnd) -> Hdc;
    fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
    fn GetForegroundWindow() -> Hwnd;
    fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    fn EnumWindows(lp_enum_func: EnumWindowsProc, l_param: isize) -> i32;
    fn IsWindowVisible(hwnd: Hwnd) -> i32;
    fn GetWindowTextW(hwnd: Hwnd, lp_string: *mut u16, n_max_count: i32) -> i32;
    fn GetWindowRect(hwnd: Hwnd, lp_rect: *mut Rect) -> i32;
    fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
    fn CreateCompatibleBitmap(hdc: Hdc, cx: i32, cy: i32) -> Hbitmap;
    fn SelectObject(hdc: Hdc, h: Hgdiobj) -> Hgdiobj;
    fn BitBlt(
        hdc: Hdc,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        hdc_src: Hdc,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> i32;
    fn GetDIBits(
        hdc: Hdc,
        hbm: Hbitmap,
        start: u32,
        lines: u32,
        lpv_bits: *mut u8,
        lpbmi: *mut BitmapInfoHeader,
        usage: u32,
    ) -> i32;
    fn DeleteObject(ho: Hgdiobj) -> i32;
    fn DeleteDC(hdc: Hdc) -> i32;
}

fn read_window_title(hwnd: Hwnd) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 256];
    // SAFETY: `hwnd` is checked non-null and `buf` holds 256 UTF-16 code units.
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
        .trim()
        .to_string()
}

fn enumerate_visible_windows() -> Vec<(usize, String, Rect, bool)> {
    struct Ctx {
        fg: usize,
        items: Vec<(usize, String, Rect, bool)>,
    }
    unsafe extern "system" fn cb(hwnd: Hwnd, lparam: isize) -> i32 {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let title = read_window_title(hwnd);
        if title.is_empty() {
            return 1;
        }
        let mut rect = Rect::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        // SAFETY: `lparam` points to stack-pinned `Ctx` for the synchronous duration of `EnumWindows`.
        let ctx = &mut *(lparam as *mut Ctx);
        let id = hwnd as usize;
        ctx.items.push((id, title, rect, id == ctx.fg));
        if ctx.items.len() >= 48 {
            return 0;
        }
        1
    }
    // SAFETY: `EnumWindows` invokes `cb` synchronously before returning.
    unsafe {
        let fg = GetForegroundWindow() as usize;
        let mut ctx = Ctx {
            fg,
            items: Vec::new(),
        };
        let _ = EnumWindows(cb, (&mut ctx as *mut Ctx) as isize);
        ctx.items
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(chunk_type);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

pub(super) fn encode_rgb_png(width: u32, height: u32, rgb_rows: &[u8]) -> Vec<u8> {
    let stride = (width as usize) * 3;
    let mut raw = Vec::with_capacity((stride + 1) * (height as usize));
    for y in 0..height as usize {
        raw.push(0); // filter type 0
        raw.extend_from_slice(&rgb_rows[y * stride..(y + 1) * stride]);
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 4);
    let mut png = Vec::with_capacity(64 + compressed.len());
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(2); // RGB
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &compressed);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn capture_virtual_screen_png() -> Result<(u32, u32, Vec<u8>), String> {
    // SAFETY: Standard GDI BitBlt + GetDIBits screen capture with matched Create/Delete guards.
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if vw <= 0 || vh <= 0 {
            return Err("Win32 virtual screen metrics unavailable (Session 0?)".to_string());
        }
        let screen_dc = GetDC(core::ptr::null_mut());
        if screen_dc.is_null() {
            return Err("GetDC(NULL) failed".to_string());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(core::ptr::null_mut(), screen_dc);
            return Err("CreateCompatibleDC failed".to_string());
        }
        let bmp = CreateCompatibleBitmap(screen_dc, vw, vh);
        if bmp.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(core::ptr::null_mut(), screen_dc);
            return Err("CreateCompatibleBitmap failed".to_string());
        }
        let old = SelectObject(mem_dc, bmp);
        let blt_ok = BitBlt(mem_dc, 0, 0, vw, vh, screen_dc, vx, vy, SRCCOPY) != 0;
        let mut bmi = BitmapInfoHeader {
            bi_size: core::mem::size_of::<BitmapInfoHeader>() as u32,
            bi_width: vw,
            bi_height: -vh, // top-down
            bi_planes: 1,
            bi_bit_count: 24,
            bi_compression: BI_RGB,
            bi_size_image: 0,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        };
        let row_padded = ((vw as usize * 3 + 3) / 4) * 4;
        let mut bgr = vec![0u8; row_padded * (vh as usize)];
        let lines = if blt_ok {
            GetDIBits(
                mem_dc,
                bmp,
                0,
                vh as u32,
                bgr.as_mut_ptr(),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };
        SelectObject(mem_dc, old);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
        ReleaseDC(core::ptr::null_mut(), screen_dc);

        if lines == 0 {
            return Err("BitBlt/GetDIBits failed (desktop may be locked or Session 0)".to_string());
        }
        let mut rgb = Vec::with_capacity((vw as usize) * (vh as usize) * 3);
        for y in 0..vh as usize {
            let row = &bgr[y * row_padded..y * row_padded + (vw as usize) * 3];
            for px in row.chunks_exact(3) {
                rgb.push(px[2]);
                rgb.push(px[1]);
                rgb.push(px[0]);
            }
        }
        let png = encode_rgb_png(vw as u32, vh as u32, &rgb);
        Ok((vw as u32, vh as u32, png))
    }
}

fn send_mouse(dx: i32, dy: i32, mouse_data: u32, flags: u32) {
    let inp = Input {
        kind: INPUT_MOUSE,
        u: InputUnion {
            mi: MouseInput {
                dx,
                dy,
                mouse_data,
                dw_flags: flags,
                time: 0,
                dw_extra_info: 0,
            },
        },
    };
    // SAFETY: `inp` is a valid Win32 INPUT struct passed by pointer with count 1.
    unsafe {
        let _ = SendInput(1, &inp, core::mem::size_of::<Input>() as i32);
    }
}

fn send_unicode_text(text: &str) {
    let mut inputs: Vec<Input> = Vec::new();
    for code in text.encode_utf16() {
        inputs.push(Input {
            kind: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: 0,
                    w_scan: code,
                    dw_flags: KEYEVENTF_UNICODE,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        });
        inputs.push(Input {
            kind: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: 0,
                    w_scan: code,
                    dw_flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        });
    }
    if !inputs.is_empty() {
        // SAFETY: `inputs` slice is valid for `inputs.len()` elements.
        unsafe {
            let _ = SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                core::mem::size_of::<Input>() as i32,
            );
        }
    }
}

fn vk_for_token(tok: &str) -> Option<u16> {
    match tok.trim().to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some(0x11),
        "alt" => Some(0x12),
        "shift" => Some(0x10),
        "win" | "super" | "meta" => Some(0x5B),
        "enter" | "return" => Some(0x0D),
        "tab" => Some(0x09),
        "esc" | "escape" => Some(0x1B),
        "space" => Some(0x20),
        "backspace" => Some(0x08),
        "delete" | "del" => Some(0x2E),
        s if s.len() == 1 => {
            let b = s.as_bytes()[0].to_ascii_uppercase();
            if b.is_ascii_alphanumeric() {
                Some(b as u16)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn execute_action(action: &str, args: &Value) -> Result<Value, String> {
    let clean = action.trim().to_ascii_lowercase();
    let normalized = match clean.as_str() {
        "screen.capture" | "view_screen" => "screenshot",
        "a11y.tree" => "a11y_tree",
        "session.status" => "status",
        other => other.strip_prefix("input.").unwrap_or(other),
    };

    // SAFETY: `GetForegroundWindow` is read-only and safe to call from any thread.
    let fg_title = unsafe { read_window_title(GetForegroundWindow()) };
    let privacy_reason = is_sensitive_window(&fg_title, "");

    match normalized {
        "status" => Ok(json!({
            "driver": "windows",
            "status": "online",
            "active_window": if privacy_reason.is_some() { "[PRIVACY_BLANKED]".to_string() } else { fg_title },
            "privacy_blanked": privacy_reason.is_some(),
        })),
        "screenshot" => {
            if let Some(reason) = privacy_reason {
                return Ok(json!({
                    "driver": "windows",
                    "mime_type": "image/png",
                    "image_base64": encode_base64(PRIVACY_BLANK_PNG_BYTES),
                    "privacy_blanked": true,
                    "privacy_reason": reason,
                }));
            }
            let (w, h, png) = capture_virtual_screen_png()?;
            Ok(json!({
                "driver": "windows",
                "mime_type": "image/png",
                "width": w,
                "height": h,
                "image_base64": encode_base64(&png),
                "privacy_blanked": false,
                "active_window": fg_title,
            }))
        }
        "list_windows" | "a11y_tree" => {
            let wins: Vec<Value> = enumerate_visible_windows()
                .into_iter()
                .map(|(id, title, rect, focused)| {
                    let sens = is_sensitive_window(&title, "");
                    json!({
                        "id": format!("{id}"),
                        "title": if sens.is_some() { "[REDACTED_SENSITIVE_WINDOW]" } else { &title },
                        "focused": focused,
                        "privacy_blanked": sens.is_some(),
                        "bounds": {
                            "x": rect.left,
                            "y": rect.top,
                            "w": rect.right - rect.left,
                            "h": rect.bottom - rect.top,
                        }
                    })
                })
                .collect();
            if normalized == "a11y_tree" {
                Ok(json!({ "driver": "windows", "tree": wins }))
            } else {
                Ok(json!({ "driver": "windows", "windows": wins }))
            }
        }
        "focus_window" => {
            let target = args["window"]
                .as_str()
                .or_else(|| args["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("focus_window needs window")?;
            let t_low = target.to_ascii_lowercase();
            let wins = enumerate_visible_windows();
            let Some((id, title, _, _)) = wins
                .into_iter()
                .find(|(_, t, _, _)| t.to_ascii_lowercase().contains(&t_low))
            else {
                return Err(format!("window '{target}' not found"));
            };
            // SAFETY: `id` was returned by `EnumWindows`.
            unsafe {
                let _ = SetForegroundWindow(id as Hwnd);
            }
            Ok(json!({ "driver": "windows", "focused_window": title }))
        }
        "click" | "double_click" => {
            let x = args["x"].as_i64().unwrap_or(0);
            let y = args["y"].as_i64().unwrap_or(0);
            // SAFETY: Read-only virtual desktop metrics.
            let (vx, vy, vw, vh) = unsafe {
                (
                    GetSystemMetrics(SM_XVIRTUALSCREEN) as i64,
                    GetSystemMetrics(SM_YVIRTUALSCREEN) as i64,
                    GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as i64,
                    GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as i64,
                )
            };
            let norm_x = (((x - vx) * 65_535) / vw).clamp(0, 65_535) as i32;
            let norm_y = (((y - vy) * 65_535) / vh).clamp(0, 65_535) as i32;
            let (down, up) = match args["button"].as_str().unwrap_or("left") {
                "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
                _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
            };
            send_mouse(norm_x, norm_y, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE);
            send_mouse(norm_x, norm_y, 0, down);
            send_mouse(norm_x, norm_y, 0, up);
            if normalized == "double_click" {
                send_mouse(norm_x, norm_y, 0, down);
                send_mouse(norm_x, norm_y, 0, up);
            }
            Ok(json!({ "driver": "windows", "action": normalized, "x": x, "y": y }))
        }
        "type_text" => {
            let text = args["text"].as_str().ok_or("type_text needs text")?;
            send_unicode_text(text);
            Ok(json!({ "driver": "windows", "typed_chars": text.chars().count() }))
        }
        "hotkey" => {
            let keys = args["hotkey"]
                .as_str()
                .or_else(|| args["keys"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("hotkey needs keys")?;
            let vks: Vec<u16> = keys.split('+').filter_map(vk_for_token).collect();
            if vks.is_empty() {
                return Err(format!("unrecognized hotkey '{keys}'"));
            }
            let mut inputs = Vec::with_capacity(vks.len() * 2);
            for &vk in &vks {
                inputs.push(Input {
                    kind: INPUT_KEYBOARD,
                    u: InputUnion {
                        ki: KeybdInput {
                            w_vk: vk,
                            w_scan: 0,
                            dw_flags: 0,
                            time: 0,
                            dw_extra_info: 0,
                        },
                    },
                });
            }
            for &vk in vks.iter().rev() {
                inputs.push(Input {
                    kind: INPUT_KEYBOARD,
                    u: InputUnion {
                        ki: KeybdInput {
                            w_vk: vk,
                            w_scan: 0,
                            dw_flags: KEYEVENTF_KEYUP,
                            time: 0,
                            dw_extra_info: 0,
                        },
                    },
                });
            }
            // SAFETY: `inputs` slice is valid for `inputs.len()` elements.
            unsafe {
                let _ = SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    core::mem::size_of::<Input>() as i32,
                );
            }
            Ok(json!({ "driver": "windows", "hotkey": keys }))
        }
        "scroll" => {
            let delta = args["delta_y"]
                .as_i64()
                .or_else(|| args["amount"].as_i64())
                .unwrap_or(3);
            let wheel = (-delta * 120) as i32 as u32;
            send_mouse(0, 0, wheel, MOUSEEVENTF_WHEEL);
            Ok(json!({ "driver": "windows", "delta_y": delta }))
        }
        other => Err(format!("unsupported windows desktop action '{other}'")),
    }
}
