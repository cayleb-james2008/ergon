//! Background computer use: the agent works in the employee's apps without the
//! mouse, the keyboard or the focus. This file is the part every platform shares:
//! which windows stay closed and which steps wait for the person.

use serde_json::{json, Value};

/// Shells, system tools and Ergon itself (the agent must not press its own approval).
const CLOSED_APPS: &[&str] = &[
    "cmd", "powershell", "pwsh", "powershell_ise", "windowsterminal", "wt", "openconsole", "conhost", "wsl",
    "bash", "regedit", "mmc", "wscript", "cscript", "mshta", "rundll32", "ergon", "ergon-desktop",
    "python", "pythonw", "py", "node", "perl", "ruby", "java", "javaw", "schtasks", "reg",
];

/// The program behind the name a person would say.
pub fn program_name(asked: &str) -> String {
    let low = asked.trim().to_lowercase();
    let known = match low.strip_suffix(".exe").unwrap_or(&low) {
        "calculator" | "calc" => "calc",
        "word" | "microsoft word" => "winword",
        "excel" | "microsoft excel" => "excel",
        "outlook" | "microsoft outlook" => "outlook",
        "powerpoint" => "powerpnt",
        "edge" | "microsoft edge" => "msedge",
        "google chrome" => "chrome",
        "paint" => "mspaint",
        _ if low.contains('.') => return asked.trim().to_string(),
        _ => return format!("{}.exe", asked.trim()),
    };
    format!("{known}.exe")
}

/// What an app may be started with: a web address or a document, never switches or scripts.
pub fn may_open_with(arg: &str) -> bool {
    let low = arg.to_ascii_lowercase();
    if low.starts_with("https://") || low.starts_with("http://") {
        return true;
    }
    const DOCUMENTS: &[&str] = &["txt", "md", "csv", "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "rtf", "png", "jpg", "jpeg"];
    !low.starts_with(['-', '/'])
        && low.rsplit_once('.').is_some_and(|(_, ext)| DOCUMENTS.contains(&ext))
        && !super::is_sensitive_fs_path(std::path::Path::new(arg))
}

/// One web address and nothing else: not a search, not two lines.
pub fn is_web_address(text: &str) -> bool {
    (text.starts_with("http://") || text.starts_with("https://")) && !text.contains(char::is_whitespace)
}

/// Why a window or program is closed to the agent, if it is.
pub fn closed(title: &str, app: &str) -> Option<&'static str> {
    let stem = app.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
    let stem = stem.strip_suffix(".exe").unwrap_or(&stem);
    if CLOSED_APPS.contains(&stem) {
        return Some("system tools and Ergon stay closed");
    }
    if title.to_ascii_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == "ergon") {
        return Some("Ergon's own windows stay closed");
    }
    super::is_sensitive_window(title, app).map(|_| "passwords and sign-in prompts stay closed")
}

// shortcut: English, Spanish, French, German, Italian and Portuguese; add a language when a PC needs it.
const RISKY_WORDS: &[&str] = &[
    "send", "delete", "remove", "discard", "erase", "format", "pay", "payment", "buy", "purchase", "order",
    "checkout", "transfer", "submit", "post", "publish", "share", "upload", "install", "uninstall", "run",
    "confirm", "approve", "accept", "agree", "allow", "sign", "yes", "ok", "reply", "forward",
    "enviar", "eliminar", "borrar", "quitar", "pagar", "comprar", "publicar", "compartir", "instalar", "aceptar", "confirmar", "firmar", "sí",
    "envoyer", "supprimer", "payer", "acheter", "publier", "partager", "installer", "accepter", "confirmer", "signer", "oui", "valider",
    "senden", "absenden", "löschen", "entfernen", "bezahlen", "kaufen", "bestellen", "veröffentlichen", "teilen", "installieren", "bestätigen", "akzeptieren", "ja",
    "invia", "inviare", "elimina", "rimuovi", "paga", "acquista", "pubblica", "condividi", "installa", "conferma", "accetta", "sì",
    "excluir", "apagar", "remover", "partilhar", "compartilhar", "aceitar", "assinar", "sim",
];

fn risky_name(name: &str) -> bool {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| RISKY_WORDS.contains(&w))
}

/// The step as a question for the person, when it has to wait for their yes.
/// `role` is "document" only for a real multi-line text box; a web page is "page".
/// `method` is click, type_text or press; `role` and `name` are read from the real
/// control at the moment of acting, never taken from the model.
pub fn needs_yes(method: &str, role: &str, name: &str, window: &str, args: &Value) -> Option<String> {
    let key = args["key"].as_str().unwrap_or("").to_ascii_lowercase();
    let ask = match method {
        // A button nobody can name could be anything.
        "click" if name.trim().is_empty() => Some(format!("Press an unlabelled {role} in {window}?")),
        "click" if risky_name(name) => Some(format!("Press \"{name}\" in {window}?")),
        // Outside a document, a new line is the Enter that sends or submits.
        "type_text" if role != "document" && args["text"].as_str().is_some_and(|t| t.contains('\n')) => {
            Some(format!("Type and press Enter in {window}?"))
        }
        // Ctrl+Enter sends and Ctrl+D deletes in mail programs.
        "press" if matches!(key.as_str(), "ctrl+enter" | "ctrl+d" | "ctrl+delete") => Some(format!("Press {key} in {window}?")),
        // A key can set a button off too (a plain Windows one even with Ctrl held), so the card names it.
        "press" if matches!(key.as_str(), "enter" | "space" | "ctrl+space" | "delete") && !matches!(role, "document" | "edit") => {
            Some(match name.trim() {
                label if role == "button" && !label.is_empty() => format!("Press {key} on \"{label}\" in {window}?"),
                _ => format!("Press {key} in {window}?"),
            })
        }
        "press" if key == "enter" && role == "edit" => Some(format!("Press Enter to submit in {window}?")),
        _ => None,
    };
    ask
}

/// The answer the node gives instead of acting. `confirm` goes back on the
/// approved call, so a yes covers exactly this step.
pub fn waiting(question: &str) -> Value {
    json!({"ok": false, "needs_yes": question})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risky_steps_wait_and_plain_ones_do_not() {
        let none = json!({});
        assert!(needs_yes("click", "button", "Send (Ctrl+Enter)", "Mail", &none).is_some());
        for key in ["space", "ctrl+space"] {
            let ask = needs_yes("press", "button", "Submit order", "Log", &json!({"key": key}));
            assert_eq!(ask, Some(format!("Press {key} on \"Submit order\" in Log?")));
        }
        assert!(needs_yes("click", "button", "", "Mail", &none).is_some());
        assert!(needs_yes("click", "button", "Bold", "Word", &none).is_none());
        assert!(needs_yes("click", "button", "Posters", "Word", &none).is_none(), "whole words only");
        assert!(needs_yes("press", "edit", "Name", "Form", &json!({"key": "Enter"})).is_some());
        assert!(needs_yes("press", "document", "Text", "Notepad", &json!({"key": "enter"})).is_none());
        assert!(needs_yes("type_text", "edit", "Message", "Chat", &json!({"text": "hi\n"})).is_some());
        assert!(needs_yes("type_text", "document", "Text", "Notepad", &json!({"text": "a\nb"})).is_none());
    }

    #[test]
    fn a_web_page_is_not_a_text_box_and_apps_take_documents_only() {
        assert!(needs_yes("press", "page", "Order", "Form", &json!({"key": "enter"})).is_some());
        assert!(needs_yes("type_text", "page", "Chat", "Chat", &json!({"text": "hi\n"})).is_some());
        assert!(may_open_with("https://example.com/a") && may_open_with("C:\\Users\\me\\Quote.docx"));
        for bad in ["-c", "/c", "import os", "C:\\x\\run.bat", "--remote-debugging-port=1", "a.ps1"] {
            assert!(!may_open_with(bad), "{bad}");
        }
        assert!(closed("", "python.exe").is_some());
        assert!(is_web_address("https://example.com/a?b=1"));
        assert!(!is_web_address("how to pay https://x") && !is_web_address("https://x\n"));
    }

    #[test]
    fn spoken_names_shortcuts_and_other_languages() {
        assert_eq!(program_name("Calculator.exe"), "calc.exe");
        assert_eq!(program_name("Word"), "winword.exe");
        assert_eq!(program_name("notepad"), "notepad.exe");
        for label in ["Enviar", "Löschen", "Envoyer le message", "Excluir"] {
            assert!(needs_yes("click", "button", label, "Mail", &json!({})).is_some(), "{label}");
        }
        assert!(needs_yes("press", "document", "", "Mail", &json!({"key": "Ctrl+Enter"})).is_some());
        assert!(needs_yes("press", "document", "", "Notepad", &json!({"key": "ctrl+s"})).is_none());
    }

    #[test]
    fn shells_ergon_and_password_prompts_are_closed() {
        assert!(closed("Administrator: x", "C:\\Windows\\System32\\cmd.exe").is_some());
        assert!(closed("Ergon - Google Chrome", "chrome.exe").is_some());
        assert!(closed("Windows Security", "x.exe").is_some());
        assert!(closed("Untitled - Notepad", "Notepad.exe").is_none());
        assert!(closed("Ergonomics.docx - Word", "winword.exe").is_none());
    }
}
