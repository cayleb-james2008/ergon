use serde_json::{json, Value};
use std::path::Path;

pub const TRAILER_MAGIC: &[u8; 9] = b"ERGONCFG1";
pub const MAX_TRAILER_JSON_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreconfiguredSetup {
    pub role: String,
    pub hub_url: String,
    pub hub_pubkey_hex: String,
    pub pair_token: String,
    /// One-string pairing code (or installer link) pasted by the employee; see `pairing`.
    pub pair_code: String,
    pub port: u16,
    pub phone_access: bool,
    pub admin_user: String,
    pub admin_password: String,
}

impl Default for PreconfiguredSetup {
    fn default() -> Self {
        Self {
            role: normalize_role("employee"),
            hub_url: String::new(),
            hub_pubkey_hex: String::new(),
            pair_token: String::new(),
            pair_code: String::new(),
            port: 8787,
            // Employee PCs only reach OUT to the hub, so they stay loopback-only unless `--phone`
            // is given. The hub edition must be reachable by employee PCs, so it defaults to on.
            phone_access: is_management_edition(),
            admin_user: String::new(),
            admin_password: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupCli {
    pub silent: bool,
    pub uninstall: bool,
    pub purge: bool,
    pub no_launch: bool,
    pub role: Option<String>,
    pub hub_url: Option<String>,
    pub hub_pubkey_hex: Option<String>,
    pub pair_token: Option<String>,
    pub pair_code: Option<String>,
    pub port: Option<u16>,
    pub phone_access: Option<bool>,
    pub install_dir: Option<String>,
    pub data_dir: Option<String>,
    pub admin_user: Option<String>,
    pub admin_password: Option<String>,
}

pub const fn is_management_edition() -> bool {
    cfg!(feature = "management-installer")
}

pub fn normalize_role(_raw: &str) -> String {
    if is_management_edition() {
        "host".to_string()
    } else {
        "employee".to_string()
    }
}

pub fn parse_cli_args(args: &[String]) -> SetupCli {
    let mut cli = SetupCli::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--silent" || a == "/S" || a == "/s" {
            cli.silent = true;
        } else if a == "--uninstall" {
            cli.uninstall = true;
        } else if a == "--purge" {
            cli.purge = true;
        } else if a == "--no-launch" {
            cli.no_launch = true;
        } else if a == "--no-phone" {
            cli.phone_access = Some(false);
        } else if a == "--phone" {
            cli.phone_access = Some(true);
        } else if let Some(v) = a.strip_prefix("--role=") {
            cli.role = Some(normalize_role(v));
        } else if a == "--role" {
            if let Some(v) = args.get(i + 1) {
                cli.role = Some(normalize_role(v));
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--hub=") {
            cli.hub_url = Some(v.trim().to_string());
        } else if a == "--hub" {
            if let Some(v) = args.get(i + 1) {
                cli.hub_url = Some(v.trim().to_string());
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--hub-pubkey=") {
            cli.hub_pubkey_hex = Some(v.trim().to_ascii_lowercase());
        } else if a == "--hub-pubkey" {
            if let Some(v) = args.get(i + 1) {
                cli.hub_pubkey_hex = Some(v.trim().to_ascii_lowercase());
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--admin-user=") {
            cli.admin_user = Some(v.trim().to_string());
        } else if a == "--admin-user" {
            if let Some(v) = args.get(i + 1) {
                cli.admin_user = Some(v.trim().to_string());
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--admin-password=") {
            cli.admin_password = Some(v.to_string());
        } else if a == "--admin-password" {
            if let Some(v) = args.get(i + 1) {
                cli.admin_password = Some(v.clone());
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--code=").or_else(|| a.strip_prefix("--pair-code=")) {
            cli.pair_code = Some(v.trim().to_string());
        } else if a == "--code" || a == "--pair-code" {
            if let Some(v) = args.get(i + 1) {
                cli.pair_code = Some(v.trim().to_string());
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--token=") {
            cli.pair_token = Some(v.trim().to_string());
        } else if a == "--token" {
            if let Some(v) = args.get(i + 1) {
                cli.pair_token = Some(v.trim().to_string());
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--port=") {
            if let Ok(p) = v.trim().parse::<u16>() {
                if p > 0 {
                    cli.port = Some(p);
                }
            }
        } else if a == "--port" {
            if let Some(v) = args.get(i + 1) {
                if let Ok(p) = v.trim().parse::<u16>() {
                    if p > 0 {
                        cli.port = Some(p);
                    }
                }
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--install-dir=") {
            if !v.trim().is_empty() {
                cli.install_dir = Some(v.trim().to_string());
            }
        } else if a == "--install-dir" {
            if let Some(v) = args.get(i + 1) {
                if !v.trim().is_empty() {
                    cli.install_dir = Some(v.trim().to_string());
                }
                i += 1;
            }
        } else if let Some(v) = a.strip_prefix("--data-dir=") {
            if !v.trim().is_empty() {
                cli.data_dir = Some(v.trim().to_string());
            }
        } else if a == "--data-dir" {
            if let Some(v) = args.get(i + 1) {
                if !v.trim().is_empty() {
                    cli.data_dir = Some(v.trim().to_string());
                }
                i += 1;
            }
        }
        i += 1;
    }
    cli
}

/// Returns `(base_bytes_without_trailer, Option<PreconfiguredSetup>)`.
pub fn parse_and_strip_trailer(bytes: &[u8]) -> (&[u8], Option<PreconfiguredSetup>) {
    let min_len = 4 + TRAILER_MAGIC.len();
    if bytes.len() < min_len {
        return (bytes, None);
    }
    let magic_start = bytes.len() - TRAILER_MAGIC.len();
    if &bytes[magic_start..] != TRAILER_MAGIC {
        return (bytes, None);
    }
    let len_start = magic_start - 4;
    let json_len = u32::from_le_bytes([
        bytes[len_start],
        bytes[len_start + 1],
        bytes[len_start + 2],
        bytes[len_start + 3],
    ]) as usize;
    if json_len == 0 || json_len > MAX_TRAILER_JSON_BYTES || json_len > len_start {
        return (bytes, None);
    }
    let json_start = len_start - json_len;
    let Ok(val) = serde_json::from_slice::<Value>(&bytes[json_start..len_start]) else {
        return (bytes, None);
    };
    if !val.is_object() {
        return (bytes, None);
    }
    let cfg = PreconfiguredSetup {
        role: normalize_role(val["role"].as_str().unwrap_or("employee")),
        hub_url: val["hub_url"].as_str().unwrap_or("").trim().to_string(),
        hub_pubkey_hex: val["hub_pubkey_hex"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase(),
        pair_token: val["pair_token"].as_str().unwrap_or("").trim().to_string(),
        pair_code: String::new(),
        port: val["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|&p| p > 0)
            .unwrap_or(8787),
        phone_access: val["phone_access"].as_bool().unwrap_or(is_management_edition()),
        admin_user: String::new(),
        admin_password: String::new(),
    };
    (&bytes[..json_start], Some(cfg))
}

#[allow(dead_code)]
pub fn append_trailer(base: &[u8], cfg: &PreconfiguredSetup) -> Result<Vec<u8>, String> {
    let json_bytes = serde_json::to_vec(&json!({
        "role": normalize_role(&cfg.role),
        "hub_url": cfg.hub_url.trim(),
        "hub_pubkey_hex": cfg.hub_pubkey_hex.trim(),
        "pair_token": cfg.pair_token.trim(),
        "port": if cfg.port > 0 { cfg.port } else { 8787 },
        "phone_access": cfg.phone_access,
    }))
    .map_err(|e| format!("serialize trailer config: {e}"))?;
    if json_bytes.len() > MAX_TRAILER_JSON_BYTES {
        return Err("trailer config exceeds maximum size".to_string());
    }
    let mut out = Vec::with_capacity(base.len() + json_bytes.len() + 4 + TRAILER_MAGIC.len());
    out.extend_from_slice(base);
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(TRAILER_MAGIC);
    Ok(out)
}

pub fn load_self_trailer(exe_path: &Path) -> Option<PreconfiguredSetup> {
    let bytes = std::fs::read(exe_path).ok()?;
    parse_and_strip_trailer(&bytes).1
}

pub fn merge_config(embedded: Option<&PreconfiguredSetup>, cli: &SetupCli) -> PreconfiguredSetup {
    let mut out = embedded.cloned().unwrap_or_default();
    out.role = normalize_role(cli.role.as_deref().unwrap_or(&out.role));
    if let Some(ref h) = cli.hub_url {
        out.hub_url = h.clone();
    }
    if let Some(ref p) = cli.hub_pubkey_hex {
        out.hub_pubkey_hex = p.clone();
    }
    if let Some(ref t) = cli.pair_token {
        out.pair_token = t.clone();
    }
    if let Some(ref c) = cli.pair_code {
        out.pair_code = c.clone();
    }
    if let Some(p) = cli.port {
        out.port = p;
    }
    if let Some(pa) = cli.phone_access {
        out.phone_access = pa;
    }
    if let Some(ref u) = cli.admin_user {
        out.admin_user = u.clone();
    }
    if let Some(ref pw) = cli.admin_password {
        out.admin_password = pw.clone();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailer_roundtrip_and_corruption_guards() {
        let base_pe = b"MZ\x90\x00FAKE_PE_BINARY_PAYLOAD";
        let expected_role = if is_management_edition() {
            "host"
        } else {
            "employee"
        };
        let cfg = PreconfiguredSetup {
            role: "host".to_string(),
            hub_url: "http://192.168.1.50:18411".to_string(),
            hub_pubkey_hex: "aa11bb22".repeat(8),
            pair_token: "ergd_test_token_123".to_string(),
            pair_code: String::new(),
            port: 9090,
            phone_access: false,
            admin_user: String::new(),
            admin_password: String::new(),
        };
        let with_trailer = append_trailer(base_pe, &cfg).unwrap();
        let (stripped, parsed) = parse_and_strip_trailer(&with_trailer);
        assert_eq!(stripped, base_pe);
        let p = parsed.unwrap();
        assert_eq!(p.role, expected_role);
        assert_eq!(p.hub_url, cfg.hub_url);
        assert_eq!(p.hub_pubkey_hex, cfg.hub_pubkey_hex);
        assert_eq!(p.pair_token, cfg.pair_token);
        assert_eq!(p.port, 9090);
        assert!(!p.phone_access);

        // Corrupt magic leaves base intact with None parsed
        let mut bad = with_trailer.clone();
        *bad.last_mut().unwrap() = b'9';
        let (raw2, parsed2) = parse_and_strip_trailer(&bad);
        assert_eq!(raw2, bad.as_slice());
        assert!(parsed2.is_none());

        // Oversized length rejected cleanly
        let mut huge = Vec::from(base_pe.as_slice());
        huge.extend_from_slice(&(99_999u32).to_le_bytes());
        huge.extend_from_slice(TRAILER_MAGIC);
        let (_, parsed3) = parse_and_strip_trailer(&huge);
        assert!(parsed3.is_none());
    }

    #[test]
    fn cli_args_and_edition_lock_cannot_escalate_employee_to_host() {
        let embedded = PreconfiguredSetup {
            role: "employee".to_string(),
            hub_url: "http://10.0.2.2:18411".to_string(),
            hub_pubkey_hex: "0123456789abcdef".repeat(4),
            pair_token: "ergd_abc".to_string(),
            pair_code: String::new(),
            port: 8787,
            phone_access: true,
            admin_user: String::new(),
            admin_password: String::new(),
        };
        let cli = parse_cli_args(&[
            "--silent".to_string(),
            "--role".to_string(),
            "manager".to_string(),
            "--port=8888".to_string(),
            "--no-phone".to_string(),
            "--no-launch".to_string(),
        ]);
        assert!(cli.silent);
        assert!(cli.no_launch);
        let merged = merge_config(Some(&embedded), &cli);
        if is_management_edition() {
            assert_eq!(merged.role, "host");
        } else {
            assert_eq!(merged.role, "employee");
        }
        assert_eq!(merged.port, 8888);
        assert!(!merged.phone_access);
        assert_eq!(merged.hub_url, "http://10.0.2.2:18411");
    }
}
