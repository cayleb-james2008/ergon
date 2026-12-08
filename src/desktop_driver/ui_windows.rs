//! Windows half of background computer use, on UI Automation (Microsoft's `windows`
//! crate). Nothing here calls SendInput, SetFocus or SetForegroundWindow: controls
//! are driven through their own patterns, keys are posted to the one window, and
//! pictures come from PrintWindow, which also works on a covered window.

#![cfg(target_os = "windows")]

use super::ui::{closed, needs_yes, program_name, waiting};
use super::{encode_base64, windows::encode_rgb_png};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::{Interface, BSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows::Win32::System::Threading::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, SetKeyboardState};
use windows::Win32::UI::Shell::{ITaskbarList, TaskbarList};
use windows::Win32::UI::Controls::{EM_REPLACESEL, EM_SETSEL};
use windows::Win32::UI::WindowsAndMessaging::*;

const MAX_ELEMENTS: usize = 400;

/// What the last read of each window showed, so "e12" means the same control later.
type Controls = Vec<(String, String)>;
static SEEN: Mutex<Option<HashMap<isize, Controls>>> = Mutex::new(None);

/// Windows with no readable controls where the person said yes to clicking by sight,
/// and the part of each that was clicked last (it takes the typing).
static BY_SIGHT: Mutex<Option<HashMap<isize, isize>>> = Mutex::new(None);

const BLIND: &str = "This window shows no controls. screenshot shows you its picture; then click with x and y from that picture and text set to the words on what you are clicking, and type_text without an element. Never use run, scripts or SendKeys instead: they type into your person's own window.";

struct Window {
    hwnd: HWND,
    title: String,
    app: String,
}

fn title_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn exe_of(pid: u32) -> String {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        let path = if ok { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() };
        path.rsplit('\\').next().unwrap_or("").to_string()
    }
}

/// Store apps are shown by a frame process; the real app owns a child window.
fn app_of(hwnd: HWND) -> String {
    let pid = pid_of(hwnd);
    let app = exe_of(pid);
    if !app.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        return app;
    }
    children(hwnd).into_iter().map(pid_of).find(|p| *p != pid).map(exe_of).unwrap_or(app)
}

unsafe extern "system" fn collect(hwnd: HWND, into: LPARAM) -> windows::core::BOOL {
    (*(into.0 as *mut Vec<HWND>)).push(hwnd);
    true.into()
}

fn children(hwnd: HWND) -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(Some(hwnd), Some(collect), LPARAM(&mut found as *mut _ as isize));
    }
    found
}

fn windows_open() -> Vec<Window> {
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
    }
    all.into_iter()
        .filter(|&h| unsafe { IsWindowVisible(h).as_bool() })
        .filter_map(|hwnd| {
            let title = title_of(hwnd);
            (!title.is_empty() && title != "Program Manager").then(|| Window { hwnd, app: app_of(hwnd), title })
        })
        .take(60)
        .collect()
}

/// The window the call names: its id, or words from its title.
fn window(args: &Value) -> Result<Window, String> {
    let want = args["window"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("this needs args.window, an id or title from windows")?;
    let low = want.to_lowercase();
    let mut all = windows_open();
    let at = all
        .iter()
        .position(|w| (w.hwnd.0 as usize).to_string() == want)
        .or_else(|| all.iter().position(|w| w.title.to_lowercase().contains(&low)))
        .ok_or_else(|| format!("no open window matches '{want}'"))?;
    let w = all.swap_remove(at);
    match closed(&w.title, &w.app) {
        Some(why) => Err(format!("blocked: {why}")),
        None => Ok(w),
    }
}

#[allow(non_upper_case_globals)] // Windows names these constants
fn role(kind: UIA_CONTROLTYPE_ID) -> &'static str {
    match kind {
        UIA_ButtonControlTypeId => "button",
        UIA_CheckBoxControlTypeId => "checkbox",
        UIA_ComboBoxControlTypeId => "combo",
        UIA_EditControlTypeId => "edit",
        UIA_HyperlinkControlTypeId => "link",
        UIA_ListItemControlTypeId => "item",
        UIA_MenuItemControlTypeId => "menuitem",
        UIA_RadioButtonControlTypeId => "radio",
        UIA_TabItemControlTypeId => "tab",
        UIA_TreeItemControlTypeId => "treeitem",
        UIA_DataItemControlTypeId => "cell",
        UIA_TextControlTypeId => "text",
        UIA_DocumentControlTypeId => "document",
        UIA_SplitButtonControlTypeId => "button",
        _ => "group",
    }
}

struct Element {
    node: IUIAutomationElement,
    role: &'static str,
    name: String,
}

fn com_error(e: windows::core::Error) -> String {
    format!("Windows could not read that window: {}", e.message())
}

fn elements(hwnd: HWND) -> Result<Vec<Element>, String> {
    unsafe {
        let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).map_err(com_error)?;
        // By default UI Automation focuses a control before acting on it, which takes the person's keyboard.
        uia.SetAutoSetFocus(false).map_err(com_error)?;
        let cache = uia.CreateCacheRequest().map_err(com_error)?;
        cache.AddProperty(UIA_NamePropertyId).map_err(com_error)?;
        cache.AddProperty(UIA_ControlTypePropertyId).map_err(com_error)?;
        let root = uia.ElementFromHandle(hwnd).map_err(com_error)?;
        let view = uia.ControlViewCondition().map_err(com_error)?;
        let all = root.FindAllBuildCache(TreeScope_Descendants, &view, &cache).map_err(com_error)?;
        let mut out = Vec::new();
        for i in 0..all.Length().map_err(com_error)? {
            let Ok(node) = all.GetElement(i) else { continue };
            let role = node.CachedControlType().map(role).unwrap_or("group");
            let name = node.CachedName().map(|n| n.to_string()).unwrap_or_default();
            let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
            // Layout boxes say nothing.
            if role == "group" && name.is_empty() {
                continue;
            }
            out.push(Element { node, role, name });
            if out.len() >= MAX_ELEMENTS {
                break;
            }
        }
        Ok(out)
    }
}

/// Nothing but the title bar's own buttons.
fn blind(found: &[Element]) -> bool {
    found.iter().all(|e| matches!(e.name.as_str(), "" | "System" | "Minimize" | "Maximize" | "Restore" | "Close"))
}

fn pattern<T: Interface>(node: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Option<T> {
    unsafe { node.GetCurrentPattern(id).ok()?.cast().ok() }
}

fn is_password(node: &IUIAutomationElement) -> bool {
    unsafe { node.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true) }
}

fn value_of(e: &Element) -> Option<String> {
    if !matches!(e.role, "edit" | "document" | "combo" | "cell") || is_password(&e.node) {
        return None;
    }
    unsafe {
        if let Some(v) = pattern::<IUIAutomationValuePattern>(&e.node, UIA_ValuePatternId) {
            if let Ok(text) = v.CurrentValue() {
                return Some(text.to_string());
            }
        }
        let text = pattern::<IUIAutomationTextPattern>(&e.node, UIA_TextPatternId)?;
        text.DocumentRange().ok()?.GetText(4000).ok().map(|t| t.to_string())
    }
}

fn read_window(w: &Window) -> Result<Value, String> {
    // Browsers only build a page's controls once somebody asks, so ask, wait, then read.
    let first = SEEN.lock().unwrap_or_else(|p| p.into_inner()).as_ref().is_none_or(|m| !m.contains_key(&(w.hwnd.0 as isize)));
    if first {
        elements(w.hwnd)?;
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
    let found = elements(w.hwnd)?;
    let mut lines = vec![format!("window {} \"{}\" ({})", w.hwnd.0 as usize, w.title, w.app)];
    for (i, e) in found.iter().enumerate() {
        let mut line = format!("e{} {} \"{}\"", i + 1, e.role, e.name);
        if let Some(v) = value_of(e).filter(|v| !v.is_empty()) {
            let shown: String = v.chars().take(if e.role == "document" { 2000 } else { 200 }).collect();
            line.push_str(&format!(" = {shown:?}"));
        }
        if unsafe { e.node.CurrentIsEnabled() }.is_ok_and(|b| !b.as_bool()) {
            line.push_str(" (off)");
        }
        lines.push(line);
    }
    if blind(&found) {
        lines.push(BLIND.to_string());
    }
    SEEN.lock()
        .unwrap_or_else(|p| p.into_inner())
        .get_or_insert_default()
        .insert(w.hwnd.0 as isize, found.iter().map(|e| (e.role.to_string(), e.name.clone())).collect());
    Ok(json!({"ok": true, "screen": super::sanitize_exec_output(&lines.join("\n"))}))
}

/// The control `args.element` ("e12") pointed at when the window was last read.
fn element(w: &Window, args: &Value) -> Result<Element, String> {
    let index = args["element"]
        .as_str()
        .and_then(|s| s.trim().trim_start_matches('e').parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1))
        .ok_or("this needs args.element, like e12 from read_window")?;
    let was = SEEN
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .and_then(|m| m.get(&(w.hwnd.0 as isize)).and_then(|v| v.get(index).cloned()))
        .ok_or("read_window first, then use an element from it")?;
    let mut now = elements(w.hwnd)?;
    let same = |e: &Element| e.role == was.0 && e.name == was.1;
    if now.get(index).is_some_and(same) {
        return Ok(now.swap_remove(index));
    }
    let moved: Vec<usize> = (0..now.len()).filter(|&i| same(&now[i])).collect();
    match moved[..] {
        [i] if !was.1.is_empty() => Ok(now.swap_remove(i)),
        _ => Err("the window changed: read_window again".to_string()),
    }
}

fn press_control(node: &IUIAutomationElement) -> Result<&'static str, String> {
    let failed = |e: windows::core::Error| format!("it did not react: {}", e.message());
    unsafe {
        if let Some(p) = pattern::<IUIAutomationInvokePattern>(node, UIA_InvokePatternId) {
            p.Invoke().map_err(failed)?;
            return Ok("pressed");
        }
        if let Some(p) = pattern::<IUIAutomationTogglePattern>(node, UIA_TogglePatternId) {
            p.Toggle().map_err(failed)?;
            return Ok("toggled");
        }
        if let Some(p) = pattern::<IUIAutomationSelectionItemPattern>(node, UIA_SelectionItemPatternId) {
            p.Select().map_err(failed)?;
            return Ok("selected");
        }
        if let Some(p) = pattern::<IUIAutomationExpandCollapsePattern>(node, UIA_ExpandCollapsePatternId) {
            if p.CurrentExpandCollapseState().map_err(failed)? == ExpandCollapseState_Collapsed {
                p.Expand().map_err(failed)?;
            } else {
                p.Collapse().map_err(failed)?;
            }
            return Ok("opened or closed");
        }
        if let Some(p) = pattern::<IUIAutomationLegacyIAccessiblePattern>(node, UIA_LegacyIAccessiblePatternId) {
            p.DoDefaultAction().map_err(failed)?;
            return Ok("pressed");
        }
    }
    Err("that control cannot be pressed in the background".to_string())
}

/// The window that takes keys for this control: its own, or the one with the caret.
fn key_target(w: &Window, node: Option<&IUIAutomationElement>) -> HWND {
    if let Some(own) = node.and_then(|n| unsafe { n.CurrentNativeWindowHandle().ok() }).filter(|h| !h.0.is_null()) {
        return own;
    }
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let thread = unsafe { GetWindowThreadProcessId(w.hwnd, None) };
    if unsafe { GetGUIThreadInfo(thread, &mut info) }.is_ok() && !info.hwndFocus.0.is_null() {
        return info.hwndFocus;
    }
    w.hwnd
}

fn post(to: HWND, message: u32, wparam: usize) -> Result<(), String> {
    unsafe { PostMessageW(Some(to), message, WPARAM(wparam), LPARAM(1)) }.map_err(|e| format!("the window did not take the key: {}", e.message()))
}

/// The control's own window, when it is an ordinary or rich text box that may be written to.
fn edit_box(node: &IUIAutomationElement) -> Option<HWND> {
    let own = unsafe { node.CurrentNativeWindowHandle().ok()? };
    if own.0.is_null() {
        return None;
    }
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(own, &mut buf) }.max(0) as usize;
    let class = String::from_utf16_lossy(&buf[..len]).to_ascii_lowercase();
    // 0x0800 = ES_READONLY.
    let writable = unsafe { GetWindowLongPtrW(own, GWL_STYLE) } & 0x0800 == 0;
    (writable && (class == "edit" || class.starts_with("richedit"))).then_some(own)
}

fn send(to: HWND, message: u32, wparam: usize, lparam: isize) -> Result<(), String> {
    let done = unsafe { SendMessageTimeoutW(to, message, WPARAM(wparam), LPARAM(lparam), SMTO_ABORTIFHUNG, 5000, None) };
    if done.0 == 0 {
        return Err("that app is not responding".to_string());
    }
    Ok(())
}

fn type_into(w: &Window, e: &Element, text: &str, append: bool) -> Result<&'static str, String> {
    if is_password(&e.node) {
        return Err("blocked: password boxes are for your person only".to_string());
    }
    // A real Windows text box takes messages, which moves nothing else. Measured: Notepad's
    // SetValue grabs the focus, these do not.
    if let Some(edit) = edit_box(&e.node) {
        let text = wide(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
        let end = if append { usize::MAX } else { 0 };
        send(edit, EM_SETSEL, end, -1)?;
        send(edit, EM_REPLACESEL, 1, text.as_ptr() as isize)?;
        return Ok("set");
    }
    unsafe {
        if let Some(v) = pattern::<IUIAutomationValuePattern>(&e.node, UIA_ValuePatternId) {
            if !v.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true) {
                let full = if append { v.CurrentValue().map(|c| c.to_string()).unwrap_or_default() + text } else { text.to_string() };
                if v.SetValue(&BSTR::from(full.replace("\r\n", "\n").replace('\n', "\r\n").as_str())).is_ok() {
                    return Ok("set");
                }
            }
        }
    }
    let to = key_target(w, Some(&e.node));
    for unit in text.replace("\r\n", "\n").replace('\n', "\r").encode_utf16() {
        post(to, WM_CHAR, unit as usize)?;
    }
    Ok("typed")
}

fn virtual_key(key: &str) -> Option<usize> {
    Some(match key {
        "enter" => 0x0D,
        "tab" => 0x09,
        "escape" | "esc" => 0x1B,
        "space" => 0x20,
        "backspace" => 0x08,
        "delete" => 0x2E,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        _ => return None,
    })
}

fn blind_window(w: &Window) -> Result<(), String> {
    if blind(&elements(w.hwnd)?) {
        return Ok(());
    }
    Err("this window has controls: read_window and use an element".to_string())
}

/// Click a spot in the picture of a window, by posting the click to whatever part is there.
fn click_at(w: &Window, x: i64, y: i64) -> Result<&'static str, String> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(w.hwnd, &mut r).map_err(|e| e.message())?;
        let step = ((r.right - r.left) as usize).div_ceil(1280).max(1) as i64;
        let screen = POINT { x: r.left + (x * step) as i32, y: r.top + (y * step) as i32 };
        if screen.x < r.left || screen.x >= r.right || screen.y < r.top || screen.y >= r.bottom {
            return Err("that spot is outside the window".to_string());
        }
        let mut part = w.hwnd;
        loop {
            let mut at = screen;
            let _ = ScreenToClient(part, &mut at);
            let child = ChildWindowFromPointEx(part, at, CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT);
            if child.0.is_null() || child == part {
                let spot = LPARAM((((at.y as u16 as u32) << 16) | at.x as u16 as u32) as isize);
                for (message, held) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)] {
                    PostMessageW(Some(part), message, WPARAM(held), spot).map_err(|e| format!("the window did not take the click: {}", e.message()))?;
                }
                BY_SIGHT.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_default().insert(w.hwnd.0 as isize, part.0 as isize);
                return Ok("clicked");
            }
            part = child;
        }
    }
}

/// Ctrl plus one key. The key state is set on the app's own input queue, never the person's.
fn ctrl_key(w: &Window, to: HWND, code: usize) -> Result<(), String> {
    unsafe {
        let theirs = GetWindowThreadProcessId(w.hwnd, None);
        if GetWindowThreadProcessId(GetForegroundWindow(), None) == theirs {
            return Err("your person is using that app right now: try again later or use its button".to_string());
        }
        let mine = GetCurrentThreadId();
        // A message queue of our own, which attaching needs.
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        if !AttachThreadInput(mine, theirs, true).as_bool() {
            return Err("that app does not take shortcuts in the background: use its menu or button".to_string());
        }
        let mut before = [0u8; 256];
        let done = GetKeyboardState(&mut before).map_err(|e| e.message()).and_then(|_| {
            let mut held = before;
            held[0x11] |= 0x80;
            SetKeyboardState(&held).map_err(|e| e.message())?;
            let sent = post(to, WM_KEYDOWN, code).and_then(|_| post(to, WM_KEYUP, code));
            std::thread::sleep(std::time::Duration::from_millis(200));
            let _ = SetKeyboardState(&before);
            sent
        });
        let _ = AttachThreadInput(mine, theirs, false);
        done
    }
}

/// A picture of one window, covered or not, at most 1280 wide.
fn picture(w: &Window) -> Result<(u32, u32, Vec<u8>), String> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(w.hwnd, &mut r).map_err(|e| e.message())?;
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        if width <= 0 || height <= 0 || IsIconic(w.hwnd).as_bool() {
            return Err("that window is minimised, so there is no picture of it".to_string());
        }
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        // 2 = PW_RENDERFULLCONTENT, for apps drawn by the graphics card.
        let drawn = PrintWindow(w.hwnd, memory, PRINT_WINDOW_FLAGS(2)).as_bool();
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; width as usize * height as usize * 4];
        SelectObject(memory, old);
        let lines = GetDIBits(memory, bitmap, 0, height as u32, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        if !drawn || lines == 0 {
            return Err("Windows would not draw that window".to_string());
        }
        let step = (width as usize).div_ceil(1280).max(1);
        let (out_w, out_h) = (width as usize / step, height as usize / step);
        let mut rgb = Vec::with_capacity(out_w * out_h * 3);
        for y in 0..out_h {
            for x in 0..out_w {
                let i = (y * step * width as usize + x * step) * 4;
                rgb.extend_from_slice(&[bgra[i + 2], bgra[i + 1], bgra[i]]);
            }
        }
        Ok((out_w as u32, out_h as u32, encode_rgb_png(out_w as u32, out_h as u32, &rgb)))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Where Windows keeps programs that are not on the PATH (browsers, Office).
fn app_path(program: &str) -> Option<String> {
    let key = wide(&format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{program}"));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|hive| {
        let mut buf = [0u16; 520];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let found = unsafe { RegGetValueW(hive, PCWSTR(key.as_ptr()), None, RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
        found.is_ok().then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]).trim_matches('"').to_string())
    })
}

/// The ordinary rights of the signed-in person, when this process holds more.
fn ordinary_token() -> Result<Option<HANDLE>, String> {
    let failed = |e: windows::core::Error| format!("could not open it with ordinary rights: {}", e.message());
    unsafe {
        let mut mine = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut mine).map_err(failed)?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        let read = GetTokenInformation(mine, TokenElevation, Some((&mut elevation as *mut TOKEN_ELEVATION).cast()), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut size);
        let _ = CloseHandle(mine);
        read.map_err(failed)?;
        if elevation.TokenIsElevated == 0 {
            return Ok(None);
        }
        // The desktop shell runs with the person's ordinary token.
        let shell = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid_of(GetShellWindow())).map_err(failed)?;
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(shell, TOKEN_DUPLICATE | TOKEN_QUERY, &mut token);
        let _ = CloseHandle(shell);
        opened.map_err(failed)?;
        let mut copy = HANDLE::default();
        let copied = DuplicateTokenEx(token, TOKEN_ALL_ACCESS, None, SecurityImpersonation, TokenPrimary, &mut copy);
        let _ = CloseHandle(token);
        copied.map_err(failed)?;
        Ok(Some(copy))
    }
}

/// Start a program behind everything else, without giving it the focus.
fn open_app(args: &Value) -> Result<Value, String> {
    let program = args["program"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("open_app needs args.program, like notepad.exe")?;
    let program = program_name(program);
    if !crate::cli_anything::is_safe_binary_name(&program) || !program.to_ascii_lowercase().ends_with(".exe") {
        return Err("blocked: name an installed app, like notepad.exe".to_string());
    }
    if let Some(why) = closed("", &program) {
        return Err(format!("blocked: {why}"));
    }
    let low = program.to_ascii_lowercase();
    if ["setup", "install", "msiexec"].iter().any(|w| low.contains(w)) && args["confirmed"].is_null() {
        return Ok(waiting(&format!("Start the installer {program}?")));
    }
    let mut command = format!("\"{}\"", app_path(&program).unwrap_or_else(|| program.clone()));
    for a in args["args"].as_array().into_iter().flatten() {
        let a = a.as_str().ok_or("open_app args must be strings")?;
        if a.contains('"') || !super::ui::may_open_with(a) {
            return Err("blocked: pass a document or a web address only; use run for anything else".to_string());
        }
        command.push_str(&format!(" \"{a}\""));
    }
    let before: Vec<isize> = windows_open().iter().map(|w| w.hwnd.0 as isize).collect();
    let startup = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_SHOWNOACTIVATE.0 as u16,
        ..Default::default()
    };
    let mut process = PROCESS_INFORMATION::default();
    let mut line = wide(&command);
    let failed = |e: windows::core::Error| format!("could not start {program}: {}", e.message());
    unsafe {
        match ordinary_token()? {
            Some(token) => {
                let started = CreateProcessWithTokenW(token, Default::default(), None, Some(PWSTR(line.as_mut_ptr())), Default::default(), None, None, &startup, &mut process);
                let _ = CloseHandle(token);
                started.map_err(failed)?;
            }
            None => CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, false, Default::default(), None, None, &startup, &mut process).map_err(failed)?,
        }
        let _ = CloseHandle(process.hProcess);
        let _ = CloseHandle(process.hThread);
    }
    for _ in 0..150 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        // A browser that is already open asks to come forward; Windows refuses and flashes its
        // taskbar button instead, which pulls at the person's eye. Stop that.
        for w in windows_open().iter().filter(|w| w.app.eq_ignore_ascii_case(&program)) {
            let calm = FLASHWINFO { cbSize: std::mem::size_of::<FLASHWINFO>() as u32, hwnd: w.hwnd, dwFlags: FLASHW_STOP, uCount: 0, dwTimeout: 0 };
            unsafe {
                let _ = FlashWindowEx(&calm);
            }
        }
        if let Some(w) = windows_open().into_iter().find(|w| !before.contains(&(w.hwnd.0 as isize))) {
            unsafe {
                let _ = SetWindowPos(w.hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                // No taskbar button either. The shell adds it a moment after the window shows.
                if let Ok(bar) = CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER) {
                    let _ = bar.HrInit();
                    for _ in 0..3 {
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        let _ = bar.DeleteTab(w.hwnd);
                    }
                }
            }
            return Ok(json!({"ok": true, "window": (w.hwnd.0 as usize).to_string(), "title": w.title}));
        }
    }
    Ok(json!({"ok": true, "note": "started, but no new window yet: check windows"}))
}

fn run(method: &str, args: &Value) -> Result<Value, String> {
    match method {
        "windows" => {
            let lines: Vec<String> = windows_open()
                .iter()
                .map(|w| match closed(&w.title, &w.app) {
                    Some(_) => format!("(a closed window: {})", w.app),
                    None => format!("{} | {} | {}", w.hwnd.0 as usize, w.title, w.app),
                })
                .collect();
            Ok(json!({"ok": true, "screen": lines.join("\n")}))
        }
        "open_app" => open_app(args),
        "read_window" => read_window(&window(args)?),
        "screenshot" => {
            let w = window(args)?;
            let (width, height, png) = picture(&w)?;
            Ok(json!({"ok": true, "width": width, "height": height, "blind": blind(&elements(w.hwnd)?), "frame": encode_base64(&png)}))
        }
        "click" | "type_text" | "press" => {
            let w = window(args)?;
            let found = match args["element"].as_str() {
                Some(_) => Some(element(&w, args)?),
                None if method == "press" => None,
                None if method == "click" && args["x"].is_i64() => {
                    blind_window(&w)?;
                    None
                }
                None if method == "type_text" && BY_SIGHT.lock().unwrap_or_else(|p| p.into_inner()).as_ref().is_some_and(|m| m.contains_key(&(w.hwnd.0 as isize))) => {
                    blind_window(&w)?;
                    None
                }
                None => return Err("this needs args.element, like e12 from read_window".to_string()),
            };
            let by_sight = method == "click" && found.is_none();
            let spot = BY_SIGHT.lock().unwrap_or_else(|p| p.into_inner()).as_ref().and_then(|m| m.get(&(w.hwnd.0 as isize)).copied());
            // A key with no control named goes to whatever has the caret.
            // By sight there is no real label: the model's own words decide, after one yes per window.
            let (role, name) = found.as_ref().map_or(if by_sight { ("spot", args["text"].as_str().unwrap_or("")) } else { ("window", "") }, |e| (e.role, e.name.as_str()));
            // 0x0004 = ES_MULTILINE: only there is Enter just a new line.
            let multiline = found.as_ref().and_then(|e| edit_box(&e.node)).is_some_and(|h| unsafe { GetWindowLongPtrW(h, GWL_STYLE) } & 0x0004 != 0);
            let gate = match role {
                _ if multiline => "document",
                "document" => "page",
                other => other,
            };
            let first_by_sight = || (by_sight && spot.is_none()).then(|| format!("Let your assistant click by sight in {}, starting with \"{name}\"?", w.title));
            if let Some(question) = needs_yes(method, gate, name, &w.title, args).or_else(first_by_sight) {
                // A heading, or the page itself, called "Order form" buys nothing: say so instead of
                // asking. Nothing is pressed, since a default action on text can reach a button behind it.
                let wording = found.as_ref().filter(|e| matches!(e.role, "text" | "document"));
                if method == "click" && wording.is_some_and(|e| pattern::<IUIAutomationInvokePattern>(&e.node, UIA_InvokePatternId).is_none()) {
                    return Err(format!("\"{name}\" is wording on the page, not a button or link. Press the control itself."));
                }
                if args["confirmed"].as_str() != Some(question.as_str()) {
                    return Ok(waiting(&question));
                }
            }
            let did = match (method, &found) {
                // "Clicking" a writing area only gives it the keyboard, which is the person's: LibreOffice's
                // did exactly that, and what they were typing went into the document.
                ("click", Some(e)) if matches!(e.role, "document" | "edit") => {
                    return Err("that is a writing area: use type_text on it, no click is needed".to_string())
                }
                ("click", Some(e)) => press_control(&e.node)?,
                ("click", None) => click_at(&w, args["x"].as_i64().unwrap_or(-1), args["y"].as_i64().ok_or("click needs args.x and args.y")?)?,
                ("type_text", None) => {
                    let to = HWND(spot.unwrap_or(w.hwnd.0 as isize) as *mut _);
                    for unit in args["text"].as_str().ok_or("type_text needs args.text")?.replace("\r\n", "\n").replace('\n', "\r").encode_utf16() {
                        post(to, WM_CHAR, unit as usize)?;
                    }
                    "typed"
                }
                ("type_text", Some(e)) => {
                    let text = args["text"].as_str().ok_or("type_text needs args.text")?;
                    // A web address for the browser's own bar means "go there". Edge ignores a
                    // posted Enter there, and a real one waits for a yes, so open it as open_app does.
                    if e.name == "Address and search bar" && matches!(w.app.to_ascii_lowercase().as_str(), "msedge.exe" | "chrome.exe") && super::ui::is_web_address(text) {
                        open_app(&json!({"program": w.app, "args": [text]}))?;
                        "opened that address in a new tab: list windows and read_window to see the page, no Enter needed"
                    } else {
                        type_into(&w, e, text, args["append"] == true)?
                    }
                }
                _ => {
                    let key = args["key"].as_str().unwrap_or("").to_ascii_lowercase();
                    let (ctrl, key) = match key.strip_prefix("ctrl+") {
                        Some(rest) => (true, rest),
                        None => (false, key.as_str()),
                    };
                    // The clipboard is the person's: no copy, cut or paste.
                    if ctrl && matches!(key, "c" | "v" | "x") {
                        return Err("blocked: the clipboard belongs to your person; use type_text".to_string());
                    }
                    let letter = (ctrl && key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric()).then(|| key.as_bytes()[0].to_ascii_uppercase() as usize);
                    let code = letter.or_else(|| virtual_key(key)).ok_or("press takes enter, tab, escape, space, backspace, delete, arrows, home, end, pageup, pagedown or ctrl+ a letter")?;
                    let to = match (&found, spot) {
                        (None, Some(part)) => HWND(part as *mut _),
                        _ => key_target(&w, found.as_ref().map(|e| &e.node)),
                    };
                    if ctrl {
                        ctrl_key(&w, to, code)?;
                    } else {
                        post(to, WM_KEYDOWN, code)?;
                        post(to, WM_KEYUP, code)?;
                    }
                    "pressed the key"
                }
            };
            std::thread::sleep(std::time::Duration::from_millis(250));
            let frame = picture(&w).ok().map(|(_, _, png)| encode_base64(&png));
            Ok(json!({"ok": true, "did": did, "control": name, "frame": frame}))
        }
        other => Err(format!("unsupported background action '{other}'")),
    }
}

pub fn execute(method: &str, args: &Value) -> Result<Value, String> {
    // A hung app must not hold up the computer's other requests.
    let (done, wait) = std::sync::mpsc::channel();
    let (method, args) = (method.to_string(), args.clone());
    std::thread::spawn(move || unsafe {
        // The node agent already runs in the person's session; each call sets up COM for its thread.
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        // Pictures and click spots are in real pixels, also on scaled screens.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = done.send(run(&method, &args));
        if com.is_ok() {
            CoUninitialize();
        }
    });
    wait.recv_timeout(std::time::Duration::from_secs(25))
        .unwrap_or_else(|_| Err("that app did not answer in time: read the window again to see what happened".to_string()))
}

/// The node agent holds administrator rights for IT work. The assistant's own
/// programs and files must not: hand them to a copy of Ergon started with the
/// person's ordinary rights. `None` when this process has no extra rights.
pub fn as_person(method: &str, params: &Value, tracker: &super::ActiveChildTracker) -> Option<Result<Value, String>> {
    match ordinary_token() {
        Ok(None) => None,
        Ok(Some(token)) => Some(hand_over(token, method, params, tracker)),
        Err(e) => Some(Err(e)),
    }
}

fn hand_over(token: HANDLE, method: &str, params: &Value, tracker: &super::ActiveChildTracker) -> Result<Value, String> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("ergon-as-person-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let done = (|| {
        std::fs::write(dir.join("ask.json"), json!({"method": method, "params": params}).to_string()).map_err(|e| e.to_string())?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut line = wide(&format!("\"{}\" as-person \"{}\"", exe.display(), dir.display()));
        let startup = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, dwFlags: STARTF_USESHOWWINDOW, wShowWindow: SW_HIDE.0 as u16, ..Default::default() };
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessWithTokenW(token, Default::default(), None, Some(PWSTR(line.as_mut_ptr())), CREATE_NO_WINDOW, None, None, &startup, &mut process)
                .map_err(|e| format!("could not run it with ordinary rights: {}", e.message()))?;
            tracker.register(process.dwProcessId);
            let wait = params["timeout_ms"].as_u64().unwrap_or(60_000).min(600_000) as u32 + 10_000;
            if WaitForSingleObject(process.hProcess, wait).0 != 0 {
                let _ = TerminateProcess(process.hProcess, 1);
            }
            tracker.unregister(process.dwProcessId);
            let _ = CloseHandle(process.hProcess);
            let _ = CloseHandle(process.hThread);
        }
        let said = std::fs::read(dir.join("said.json")).map_err(|_| "it was stopped before it finished".to_string())?;
        let said: Value = serde_json::from_slice(&said).map_err(|e| e.to_string())?;
        match said["error"].as_str() {
            Some(e) => Err(e.to_string()),
            None => Ok(said["ok"].clone()),
        }
    })();
    unsafe {
        let _ = CloseHandle(token);
    }
    let _ = std::fs::remove_dir_all(&dir);
    done
}

/// The other side of `as_person`: `ergon as-person <dir>`.
pub fn as_person_child(dir: &std::path::Path) -> i32 {
    // Everything started from here ends with this process, so Stop reaches it.
    unsafe {
        if let Ok(job) = CreateJobObjectW(None, None) {
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(), std::mem::size_of_val(&limits) as u32);
            let _ = AssignProcessToJobObject(job, GetCurrentProcess());
        }
    }
    let Ok(ask) = std::fs::read(dir.join("ask.json")) else { return 2 };
    let Ok(ask) = serde_json::from_slice::<Value>(&ask) else { return 2 };
    let p = &ask["params"];
    let done = match ask["method"].as_str().unwrap_or("") {
        "exec.run" => super::run_bounded_exec(p, &Default::default(), None),
        "fs.read" => super::run_fs_read(p),
        "fs.write" => super::run_fs_write(p),
        "fs.find" => super::run_fs_find(p),
        other => Err(format!("unsupported '{other}'")),
    };
    let said = match done {
        Ok(v) => json!({"ok": v}),
        Err(e) => json!({"error": e}),
    };
    i32::from(std::fs::write(dir.join("said.json"), said.to_string()).is_err())
}
