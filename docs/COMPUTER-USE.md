# Working in Windows apps in the background

The agent works in the apps on the employee's own paired computer while the employee keeps
using it. Their mouse, keyboard and focus are not touched.

## Decision (7 Dec 2026)

| Option | Verdict |
|---|---|
| UI Automation and window messages, in the person's own session | **Chosen.** Works with their open apps and sign-ins. |
| A second hidden desktop (`CreateDesktop`) | Rejected: Calculator still came to the front when started on it, and it cannot reach apps the person already has open. |
| A second user session, Windows Sandbox or a VM | Rejected: not their apps or accounts, and needs extra licences or Pro. |
| A ready-made driver (Windows-MCP, Ghost and others; a web search on 7 Dec, not tried here) | Not adopted: a second program to ship and vet beside Ergon for what Windows already gives. Windows-MCP reads the same UI Automation tree. pywinauto and Microsoft UFO were not evaluated. |
| Screenshot plus mouse coordinates | Not built: it moves the real mouse, and Ergon's model reads text only. |

Dependency: Microsoft's `windows` crate, pinned (MIT or Apache-2.0).

## How it works

`desktop_action` offers `windows`, `open_app`, `read_window`, `click`, `type_text`, `press` and
`screenshot`. They reach the node agent as `ui.*` (`src/desktop_driver/ui_windows.rs`).

- Read: the window's controls as text (`e12 button "Save"`).
- Act: the control's own UI Automation pattern, with automatic focusing switched off
  (`SetAutoSetFocus(false)`). Real Windows text boxes get `EM_REPLACESEL`.
- See: `PrintWindow` of that one window, shown in Live View. The model never receives the picture.
- Open: started without activation, behind other windows, with the person's ordinary rights.

Both focus rules were measured: without them, setting Notepad's text or pressing a Calculator
button took the person's keyboard.

## What waits for a yes

Decided in code from the control's real label at the moment of acting: send, delete, pay,
submit, install and the like; a control with no label; Enter outside a document.
Shells, system tools, password prompts, password boxes and Ergon's own windows stay closed.

## Limits

- Labels are matched in English.
- A new app appears behind the person's windows and in their taskbar. It is not invisible.
- No shortcuts such as Ctrl+S; use the menu or button.
- Apps that expose no controls (games, some custom-drawn tools) cannot be used.
- Not tested: Excel, LibreOffice, Outlook, Office dialogs, multiple monitors, a locked screen
  or a minimised target window.

## Proof

Windows 11 Home test machine, real hub, node agent and tool calls, with a scripted model at the
outside edge. A second program typed continuously in its own window and logged every focus
loss, cursor move, lost key and window appearing above it. Ten runs each:

| Task | Correct | Person disturbed |
|---|---|---|
| Write two lines in Notepad | 10/10 | 0 |
| 7 × 8 in Calculator | 10/10 | 0 |
| Fill an Edge web form and submit after approval | 10/10 | 0 |

The finished build then ran 11 of 11 (Notepad 5, Calculator 3, form 3) with the person's window
never even deactivated. The old mouse-based click, run as a control, was caught both times. Earlier runs on a heavily loaded
host had three Notepad failures (a call hung twice, a slow first start once); calls now give up
after 25 seconds and opening an app waits up to 15. In some early trials the test's typing program
never got the focus to begin with, so those measured nothing about disturbance.
