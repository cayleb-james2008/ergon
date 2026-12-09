//! Outbound Reverse Tunnel (RFC 6455 WebSocket + TLS/mTLS + Ed25519 auth + E2EE X25519/ChaCha20-Poly1305),
//! Node Daemon (`ergon node-agent`), Multiplexed JSON-RPC, Per-Node Single-Writer Lease Mutex,
//! Durable Outbox (`outbox.json`), and Dual-Sided Unbounded Hash-Chained Audit.

use crate::desktop_control;
use crate::desktop_driver::{
    self, decode_base64, encode_base64, run_bounded_exec, run_fs_list, run_fs_dirs, run_fs_read, run_fs_remove, run_fs_write,
    ActiveChildTracker,
};
use crate::receipts::sha256_hex;
use crate::records::now_millis;
use crate::sse::RunEventBus;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::tripwire;
use rcgen::{CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, KeyPair};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305};
use ring::agreement::{EphemeralPrivateKey, UnparsedPublicKey as AgreementPublicKey, X25519};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair as _, UnparsedPublicKey, ED25519};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_WS_FRAME_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_LEASE_TTL_MS: u64 = 120_000;

static RPC_SEQ: AtomicU64 = AtomicU64::new(1);
static WS_NONCE_CACHE: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// Tiny RFC 3174 SHA-1 (strictly for RFC 6455 Sec-WebSocket-Accept)
// ---------------------------------------------------------------------------

pub fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, val) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&val.to_be_bytes());
    }
    out
}

pub fn ws_accept_key(client_key: &str) -> String {
    let mut combined = client_key.trim().as_bytes().to_vec();
    combined.extend_from_slice(WS_GUID.as_bytes());
    encode_base64(&sha1_digest(&combined))
}

// ---------------------------------------------------------------------------
// Pure-Rust RFC 6455 WebSocket Frame Codec
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WsOpcode {
    Continuation = 0x0,
    Text = 0x1,
    Binary = 0x2,
    Close = 0x8,
    Ping = 0x9,
    Pong = 0xA,
}

impl WsOpcode {
    fn from_u8(v: u8) -> Option<Self> {
        match v {
            0x0 => Some(Self::Continuation),
            0x1 => Some(Self::Text),
            0x2 => Some(Self::Binary),
            0x8 => Some(Self::Close),
            0x9 => Some(Self::Ping),
            0xA => Some(Self::Pong),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct WsFrame {
    pub opcode: WsOpcode,
    pub payload: Vec<u8>,
}

pub fn write_ws_frame<W: Write>(
    writer: &mut W,
    opcode: WsOpcode,
    payload: &[u8],
    masked: bool,
) -> std::io::Result<()> {
    let mut head = Vec::with_capacity(14);
    head.push(0x80 | (opcode as u8));
    let mask_bit = if masked { 0x80u8 } else { 0x00u8 };
    let len = payload.len();
    if len < 126 {
        head.push(mask_bit | (len as u8));
    } else if len <= 65_535 {
        head.push(mask_bit | 126);
        head.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        head.push(mask_bit | 127);
        head.extend_from_slice(&(len as u64).to_be_bytes());
    }
    if masked {
        let mut mask = [0u8; 4];
        SystemRandom::new()
            .fill(&mut mask)
            .map_err(|_| std::io::Error::other("CSPRNG failed"))?;
        head.extend_from_slice(&mask);
        writer.write_all(&head)?;
        let mut masked_payload = payload.to_vec();
        for (i, b) in masked_payload.iter_mut().enumerate() {
            *b ^= mask[i & 3];
        }
        writer.write_all(&masked_payload)?;
    } else {
        writer.write_all(&head)?;
        writer.write_all(payload)?;
    }
    writer.flush()
}

pub fn read_ws_frame<R: Read>(reader: &mut R) -> std::io::Result<WsFrame> {
    let mut full_payload = Vec::new();
    let mut final_opcode: Option<WsOpcode> = None;
    loop {
        let mut b2 = [0u8; 2];
        reader.read_exact(&mut b2)?;
        let fin = (b2[0] & 0x80) != 0;
        let opcode = WsOpcode::from_u8(b2[0] & 0x0F).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "unsupported ws opcode")
        })?;
        let masked = (b2[1] & 0x80) != 0;
        let len_code = b2[1] & 0x7F;
        let len: usize = match len_code {
            0..=125 => len_code as usize,
            126 => {
                let mut ext = [0u8; 2];
                reader.read_exact(&mut ext)?;
                u16::from_be_bytes(ext) as usize
            }
            _ => {
                let mut ext = [0u8; 8];
                reader.read_exact(&mut ext)?;
                let n = u64::from_be_bytes(ext);
                usize::try_from(n).map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "ws frame too large")
                })?
            }
        };
        if len > MAX_WS_FRAME_BYTES || full_payload.len().saturating_add(len) > MAX_WS_FRAME_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ws frame exceeds 16 MiB bound",
            ));
        }
        let mut mask = [0u8; 4];
        if masked {
            reader.read_exact(&mut mask)?;
        }
        let mut chunk = vec![0u8; len];
        if len > 0 {
            reader.read_exact(&mut chunk)?;
        }
        if masked {
            for (i, b) in chunk.iter_mut().enumerate() {
                *b ^= mask[i & 3];
            }
        }
        if matches!(opcode, WsOpcode::Close | WsOpcode::Ping | WsOpcode::Pong) {
            return Ok(WsFrame {
                opcode,
                payload: chunk,
            });
        }
        if final_opcode.is_none() {
            final_opcode = Some(opcode);
        }
        full_payload.extend_from_slice(&chunk);
        if fin {
            return Ok(WsFrame {
                opcode: final_opcode.unwrap_or(WsOpcode::Text),
                payload: full_payload,
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Hex + E2EE X25519 / ChaCha20-Poly1305 Envelope Helpers
// ---------------------------------------------------------------------------

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let clean = s.trim();
    if clean.len() % 2 != 0 {
        return Err("odd hex length".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let byte = u8::from_str_radix(&clean[i..i + 2], 16)
            .map_err(|_| "invalid hex character".to_string())?;
        out.push(byte);
    }
    Ok(out)
}

pub fn derive_x25519_session_key(
    priv_key: EphemeralPrivateKey,
    peer_pub_bytes: &[u8],
    context_label: &[u8],
) -> Result<[u8; 32], String> {
    let peer_pub = AgreementPublicKey::new(&X25519, peer_pub_bytes);
    ring::agreement::agree_ephemeral(priv_key, &peer_pub, |shared| {
        let mut hasher = Sha256::new();
        hasher.update(b"ergon-e2ee-v1|");
        hasher.update(context_label);
        hasher.update(b"|");
        hasher.update(shared);
        let digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest[..32]);
        key
    })
    .map_err(|_| "X25519 key agreement failed".to_string())
}

pub fn seal_e2ee_envelope(session_key: &[u8; 32], plaintext: &[u8]) -> Result<Value, String> {
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, session_key)
        .map_err(|_| "invalid ChaCha20-Poly1305 key".to_string())?;
    let key = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; 12];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| "CSPRNG unavailable".to_string())?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(nonce, Aad::from(b"ergon-tunnel-v1"), &mut in_out)
        .map_err(|_| "E2EE seal failed".to_string())?;
    Ok(json!({
        "e2ee": true,
        "alg": "X25519-ChaCha20-Poly1305",
        "nonce": hex_encode(&nonce_bytes),
        "ciphertext": encode_base64(&in_out),
    }))
}

pub fn open_e2ee_envelope(session_key: &[u8; 32], envelope: &Value) -> Result<Vec<u8>, String> {
    let nonce_hex = envelope["nonce"]
        .as_str()
        .ok_or("e2ee envelope missing nonce")?;
    let nonce_vec = hex_decode(nonce_hex)?;
    if nonce_vec.len() != 12 {
        return Err("e2ee nonce must be 12 bytes".to_string());
    }
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&nonce_vec);
    let ct_b64 = envelope["ciphertext"]
        .as_str()
        .ok_or("e2ee envelope missing ciphertext")?;
    let mut buf = decode_base64(ct_b64)?;
    let unbound = UnboundKey::new(&CHACHA20_POLY1305, session_key)
        .map_err(|_| "invalid ChaCha20-Poly1305 key".to_string())?;
    let key = LessSafeKey::new(unbound);
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(b"ergon-tunnel-v1"),
            &mut buf,
        )
        .map_err(|_| "E2EE authentication/decryption failed".to_string())?;
    Ok(plain.to_vec())
}

// ---------------------------------------------------------------------------
// Hub Identity (`hub_identity.json` at 0600) + Mutual Ed25519 Hub Pinning
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct HubIdentity {
    pub ed25519_pkcs8_hex: String,
    pub ed25519_pubkey_hex: String,
    pub fingerprint: String,
    pub created_ms: u64,
}

pub fn format_ed25519_fingerprint(pubkey_hex: &str) -> String {
    let raw = hex_decode(pubkey_hex).unwrap_or_else(|_| pubkey_hex.as_bytes().to_vec());
    let mut hasher = Sha256::new();
    hasher.update(&raw);
    let digest = hasher.finalize();
    format!(
        "{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

impl HubIdentity {
    pub fn path(root_data_dir: &Path) -> PathBuf {
        root_data_dir.join("hub_identity.json")
    }

    pub fn to_json(&self) -> Value {
        json!({
            "ed25519_pkcs8_hex": self.ed25519_pkcs8_hex,
            "ed25519_pubkey_hex": self.ed25519_pubkey_hex,
            "fingerprint": self.fingerprint,
            "created_ms": self.created_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let pkcs8 = v["ed25519_pkcs8_hex"].as_str()?.trim().to_string();
        let pubkey = v["ed25519_pubkey_hex"].as_str()?.trim().to_ascii_lowercase();
        if pkcs8.is_empty() || pubkey.is_empty() {
            return None;
        }
        let fp = v["fingerprint"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format_ed25519_fingerprint(&pubkey));
        Some(Self {
            ed25519_pkcs8_hex: pkcs8,
            ed25519_pubkey_hex: pubkey,
            fingerprint: fp,
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }

    pub fn keypair(&self) -> Result<Ed25519KeyPair, String> {
        let pkcs8 = hex_decode(&self.ed25519_pkcs8_hex)?;
        Ed25519KeyPair::from_pkcs8(&pkcs8)
            .map_err(|_| "invalid stored Hub Ed25519 PKCS#8 key".to_string())
    }

    pub fn sign_ws_upgrade(
        &self,
        node_id: &str,
        ws_key: &str,
        client_nonce: &str,
        e2ee_pub_hex: &str,
    ) -> Result<String, String> {
        let kp = self.keypair()?;
        let msg = format!(
            "hub-v1.{}.{}.{}.{}",
            node_id.trim(),
            ws_key.trim(),
            client_nonce.trim(),
            e2ee_pub_hex.trim()
        );
        let sig = kp.sign(msg.as_bytes());
        Ok(format!("ed25519={}", hex_encode(sig.as_ref())))
    }
}

pub fn load_or_init_hub_identity(root_data_dir: &Path) -> Result<HubIdentity, String> {
    let path = HubIdentity::path(root_data_dir);
    lock_file!(path);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(id) = HubIdentity::from_json(&v) {
                if id.keypair().is_ok() {
                    return Ok(id);
                }
            }
        }
    }
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng)
        .map_err(|_| "Hub Ed25519 keygen failed".to_string())?;
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
        .map_err(|_| "Hub Ed25519 parse failed".to_string())?;
    let pub_hex = hex_encode(kp.public_key().as_ref());
    let ident = HubIdentity {
        ed25519_pkcs8_hex: hex_encode(pkcs8.as_ref()),
        ed25519_pubkey_hex: pub_hex.clone(),
        fingerprint: format_ed25519_fingerprint(&pub_hex),
        created_ms: now_millis(),
    };
    let bytes = serde_json::to_vec_pretty(&ident.to_json())
        .map_err(|e| format!("serialize hub_identity: {e}"))?;
    atomic_write_bytes_with_mode(&path, &bytes, Some(0o600))
        .map_err(|e| format!("save hub_identity: {e}"))?;
    Ok(ident)
}

pub fn verify_hub_ws_signature(
    hub_pubkey_hex: &str,
    node_id: &str,
    ws_key: &str,
    client_nonce: &str,
    e2ee_pub_hex: &str,
    sig_str: &str,
) -> Result<(), String> {
    let pub_clean = hub_pubkey_hex.trim().to_ascii_lowercase();
    if pub_clean.is_empty() {
        return Err("missing hub public key".to_string());
    }
    let sig_hex = sig_str
        .trim()
        .strip_prefix("ed25519=")
        .unwrap_or(sig_str.trim());
    if sig_hex.is_empty() {
        return Err("missing X-Ergon-Hub-Signature from hub".to_string());
    }
    let pub_bytes = hex_decode(&pub_clean)?;
    let sig_bytes = hex_decode(sig_hex)?;
    let msg = format!(
        "hub-v1.{}.{}.{}.{}",
        node_id.trim(),
        ws_key.trim(),
        client_nonce.trim(),
        e2ee_pub_hex.trim()
    );
    let pk = UnparsedPublicKey::new(&ED25519, &pub_bytes);
    pk.verify(msg.as_bytes(), &sig_bytes)
        .map_err(|_| "Hub Ed25519 handshake signature verification failed".to_string())
}

// ---------------------------------------------------------------------------
// Node Identity (`node_identity.json` at 0600) + Ed25519 Device Auth
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct NodeIdentity {
    pub node_id: String,
    pub owner_person_id: String,
    pub name: String,
    pub hub_url: String,
    pub hub_pubkey_hex: Option<String>,
    pub ed25519_pkcs8_hex: String,
    pub ed25519_pubkey_hex: String,
    pub device_cert_pem: String,
    pub created_ms: u64,
}

impl NodeIdentity {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("node_identity.json")
    }

    pub fn to_json(&self) -> Value {
        json!({
            "node_id": self.node_id,
            "owner_person_id": self.owner_person_id,
            "name": self.name,
            "hub_url": self.hub_url,
            "hub_pubkey_hex": self.hub_pubkey_hex,
            "ed25519_pkcs8_hex": self.ed25519_pkcs8_hex,
            "ed25519_pubkey_hex": self.ed25519_pubkey_hex,
            "device_cert_pem": self.device_cert_pem,
            "created_ms": self.created_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            node_id: v["node_id"].as_str()?.trim().to_string(),
            owner_person_id: v["owner_person_id"].as_str().unwrap_or("").to_string(),
            name: v["name"].as_str().unwrap_or("").to_string(),
            hub_url: v["hub_url"].as_str().unwrap_or("").to_string(),
            hub_pubkey_hex: v["hub_pubkey_hex"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_ascii_lowercase()),
            ed25519_pkcs8_hex: v["ed25519_pkcs8_hex"].as_str()?.to_string(),
            ed25519_pubkey_hex: v["ed25519_pubkey_hex"].as_str()?.to_string(),
            device_cert_pem: v["device_cert_pem"].as_str().unwrap_or("").to_string(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }

    pub fn load(data_dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(Self::path(data_dir)).ok()?;
        let v: Value = serde_json::from_str(&text).ok()?;
        Self::from_json(&v)
    }

    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.to_json())
            .map_err(|e| format!("serialize node_identity: {e}"))?;
        atomic_write_bytes_with_mode(&Self::path(data_dir), &bytes, Some(0o600))
            .map_err(|e| format!("save node_identity: {e}"))
    }

    pub fn keypair(&self) -> Result<Ed25519KeyPair, String> {
        let pkcs8 = hex_decode(&self.ed25519_pkcs8_hex)?;
        Ed25519KeyPair::from_pkcs8(&pkcs8)
            .map_err(|_| "invalid stored Ed25519 PKCS#8 key".to_string())
    }

    pub fn sign_ws_auth(&self, ts_secs: u64, nonce: &str) -> Result<String, String> {
        let kp = self.keypair()?;
        let msg = format!("{}.{}.{}", self.node_id, ts_secs, nonce);
        let sig = kp.sign(msg.as_bytes());
        Ok(format!("ed25519={}", hex_encode(sig.as_ref())))
    }
}

pub fn generate_ed25519_and_cert(common_name: &str) -> Result<(String, String, String), String> {
    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng)
        .map_err(|_| "Ed25519 keygen failed".to_string())?;
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
        .map_err(|_| "Ed25519 parse failed".to_string())?;
    let pub_hex = hex_encode(kp.public_key().as_ref());
    let pkcs8_hex = hex_encode(pkcs8.as_ref());

    let mut params = CertificateParams::new(vec![common_name.to_string(), "localhost".to_string()])
        .map_err(|e| format!("device cert params: {e}"))?;
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, common_name);
    dn.push(DnType::OrganizationName, "Ergon Device");
    params.distinguished_name = dn;
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
    let cert_kp = KeyPair::generate().map_err(|e| format!("device cert keypair: {e}"))?;
    let cert = params
        .self_signed(&cert_kp)
        .map_err(|e| format!("device cert sign: {e}"))?;
    Ok((pkcs8_hex, pub_hex, cert.pem()))
}

pub fn enroll_or_load_identity(
    data_dir: &Path,
    hub_url: &str,
    token: Option<&str>,
    name: &str,
) -> Result<NodeIdentity, String> {
    enroll_or_load_identity_pinned(data_dir, hub_url, token, name, None)
}

/// Turns a failed `POST /api/desktop/pair` into a message an employee can act on:
/// the hub's own refusal text for HTTP errors, plain advice for network errors.
pub fn explain_enroll_error(pair_url: &str, err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            let hub_msg = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| v["error"].as_str().or_else(|| v["message"].as_str()).map(str::to_string))
                .unwrap_or_else(|| body.chars().take(200).collect());
            let advice = match code {
                400 | 401 | 403 => "The pairing token was rejected: it may be expired, already used, or for a different hub. Ask your admin for a new pairing code.",
                404 | 405 => "That address is not an Ergon hub (it has no pairing endpoint). Check the address; it must be the hub itself, not a web page or a redirect.",
                429 => "Too many pairing attempts. Wait a minute and try again.",
                _ => "The hub refused the pairing request.",
            };
            format!("enrollment refused by {pair_url} (HTTP {code}): {advice} Hub said: {}", if hub_msg.is_empty() { "(no message)" } else { &hub_msg })
        }
        ureq::Error::Transport(t) => format!(
            "enrollment could not reach {pair_url}: {t}. Check that the hub PC is on and reachable from this PC (same network or VPN) and that its firewall allows the hub port."
        ),
    }
}

pub fn enroll_or_load_identity_pinned(
    data_dir: &Path,
    hub_url: &str,
    token: Option<&str>,
    name: &str,
    expected_hub_pubkey: Option<&str>,
) -> Result<NodeIdentity, String> {
    let expected_norm = expected_hub_pubkey
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Some(mut existing) = NodeIdentity::load(data_dir) {
        if token.is_none() && (existing.hub_url == hub_url || !hub_url.is_empty()) {
            if let Some(ref exp) = expected_norm {
                if let Some(ref cur) = existing.hub_pubkey_hex {
                    if !tripwire::ct_eq(exp.as_bytes(), cur.as_bytes()) {
                        return Err("pinned hub public key mismatch for enrolled workstation".to_string());
                    }
                } else {
                    existing.hub_pubkey_hex = Some(exp.clone());
                    let _ = existing.save(data_dir);
                }
            }
            return Ok(existing);
        }
    }
    let raw_token = token
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("node_identity.json not found and --token <ergd_...> was not supplied")?;
    let (pkcs8_hex, pub_hex, cert_pem) = generate_ed25519_and_cert(name)?;
    let pair_url = format!("{}/api/desktop/pair", hub_url.trim_end_matches('/'));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .tls_config(build_client_tls_config(data_dir)?)
        .build();
    let resp = agent
        .post(&pair_url)
        .set("Content-Type", "application/json")
        .send_json(json!({
            "token": raw_token,
            "name": name,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "driver": desktop_driver::active_driver_name(None),
            "pubkey_hex": pub_hex,
        }))
        .map_err(|e| explain_enroll_error(&pair_url, e))?;
    let v: Value = resp.into_json().map_err(|e| {
        format!("{pair_url} answered, but not like an Ergon hub (invalid enrollment JSON: {e}); check that the address is the hub's, not a web page or redirect")
    })?;
    let returned_hub_pub = v["hub_pubkey_hex"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Some(ref exp) = expected_norm {
        let Some(ref ret) = returned_hub_pub else {
            return Err("hub did not present hub_pubkey_hex during pinned enrollment — refusing unverified hub".to_string());
        };
        if !tripwire::ct_eq(exp.as_bytes(), ret.as_bytes()) {
            return Err("hub public key mismatch during enrollment — refusing rogue hub".to_string());
        }
    }
    let pinned_hub_pub = returned_hub_pub.or(expected_norm);
    let node_id = v["node"]["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("enrollment response missing node.id")?
        .to_string();
    let owner = v["node"]["owner_person_id"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let node_name = v["node"]["name"].as_str().unwrap_or(name).to_string();
    let ident = NodeIdentity {
        node_id,
        owner_person_id: owner,
        name: node_name,
        hub_url: hub_url.trim_end_matches('/').to_string(),
        hub_pubkey_hex: pinned_hub_pub,
        ed25519_pkcs8_hex: pkcs8_hex,
        ed25519_pubkey_hex: pub_hex,
        device_cert_pem: cert_pem,
        created_ms: now_millis(),
    };
    ident.save(data_dir)?;
    Ok(ident)
}

pub fn verify_node_ws_auth(
    root_data_dir: &Path,
    node_id: &str,
    ts_str: &str,
    nonce: &str,
    sig_str: &str,
) -> Result<desktop_control::DesktopNode, String> {
    let node = desktop_control::get_node(root_data_dir, node_id)
        .ok_or_else(|| format!("unknown node '{node_id}'"))?;
    let pub_hex = node
        .pubkey_hex
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("node has no enrolled Ed25519 public key")?;
    let ts_secs = ts_str
        .trim()
        .parse::<u64>()
        .map_err(|_| "invalid X-Ergon-Timestamp".to_string())?;
    let now_secs = now_millis() / 1000;
    if ts_secs.abs_diff(now_secs) > 300 {
        return Err("stale X-Ergon-Timestamp (>300s skew)".to_string());
    }
    let clean_nonce = nonce.trim();
    if clean_nonce.len() < 8 {
        return Err("nonce must be >= 8 chars".to_string());
    }
    {
        let mut guard = WS_NONCE_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        let map = guard.get_or_insert_with(HashMap::new);
        map.retain(|_, seen| seen.abs_diff(now_secs) <= 300);
        let key = format!("{node_id}:{clean_nonce}");
        if map.contains_key(&key) {
            return Err("replayed websocket auth nonce".to_string());
        }
        map.insert(key, ts_secs);
    }

    let sig_hex = sig_str
        .trim()
        .strip_prefix("ed25519=")
        .unwrap_or(sig_str.trim());
    let pub_bytes = hex_decode(pub_hex)?;
    let sig_bytes = hex_decode(sig_hex)?;
    let msg = format!("{node_id}.{ts_secs}.{clean_nonce}");
    let pk = UnparsedPublicKey::new(&ED25519, &pub_bytes);
    pk.verify(msg.as_bytes(), &sig_bytes)
        .map_err(|_| "Ed25519 device signature verification failed".to_string())?;
    Ok(node)
}

// ---------------------------------------------------------------------------
// Durable Local Outbox (`<data_dir>/company/outbox.json`, 0600)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct OutboxEntry {
    pub id: String,
    pub kind: String,
    pub target: String,
    pub payload: Value,
    pub created_ms: u64,
    pub attempts: u32,
}

impl OutboxEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "target": self.target,
            "payload": self.payload,
            "created_ms": self.created_ms,
            "attempts": self.attempts,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            kind: v["kind"].as_str().unwrap_or("ticket.sync").to_string(),
            target: v["target"].as_str().unwrap_or("").to_string(),
            payload: v["payload"].clone(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            attempts: v["attempts"].as_u64().unwrap_or(0) as u32,
        })
    }
}

pub fn outbox_path(data_dir: &Path) -> PathBuf {
    data_dir.join("company").join("outbox.json")
}

pub fn enqueue_outbox(
    data_dir: &Path,
    kind: &str,
    target: &str,
    payload: Value,
) -> Result<OutboxEntry, String> {
    lock_file!(outbox_path(data_dir));
    let mut entries = load_outbox_unlocked(data_dir);
    let now = now_millis();
    let seq = RPC_SEQ.fetch_add(1, Ordering::SeqCst);
    let item = OutboxEntry {
        id: format!("obx-{now}-{seq}"),
        kind: kind.to_string(),
        target: target.to_string(),
        payload,
        created_ms: now,
        attempts: 0,
    };
    entries.push(item.clone());
    save_outbox_unlocked(data_dir, &entries)?;
    Ok(item)
}

pub fn list_outbox(data_dir: &Path) -> Vec<OutboxEntry> {
    lock_file!(outbox_path(data_dir));
    load_outbox_unlocked(data_dir)
}

pub fn ack_outbox(data_dir: &Path, id: &str) -> Result<bool, String> {
    lock_file!(outbox_path(data_dir));
    let mut entries = load_outbox_unlocked(data_dir);
    let before = entries.len();
    entries.retain(|e| e.id != id);
    if entries.len() != before {
        save_outbox_unlocked(data_dir, &entries)?;
        return Ok(true);
    }
    Ok(false)
}

fn load_outbox_unlocked(data_dir: &Path) -> Vec<OutboxEntry> {
    let Ok(text) = std::fs::read_to_string(outbox_path(data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v["entries"]
        .as_array()
        .map(|arr| arr.iter().filter_map(OutboxEntry::from_json).collect())
        .unwrap_or_default()
}

fn save_outbox_unlocked(data_dir: &Path, entries: &[OutboxEntry]) -> Result<(), String> {
    let payload = json!({
        "entries": entries.iter().map(OutboxEntry::to_json).collect::<Vec<_>>(),
    });
    let bytes =
        serde_json::to_vec_pretty(&payload).map_err(|e| format!("serialize outbox: {e}"))?;
    atomic_write_bytes_with_mode(&outbox_path(data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save outbox: {e}"))
}

// ---------------------------------------------------------------------------
// Node-Side Unbounded SHA-256 Hash-Chained Audit (`node_audit.json`, 0600)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct NodeAuditEntry {
    pub seq: u64,
    pub ts_ms: u64,
    pub actor_id: String,
    pub actor_role: String,
    pub ticket_id: Option<String>,
    pub method: String,
    pub ok: bool,
    pub before_snapshot_ref: Option<String>,
    pub after_snapshot_ref: Option<String>,
    pub prev_hash: String,
    pub hash: String,
}

impl NodeAuditEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "ts_ms": self.ts_ms,
            "actor_id": self.actor_id,
            "actor_role": self.actor_role,
            "ticket_id": self.ticket_id,
            "method": self.method,
            "ok": self.ok,
            "before_snapshot_ref": self.before_snapshot_ref,
            "after_snapshot_ref": self.after_snapshot_ref,
            "prev_hash": self.prev_hash,
            "hash": self.hash,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            seq: v["seq"].as_u64()?,
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
            actor_id: v["actor_id"].as_str().unwrap_or("").to_string(),
            actor_role: v["actor_role"].as_str().unwrap_or("").to_string(),
            ticket_id: v["ticket_id"].as_str().map(str::to_string),
            method: v["method"].as_str().unwrap_or("").to_string(),
            ok: v["ok"].as_bool().unwrap_or(false),
            before_snapshot_ref: v["before_snapshot_ref"].as_str().map(str::to_string),
            after_snapshot_ref: v["after_snapshot_ref"].as_str().map(str::to_string),
            prev_hash: v["prev_hash"].as_str().unwrap_or("").to_string(),
            hash: v["hash"].as_str().unwrap_or("").to_string(),
        })
    }

    fn compute_hash(&self) -> String {
        let canon = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.seq,
            self.ts_ms,
            self.actor_id,
            self.actor_role,
            self.ticket_id.as_deref().unwrap_or(""),
            self.method,
            self.ok,
            self.before_snapshot_ref.as_deref().unwrap_or(""),
            self.after_snapshot_ref.as_deref().unwrap_or(""),
            self.prev_hash,
        );
        sha256_hex(canon.as_bytes())
    }
}

pub fn node_audit_path(data_dir: &Path) -> PathBuf {
    data_dir.join("node_audit.json")
}

#[allow(clippy::too_many_arguments)]
pub fn append_node_audit(
    data_dir: &Path,
    actor_id: &str,
    actor_role: &str,
    ticket_id: Option<&str>,
    method: &str,
    ok: bool,
    before_snapshot_ref: Option<&str>,
    after_snapshot_ref: Option<&str>,
) -> Result<u64, String> {
    lock_file!(node_audit_path(data_dir));
    let mut entries = load_node_audit_unlocked(data_dir);
    let (seq, prev_hash) = match entries.last() {
        Some(last) => (last.seq + 1, last.hash.clone()),
        None => (1, "genesis".to_string()),
    };
    let mut entry = NodeAuditEntry {
        seq,
        ts_ms: now_millis(),
        actor_id: actor_id.to_string(),
        actor_role: actor_role.to_string(),
        ticket_id: ticket_id.map(str::to_string),
        method: method.to_string(),
        ok,
        before_snapshot_ref: before_snapshot_ref.map(str::to_string),
        after_snapshot_ref: after_snapshot_ref.map(str::to_string),
        prev_hash,
        hash: String::new(),
    };
    entry.hash = entry.compute_hash();
    entries.push(entry);
    let payload = json!({
        "entries": entries.iter().map(NodeAuditEntry::to_json).collect::<Vec<_>>(),
    });
    let bytes =
        serde_json::to_vec_pretty(&payload).map_err(|e| format!("serialize node_audit: {e}"))?;
    atomic_write_bytes_with_mode(&node_audit_path(data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save node_audit: {e}"))?;
    Ok(seq)
}

pub fn verify_node_audit_chain(data_dir: &Path) -> (bool, usize) {
    lock_file!(node_audit_path(data_dir));
    let entries = load_node_audit_unlocked(data_dir);
    for (i, e) in entries.iter().enumerate() {
        if e.hash != e.compute_hash() {
            return (false, entries.len());
        }
        if i == 0 && e.prev_hash != "genesis" {
            return (false, entries.len());
        }
        if i > 0 && e.prev_hash != entries[i - 1].hash {
            return (false, entries.len());
        }
    }
    (true, entries.len())
}

fn load_node_audit_unlocked(data_dir: &Path) -> Vec<NodeAuditEntry> {
    let Ok(text) = std::fs::read_to_string(node_audit_path(data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v["entries"]
        .as_array()
        .map(|arr| arr.iter().filter_map(NodeAuditEntry::from_json).collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Per-Node Single-Writer GUI/Input Lease Mutex + Tunnel Registry
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct NodeWriteLease {
    pub node_id: String,
    pub holder_id: String,
    pub role: String,
    pub ticket_id: Option<String>,
    pub acquired_ms: u64,
    pub expires_ms: u64,
}

#[derive(Clone)]
struct ConnectedTunnelNode {
    node_id: String,
    owner_person_id: String,
    os: String,
    arch: String,
    connected_ms: u64,
    last_heartbeat_ms: Arc<AtomicU64>,
    latency_ms: Arc<AtomicU64>,
    out_tx: mpsc::Sender<Value>,
    pending: Arc<Mutex<HashMap<String, mpsc::Sender<Value>>>>,
    disconnected: Arc<AtomicBool>,
    e2ee_key: Option<[u8; 32]>,
}

#[derive(Default)]
pub struct TunnelRegistry {
    nodes: Mutex<HashMap<String, ConnectedTunnelNode>>,
    leases: Mutex<HashMap<String, NodeWriteLease>>,
}

static GLOBAL_REGISTRY: OnceLock<Arc<TunnelRegistry>> = OnceLock::new();

pub fn global_registry() -> &'static Arc<TunnelRegistry> {
    GLOBAL_REGISTRY.get_or_init(|| Arc::new(TunnelRegistry::default()))
}

pub fn is_node_connected(node_id: &str) -> bool {
    let nodes = global_registry()
        .nodes
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    nodes
        .get(node_id)
        .is_some_and(|n| !n.disconnected.load(Ordering::Acquire))
}

pub fn connected_node_summary(node_id: &str) -> Option<Value> {
    let reg = global_registry();
    let lease = get_node_lease(node_id);
    let nodes = reg.nodes.lock().unwrap_or_else(|p| p.into_inner());
    let n = nodes.get(node_id)?;
    if n.disconnected.load(Ordering::Acquire) {
        return None;
    }
    Some(json!({
        "node_id": n.node_id,
        "owner_person_id": n.owner_person_id,
        "os": n.os,
        "arch": n.arch,
        "remote_active": true,
        "connected_ms": n.connected_ms,
        "last_heartbeat_ms": n.last_heartbeat_ms.load(Ordering::Relaxed),
        "latency_ms": n.latency_ms.load(Ordering::Relaxed),
        "lease_holder": lease.as_ref().map(|l| l.holder_id.clone()),
        "e2ee_active": n.e2ee_key.is_some(),
    }))
}

pub fn list_connected_nodes() -> Vec<Value> {
    let reg = global_registry();
    let ids: Vec<String> = {
        let nodes = reg.nodes.lock().unwrap_or_else(|p| p.into_inner());
        nodes.keys().cloned().collect()
    };
    ids.into_iter()
        .filter_map(|id| connected_node_summary(&id))
        .collect()
}

pub fn acquire_node_lease(
    node_id: &str,
    holder_id: &str,
    role: &str,
    ticket_id: Option<&str>,
    ttl_ms: Option<u64>,
) -> Result<NodeWriteLease, String> {
    let clean_role = role.trim().to_ascii_lowercase();
    if !matches!(clean_role.as_str(), "fixer" | "admin") {
        return Err(format!(
            "forbidden: role '{clean_role}' is read-only and cannot acquire single-writer node lease"
        ));
    }
    let now = now_millis();
    let ttl = ttl_ms.unwrap_or(DEFAULT_LEASE_TTL_MS).clamp(1_000, 600_000);
    let reg = global_registry();
    let mut leases = reg.leases.lock().unwrap_or_else(|p| p.into_inner());
    leases.retain(|_, l| l.expires_ms > now);
    if let Some(existing) = leases.get(node_id) {
        if existing.holder_id != holder_id {
            return Err(format!(
                "conflict: single-writer GUI/input lease on node '{node_id}' already held by '{}' ({})",
                existing.holder_id, existing.role
            ));
        }
    }
    let lease = NodeWriteLease {
        node_id: node_id.to_string(),
        holder_id: holder_id.to_string(),
        role: clean_role,
        ticket_id: ticket_id.map(str::to_string),
        acquired_ms: now,
        expires_ms: now + ttl,
    };
    leases.insert(node_id.to_string(), lease.clone());
    Ok(lease)
}

pub fn release_node_lease(node_id: &str, holder_id: &str) -> bool {
    let reg = global_registry();
    let mut leases = reg.leases.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(existing) = leases.get(node_id) {
        if existing.holder_id == holder_id || holder_id == "*" {
            leases.remove(node_id);
            return true;
        }
    }
    false
}

pub fn get_node_lease(node_id: &str) -> Option<NodeWriteLease> {
    let now = now_millis();
    let reg = global_registry();
    let mut leases = reg.leases.lock().unwrap_or_else(|p| p.into_inner());
    leases.retain(|_, l| l.expires_ms > now);
    leases.get(node_id).cloned()
}

fn is_mutating_rpc_method(method: &str) -> bool {
    match method {
        "screen.capture" | "a11y.tree" | "fs.read" | "fs.find" | "fs.list" | "fs.dirs" | "diag.bundle" | "session.status"
        | "list_windows" | "ticket.sync" | "exec.stop" | "inventory.scan" => false,
        // Any command can change the machine; a caller's `read_only` flag
        // proves nothing about what the command does.
        _ => true,
    }
}

/// A computer on an older Ergon refuses a newer request by its internal name; the person gets what to do instead.
fn plain_node_error(message: &str) -> String {
    if message.starts_with("unsupported node RPC method") {
        "Ergon on that computer is an older version that cannot do this yet. Update Ergon there, then try again.".to_string()
    } else {
        message.to_string()
    }
}

pub fn rpc_call_from_control(
    node_id: &str,
    method: &str,
    params: Value,
    actor_id: &str,
    actor_role: &str,
    ticket_id: Option<&str>,
    timeout_ms: u64,
) -> Result<Value, String> {
    rpc_call_internal(
        None,
        node_id,
        method,
        params,
        actor_id,
        actor_role,
        ticket_id,
        timeout_ms,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn rpc_call(
    root_data_dir: &Path,
    node_id: &str,
    method: &str,
    params: Value,
    actor_id: &str,
    actor_role: &str,
    ticket_id: Option<&str>,
    timeout_ms: u64,
    before_snapshot_ref: Option<&str>,
    after_snapshot_ref: Option<&str>,
) -> Result<Value, String> {
    let res = rpc_call_internal(
        Some(root_data_dir),
        node_id,
        method,
        params.clone(),
        actor_id,
        actor_role,
        ticket_id,
        timeout_ms,
    );
    let owner = desktop_control::get_node(root_data_dir, node_id)
        .map(|n| n.owner_person_id)
        .unwrap_or_default();
    let _ = desktop_control::record_audit_entry(
        root_data_dir,
        actor_id,
        actor_role,
        true,
        node_id,
        &owner,
        method,
        &truncate(&params.to_string(), 160),
        res.is_ok(),
        before_snapshot_ref.map(str::to_string),
        after_snapshot_ref.map(str::to_string),
        ticket_id.map(str::to_string),
    );
    res
}

#[allow(clippy::too_many_arguments)]
fn rpc_call_internal(
    _root_data_dir: Option<&Path>,
    node_id: &str,
    method: &str,
    params: Value,
    actor_id: &str,
    actor_role: &str,
    ticket_id: Option<&str>,
    timeout_ms: u64,
) -> Result<Value, String> {
    let clean_role = actor_role.trim().to_ascii_lowercase();
    let mutating = is_mutating_rpc_method(method);
    if mutating {
        if matches!(clean_role.as_str(), "diag-scout" | "verifier" | "read_only") {
            return Err(format!(
                "forbidden: read-only worker '{actor_id}' ({clean_role}) cannot invoke mutating method '{method}'"
            ));
        }
        if let Some(lease) = get_node_lease(node_id) {
            if lease.holder_id != actor_id && clean_role != "admin" {
                return Err(format!(
                    "conflict: node '{node_id}' write lease is held by '{}'",
                    lease.holder_id
                ));
            }
        } else if clean_role == "fixer" {
            let _ = acquire_node_lease(node_id, actor_id, &clean_role, ticket_id, None)?;
        }
    }

    let (out_tx, pending, disconnected, latency_atomic) = {
        let nodes = global_registry()
            .nodes
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let Some(node) = nodes.get(node_id) else {
            return Err(format!("node '{node_id}' is not connected over tunnel"));
        };
        if node.disconnected.load(Ordering::Acquire) {
            return Err(format!("node '{node_id}' tunnel is disconnected"));
        }
        (
            node.out_tx.clone(),
            node.pending.clone(),
            node.disconnected.clone(),
            node.latency_ms.clone(),
        )
    };

    let req_id = format!("rpc-{}-{}", now_millis(), RPC_SEQ.fetch_add(1, Ordering::SeqCst));
    let (resp_tx, resp_rx) = mpsc::channel::<Value>();
    {
        let mut pmap = pending.lock().unwrap_or_else(|p| p.into_inner());
        pmap.insert(req_id.clone(), resp_tx);
    }
    let msg = json!({
        "jsonrpc": "2.0",
        "id": req_id,
        "method": method,
        "params": params,
        "meta": {
            "actor_id": actor_id,
            "actor_role": clean_role,
            "ticket_id": ticket_id,
        }
    });
    let sent_at = std::time::Instant::now();
    if out_tx.send(msg).is_err() {
        let mut pmap = pending.lock().unwrap_or_else(|p| p.into_inner());
        pmap.remove(&req_id);
        return Err(format!("failed sending RPC '{method}' to node '{node_id}'"));
    }

    let wait_dur = Duration::from_millis(timeout_ms.clamp(200, 60_000));
    match resp_rx.recv_timeout(wait_dur) {
        Ok(resp) => {
            latency_atomic.store(sent_at.elapsed().as_millis() as u64, Ordering::Relaxed);
            if let Some(err) = resp.get("error").filter(|v| !v.is_null()) {
                let emsg = err["message"]
                    .as_str()
                    .or_else(|| err.as_str())
                    .unwrap_or("remote RPC error");
                Err(plain_node_error(emsg))
            } else {
                Ok(resp.get("result").cloned().unwrap_or(Value::Null))
            }
        }
        Err(_) => {
            let mut pmap = pending.lock().unwrap_or_else(|p| p.into_inner());
            pmap.remove(&req_id);
            if disconnected.load(Ordering::Acquire) {
                Err(format!("node '{node_id}' disconnected during RPC '{method}'"))
            } else {
                Err(format!("RPC '{method}' on node '{node_id}' timed out"))
            }
        }
    }
}

/// Emergency session cut on Hub: sends `session.disconnect`, tears down the active tunnel
/// connection immediately, releases any active lease, closes active sessions, and logs audit.
pub fn disconnect_node_emergency(
    root_data_dir: &Path,
    node_id: &str,
    actor_person_id: &str,
    events: Option<&RunEventBus>,
) -> Value {
    let started = std::time::Instant::now();
    let node_info = desktop_control::get_node(root_data_dir, node_id);
    let owner = node_info
        .as_ref()
        .map(|n| n.owner_person_id.clone())
        .unwrap_or_default();

    let (was_connected, out_tx_opt) = {
        let mut nodes = global_registry()
            .nodes
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if let Some(n) = nodes.remove(node_id) {
            n.disconnected.store(true, Ordering::Release);
            let _ = n.out_tx.send(json!({
                "jsonrpc": "2.0",
                "id": format!("disconnect-{}", now_millis()),
                "method": "session.disconnect",
                "params": { "reason": "emergency_disconnect", "actor": actor_person_id }
            }));
            (true, Some(n.out_tx))
        } else {
            (false, None)
        }
    };
    drop(out_tx_opt);
    release_node_lease(node_id, "*");
    desktop_control::set_node_remote_status(root_data_dir, node_id, "disconnected", false, None, None);
    desktop_control::end_node_sessions(root_data_dir, node_id);
    let audit_seq = desktop_control::record_audit_entry(
        root_data_dir,
        actor_person_id,
        "admin",
        true,
        node_id,
        &owner,
        "session.disconnect",
        "emergency_cut",
        true,
        None,
        None,
        None,
    )
    .unwrap_or(0);

    if let Some(bus) = events {
        bus.publish(
            "node_status",
            &owner,
            "",
            "",
            json!({
                "node_id": node_id,
                "owner_person_id": owner,
                "status": "disconnected",
                "os": node_info.as_ref().map(|n| n.os.as_str()).unwrap_or(""),
                "arch": node_info.as_ref().map(|n| n.arch.as_str()).unwrap_or(""),
                "remote_active": false,
                "lease_holder": Value::Null,
                "latency_ms": Value::Null,
            }),
        );
    }

    json!({
        "ok": true,
        "node_id": node_id,
        "was_connected": was_connected,
        "disconnected": true,
        "audit_seq": audit_seq,
        "elapsed_ms": started.elapsed().as_millis() as u64,
    })
}

/// Flush pending `outbox.json` ticket sync payloads over any active tunnel for `node_id`
/// (or all connected nodes if `node_id` is None).
pub fn flush_outbox_over_tunnel(data_dir: &Path, target_node_id: Option<&str>) -> usize {
    let items = list_outbox(data_dir);
    let mut flushed = 0usize;
    for item in items {
        let nid = target_node_id
            .or_else(|| {
                if item.target.starts_with("node-") {
                    Some(item.target.as_str())
                } else {
                    None
                }
            });
        let Some(nid) = nid else { continue };
        if !is_node_connected(nid) {
            continue;
        }
        if rpc_call_from_control(
            nid,
            "ticket.sync",
            item.payload.clone(),
            "hub",
            "admin",
            item.payload["ticket"]["id"].as_str(),
            5_000,
        )
        .is_ok()
        {
            let _ = ack_outbox(data_dir, &item.id);
            flushed += 1;
        }
    }
    flushed
}

// ---------------------------------------------------------------------------
// Hub-Side RFC 6455 WebSocket Upgrade & Multiplexed JSON-RPC Session
// ---------------------------------------------------------------------------

/// Trait allowing `remote_tunnel` to drive both `TcpStream`, TLS streams, and `server::ConnStream`
/// cleanly in full-duplex multiplexed mode without losing frame alignment.
pub trait TunnelIo: Read + Write {
    fn set_tunnel_read_timeout(&self, dur: Option<Duration>);
}

impl TunnelIo for TcpStream {
    fn set_tunnel_read_timeout(&self, dur: Option<Duration>) {
        let _ = self.set_read_timeout(dur);
    }
}

impl TunnelIo for rustls::StreamOwned<rustls::ServerConnection, TcpStream> {
    fn set_tunnel_read_timeout(&self, dur: Option<Duration>) {
        let _ = self.get_ref().set_read_timeout(dur);
    }
}

impl TunnelIo for rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    fn set_tunnel_read_timeout(&self, dur: Option<Duration>) {
        let _ = self.get_ref().set_read_timeout(dur);
    }
}

fn read_ws_frame_nonblocking_idle<R: Read>(reader: &mut R) -> Result<Option<WsFrame>, std::io::Error> {
    let mut first = [0u8; 1];
    match reader.read(&mut first) {
        Ok(0) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "ws peer closed",
            ));
        }
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e),
    }

    // First byte arrived; read the rest of the frame reliably (retrying short WouldBlock).
    struct FirstByteReader<'a, R: Read> {
        first: Option<u8>,
        inner: &'a mut R,
    }
    impl<R: Read> Read for FirstByteReader<'_, R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            if let Some(b) = self.first.take() {
                buf[0] = b;
                return Ok(1);
            }
            loop {
                match self.inner.read(buf) {
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    other => return other,
                }
            }
        }
    }
    let mut fbr = FirstByteReader {
        first: Some(first[0]),
        inner: reader,
    };
    read_ws_frame(&mut fbr).map(Some)
}

fn encode_ws_json(val: &Value, e2ee_key: Option<&[u8; 32]>) -> Result<Vec<u8>, String> {
    let raw = serde_json::to_vec(val).map_err(|e| format!("serialize ws json: {e}"))?;
    if let Some(key) = e2ee_key {
        let env = seal_e2ee_envelope(key, &raw)?;
        serde_json::to_vec(&env).map_err(|e| format!("serialize e2ee envelope: {e}"))
    } else {
        Ok(raw)
    }
}

fn decode_ws_json(payload: &[u8], e2ee_key: Option<&[u8; 32]>) -> Result<Value, String> {
    let v: Value =
        serde_json::from_slice(payload).map_err(|e| format!("invalid ws json payload: {e}"))?;
    if v["e2ee"].as_bool() == Some(true) {
        let key = e2ee_key.ok_or("received e2ee payload without active session key")?;
        let plain = open_e2ee_envelope(key, &v)?;
        serde_json::from_slice(&plain).map_err(|e| format!("invalid decrypted json: {e}"))
    } else {
        Ok(v)
    }
}

/// Full-duplex RFC 6455 WebSocket upgrade + session loop using `TunnelIo`.
#[allow(clippy::too_many_arguments)]
pub fn upgrade_and_serve_tunnel_io<S: TunnelIo>(
    stream: S,
    ws_key: &str,
    root_data_dir: PathBuf,
    node: desktop_control::DesktopNode,
    events: Option<RunEventBus>,
    peer_e2ee_pub_hex: Option<&str>,
) -> std::io::Result<()> {
    upgrade_and_serve_tunnel_io_with_nonce(
        stream,
        ws_key,
        "",
        root_data_dir,
        node,
        events,
        peer_e2ee_pub_hex,
    )
}

/// A paired computer sends a heartbeat every 10 seconds. One that has sent nothing
/// for this long is gone (asleep, unplugged), and its connection is closed.
const TUNNEL_SILENCE_LIMIT: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 60 });

/// Full-duplex RFC 6455 WebSocket upgrade signing the Hub Ed25519 identity challenge.
#[allow(clippy::too_many_arguments)]
pub fn upgrade_and_serve_tunnel_io_with_nonce<S: TunnelIo>(
    mut stream: S,
    ws_key: &str,
    client_nonce: &str,
    root_data_dir: PathBuf,
    node: desktop_control::DesktopNode,
    events: Option<RunEventBus>,
    peer_e2ee_pub_hex: Option<&str>,
) -> std::io::Result<()> {
    let accept = ws_accept_key(ws_key);
    let mut e2ee_key: Option<[u8; 32]> = None;
    let mut my_e2ee_pub_hex = String::new();
    let mut extra_headers = String::new();
    if let Some(peer_hex) = peer_e2ee_pub_hex.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(peer_bytes) = hex_decode(peer_hex) {
            if let Ok(my_priv) = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()) {
                if let Ok(my_pub) = my_priv.compute_public_key() {
                    let my_pub_hex = hex_encode(my_pub.as_ref());
                    if let Ok(k) =
                        derive_x25519_session_key(my_priv, &peer_bytes, node.id.as_bytes())
                    {
                        e2ee_key = Some(k);
                        my_e2ee_pub_hex = my_pub_hex.clone();
                        extra_headers.push_str(&format!("X-Ergon-E2EE-Pub: {my_pub_hex}\r\n"));
                    }
                }
            }
        }
    }
    if let Ok(hub_id) = load_or_init_hub_identity(&root_data_dir) {
        if let Ok(hub_sig) =
            hub_id.sign_ws_upgrade(&node.id, ws_key, client_nonce, &my_e2ee_pub_hex)
        {
            extra_headers.push_str(&format!(
                "X-Ergon-Hub-Pub: {}\r\nX-Ergon-Hub-Signature: {}\r\n",
                hub_id.ed25519_pubkey_hex, hub_sig
            ));
        }
    }
    let upgrade_resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n{extra_headers}\r\n"
    );
    stream.write_all(upgrade_resp.as_bytes())?;
    stream.flush()?;

    let (out_tx, out_rx) = mpsc::channel::<Value>();
    let pending: Arc<Mutex<HashMap<String, mpsc::Sender<Value>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let disconnected = Arc::new(AtomicBool::new(false));
    let last_hb = Arc::new(AtomicU64::new(now_millis()));
    let latency = Arc::new(AtomicU64::new(1));

    {
        let mut nodes = global_registry()
            .nodes
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        nodes.insert(
            node.id.clone(),
            ConnectedTunnelNode {
                node_id: node.id.clone(),
                owner_person_id: node.owner_person_id.clone(),
                os: node.os.clone(),
                arch: node.arch.clone(),
                connected_ms: now_millis(),
                last_heartbeat_ms: last_hb.clone(),
                latency_ms: latency.clone(),
                out_tx: out_tx.clone(),
                pending: pending.clone(),
                disconnected: disconnected.clone(),
                e2ee_key,
            },
        );
    }

    desktop_control::set_node_remote_status(
        &root_data_dir,
        &node.id,
        "online",
        true,
        None,
        Some(1),
    );
    if let Some(ref bus) = events {
        bus.publish(
            "node_status",
            &node.owner_person_id,
            "",
            "",
            json!({
                "node_id": node.id,
                "owner_person_id": node.owner_person_id,
                "status": "online",
                "os": node.os,
                "arch": node.arch,
                "remote_active": true,
                "lease_holder": Value::Null,
                "latency_ms": 1,
            }),
        );
    }

    let flush_dir = root_data_dir.clone();
    let flush_nid = node.id.clone();
    std::thread::spawn(move || {
        let _ = flush_outbox_over_tunnel(&flush_dir, Some(&flush_nid));
    });

    stream.set_tunnel_read_timeout(Some(Duration::from_millis(15)));

    let mut last_received = std::time::Instant::now();
    loop {
        while let Ok(out_msg) = out_rx.try_recv() {
            let payload = match encode_ws_json(&out_msg, e2ee_key.as_ref()) {
                Ok(p) => p,
                Err(_) => continue,
            };
            if write_ws_frame(&mut stream, WsOpcode::Text, &payload, false).is_err() {
                disconnected.store(true, Ordering::Release);
                break;
            }
            if out_msg["method"].as_str() == Some("session.disconnect") {
                disconnected.store(true, Ordering::Release);
            }
        }
        if disconnected.load(Ordering::Acquire) {
            let _ = write_ws_frame(&mut stream, WsOpcode::Close, b"", false);
            break;
        }

        let received = read_ws_frame_nonblocking_idle(&mut stream);
        if matches!(received, Ok(Some(_))) {
            last_received = std::time::Instant::now();
        }
        match received {
            Ok(None) if last_received.elapsed() >= TUNNEL_SILENCE_LIMIT => break,
            Ok(None) => continue,
            Ok(Some(frame)) => match frame.opcode {
                WsOpcode::Close => break,
                WsOpcode::Ping => {
                    let _ = write_ws_frame(&mut stream, WsOpcode::Pong, &frame.payload, false);
                }
                WsOpcode::Pong => {
                    last_hb.store(now_millis(), Ordering::Relaxed);
                }
                WsOpcode::Text | WsOpcode::Binary => {
                    let Ok(msg) = decode_ws_json(&frame.payload, e2ee_key.as_ref()) else {
                        continue;
                    };
                    if let Some(id) = msg["id"].as_str() {
                        if msg.get("result").is_some() || msg.get("error").is_some() {
                            let tx_opt = {
                                let mut pmap = pending.lock().unwrap_or_else(|p| p.into_inner());
                                pmap.remove(id)
                            };
                            if let Some(tx) = tx_opt {
                                let _ = tx.send(msg);
                            }
                            continue;
                        }
                    }
                    // Node -> Hub inbound RPC (`heartbeat`, `ticket.sync`, `audit.append`)
                    let method = msg["method"].as_str().unwrap_or("");
                    let rpc_id = msg["id"].clone();
                    let resp_payload = match method {
                        "heartbeat" => {
                            last_hb.store(now_millis(), Ordering::Relaxed);
                            json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "ok": true, "ts_ms": now_millis() } })
                        }
                        "ticket.sync" => {
                            let res = crate::support_tickets::apply_hub_ticket_sync(
                                &root_data_dir,
                                &msg["params"],
                                events.as_ref(),
                            );
                            match res {
                                Ok(tkt) => json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "ok": true, "ticket": tkt.to_json() } }),
                                Err(e) => json!({ "jsonrpc": "2.0", "id": rpc_id, "error": { "code": -32000, "message": e } }),
                            }
                        }
                        "inventory.report" => {
                            crate::pc_inventory::on_report(&root_data_dir, &node, &msg["params"]);
                            json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "ok": true } })
                        }
                        "patch.report" => {
                            crate::pc_inventory::on_patch_report(&root_data_dir, &node.id, &msg["params"]);
                            json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "ok": true } })
                        }
                        "update.report" => {
                            crate::update_rings::on_report(&root_data_dir, &node, &msg["params"]);
                            json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "ok": true } })
                        }
                        "audit.append" => {
                            let p = &msg["params"];
                            let _ = desktop_control::record_audit_entry(
                                &root_data_dir,
                                p["actor_id"].as_str().unwrap_or(&node.owner_person_id),
                                p["actor_role"].as_str().unwrap_or("node"),
                                true,
                                &node.id,
                                &node.owner_person_id,
                                p["method"].as_str().unwrap_or("node_event"),
                                p["summary"].as_str().unwrap_or(""),
                                p["ok"].as_bool().unwrap_or(true),
                                p["before_snapshot_ref"].as_str().map(str::to_string),
                                p["after_snapshot_ref"].as_str().map(str::to_string),
                                p["ticket_id"].as_str().map(str::to_string),
                            );
                            json!({ "jsonrpc": "2.0", "id": rpc_id, "result": { "ok": true } })
                        }
                        other => json!({
                            "jsonrpc": "2.0",
                            "id": rpc_id,
                            "error": { "code": -32601, "message": format!("unknown hub method '{other}'") }
                        }),
                    };
                    if !rpc_id.is_null() {
                        if let Ok(bytes) = encode_ws_json(&resp_payload, e2ee_key.as_ref()) {
                            let _ = write_ws_frame(&mut stream, WsOpcode::Text, &bytes, false);
                        }
                    }
                }
                WsOpcode::Continuation => {}
            },
            Err(_) => break,
        }
    }

    disconnected.store(true, Ordering::Release);
    {
        let mut nodes = global_registry()
            .nodes
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        if nodes
            .get(&node.id)
            .is_some_and(|n| Arc::ptr_eq(&n.disconnected, &disconnected))
        {
            nodes.remove(&node.id);
        }
    }
    release_node_lease(&node.id, "*");
    desktop_control::set_node_remote_status(
        &root_data_dir,
        &node.id,
        "offline",
        false,
        None,
        None,
    );
    if let Some(ref bus) = events {
        bus.publish(
            "node_status",
            &node.owner_person_id,
            "",
            "",
            json!({
                "node_id": node.id,
                "owner_person_id": node.owner_person_id,
                "status": "offline",
                "os": node.os,
                "arch": node.arch,
                "remote_active": false,
                "lease_holder": Value::Null,
                "latency_ms": Value::Null,
            }),
        );
    }
    Ok(())
}

/// Standalone tunnel HTTP+WebSocket acceptor (for dedicated tunnel listeners and tests).
pub fn accept_standalone_tunnel_connection(
    mut stream: TcpStream,
    root_data_dir: PathBuf,
    events: Option<RunEventBus>,
) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut head_bytes = Vec::with_capacity(2048);
    let mut byte = [0u8; 1];
    while head_bytes.len() < 16_384 {
        match stream.read(&mut byte) {
            Ok(0) => return Ok(()),
            Ok(_) => {
                head_bytes.push(byte[0]);
                if head_bytes.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(e) => return Err(e),
        }
    }
    let head = String::from_utf8_lossy(&head_bytes);
    let mut lines = head.lines();
    let req_line = lines.next().unwrap_or("");
    let path = req_line.split_whitespace().nth(1).unwrap_or("");
    if !path.starts_with("/api/tunnel/ws") {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        return Ok(());
    }
    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let ws_key = headers
        .get("sec-websocket-key")
        .cloned()
        .unwrap_or_default();
    let node_id = headers
        .get("x-ergon-node-id")
        .cloned()
        .unwrap_or_default();
    let ts_str = headers
        .get("x-ergon-timestamp")
        .cloned()
        .unwrap_or_default();
    let nonce = headers
        .get("x-ergon-nonce")
        .or_else(|| headers.get("x-ergon-delivery"))
        .cloned()
        .unwrap_or_default();
    let sig = headers
        .get("x-ergon-signature")
        .cloned()
        .unwrap_or_default();
    let peer_e2ee = headers.get("x-ergon-e2ee-pub").map(String::as_str);

    if ws_key.is_empty() {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return Ok(());
    }
    match verify_node_ws_auth(&root_data_dir, &node_id, &ts_str, &nonce, &sig) {
        Ok(node) => upgrade_and_serve_tunnel_io_with_nonce(
            stream,
            &ws_key,
            &nonce,
            root_data_dir,
            node,
            events,
            peer_e2ee,
        ),
        Err(msg) => {
            let body = json!({ "error": msg }).to_string();
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(resp.as_bytes());
            Ok(())
        }
    }
}

pub fn start_standalone_tunnel_listener(
    listener: TcpListener,
    root_data_dir: PathBuf,
    events: Option<RunEventBus>,
    stop_flag: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    let _ = listener.set_nonblocking(true);
    std::thread::spawn(move || {
        while !stop_flag.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let dir = root_data_dir.clone();
                    let ev = events.clone();
                    std::thread::spawn(move || {
                        let _ = accept_standalone_tunnel_connection(stream, dir, ev);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(_) => break,
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Node-Agent Client Daemon (`ergon node-agent --hub <url> --token <ergd_...>`)
// ---------------------------------------------------------------------------

enum ClientStream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for ClientStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(t) => t.read(buf),
        }
    }
}

impl Write for ClientStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(t) => t.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(t) => t.flush(),
        }
    }
}

impl TunnelIo for ClientStream {
    fn set_tunnel_read_timeout(&self, dur: Option<Duration>) {
        let tcp = match self {
            Self::Plain(s) => s,
            Self::Tls(t) => t.get_ref(),
        };
        let _ = tcp.set_read_timeout(dur);
    }
}

fn parse_ws_target(hub_url: &str) -> Result<(bool, String, u16, String), String> {
    let trimmed = hub_url.trim().trim_end_matches('/');
    let (use_tls, rest) = if let Some(r) = trimmed.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("ws://") {
        (false, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("invalid hub url '{hub_url}'"));
    };
    let (host_port, base_path) = match rest.split_once('/') {
        Some((hp, p)) => (hp, format!("/{p}")),
        None => (rest, String::new()),
    };
    let (host, port) = if let Some(h) = host_port.strip_prefix('[') {
        let (addr, after) = h.split_once(']').ok_or("invalid IPv6 host")?;
        let p = after
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(if use_tls { 443 } else { 80 });
        (addr.to_string(), p)
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        let p = p_str.parse::<u16>().map_err(|_| "invalid port")?;
        (h.to_string(), p)
    } else {
        (host_port.to_string(), if use_tls { 443 } else { 80 })
    };
    let ws_path = if base_path.ends_with("/api/tunnel/ws") {
        base_path
    } else if base_path.is_empty() {
        "/api/tunnel/ws".to_string()
    } else {
        format!("{}/api/tunnel/ws", base_path.trim_end_matches('/'))
    };
    Ok((use_tls, host, port, ws_path))
}

fn build_client_tls_config(data_dir: &Path) -> Result<Arc<rustls::ClientConfig>, String> {
    let configured_ca = match std::env::var_os("ERGON_HUB_CA_CERT").filter(|p| !p.is_empty()) {
        Some(path) => Some(std::path::PathBuf::from(path)),
        None => {
            let saved = data_dir.join("hub-ca.pem");
            let there = saved.try_exists().map_err(|e| format!("Cannot inspect the saved hub CA certificate: {e}"))?;
            there.then_some(saved)
        }
    };
    crate::tls::client_config(configured_ca.as_deref()).map_err(|e| format!("The configured hub CA certificate cannot be used: {e}"))
}

#[allow(clippy::too_many_arguments)]
pub fn handle_node_rpc_request(
    data_dir: &Path,
    identity: &NodeIdentity,
    method: &str,
    params: &Value,
    meta: &Value,
    tracker: &ActiveChildTracker,
    sim_state: &mut desktop_driver::sim::VirtualDesktop,
    driver_hint: Option<&str>,
) -> (Result<Value, String>, bool) {
    let actor_id = meta["actor_id"].as_str().unwrap_or("hub");
    let actor_role = meta["actor_role"].as_str().unwrap_or("admin");
    let ticket_id = meta["ticket_id"].as_str();
    let mut should_disconnect = false;

    let res = match method {
        "session.disconnect" => {
            let killed = tracker.kill_all();
            should_disconnect = true;
            Ok(json!({
                "ok": true,
                "disconnected": true,
                "killed_pids": killed,
            }))
        }
        "session.status" => Ok(json!({
            "ok": true,
            "node_id": identity.node_id,
            "owner_person_id": identity.owner_person_id,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "driver": desktop_driver::active_driver_name(driver_hint),
            "active_child_pids": tracker.active_count(),
        })),
        "screen.capture" | "a11y.tree" | "list_windows" | "focus_window" | "click"
        | "double_click" | "type_text" | "hotkey" | "scroll" => {
            desktop_driver::execute_native_or_sim(driver_hint, method, params, Some(sim_state))
        }
        m if m.starts_with("input.") || m.starts_with("ui.") => {
            desktop_driver::execute_native_or_sim(driver_hint, m, params, Some(sim_state))
        }
        // The assistant's own programs and files get the person's rights, not the helper's.
        #[cfg(target_os = "windows")]
        "exec.run" | "fs.read" | "fs.write" | "fs.find" if params["as_person"] == true => {
            desktop_driver::ui_windows::as_person(method, params, tracker).unwrap_or_else(|| match method {
                "exec.run" => run_bounded_exec(params, tracker, driver_hint),
                "fs.read" => run_fs_read(params),
                "fs.write" => run_fs_write(params),
                _ => desktop_driver::run_fs_find(params),
            })
        }
        "exec.run" => run_bounded_exec(params, tracker, driver_hint),
        "fs.read" => run_fs_read(params),
        "fs.write" => run_fs_write(params),
        "fs.list" => run_fs_list(params),
        "fs.dirs" => run_fs_dirs(params),
        "fs.remove" => run_fs_remove(params),
        "fs.find" => desktop_driver::run_fs_find(params),
        "diag.bundle" => {
            let summary = crate::support_tickets::build_sanitized_diagnostics(
                data_dir,
                &identity.owner_person_id,
                params["recent_failure"].as_str(),
            );
            Ok(json!({
                "ok": true,
                "node_id": identity.node_id,
                "diagnostics": summary,
            }))
        }
        "ticket.sync" => {
            crate::support_tickets::apply_hub_ticket_sync(data_dir, params, None)
                .map(|t| json!({ "ok": true, "ticket": t.to_json() }))
        }
        "update.install" => crate::update_rings::node_install(data_dir, params),
        other => Err(format!("unsupported node RPC method '{other}'")),
    };

    let _ = append_node_audit(
        data_dir,
        actor_id,
        actor_role,
        ticket_id,
        method,
        res.is_ok(),
        params["before_snapshot_ref"].as_str(),
        params["after_snapshot_ref"].as_str(),
    );
    (res, should_disconnect)
}

/// Connect `ergon node-agent` outbound to the Hub's `/api/tunnel/ws` over RFC 6455 WebSocket
/// (plus optional TLS & E2EE X25519+ChaCha20-Poly1305) and serve RPCs until disconnected or stopped.
pub fn connect_and_serve_node_once(
    data_dir: &Path,
    identity: &NodeIdentity,
    use_e2ee: bool,
    stop_flag: Arc<AtomicBool>,
    tracker: ActiveChildTracker,
) -> Result<(), String> {
    let (use_tls, host, port, ws_path) = parse_ws_target(&identity.hub_url)?;
    let tcp = TcpStream::connect((host.as_str(), port))
        .map_err(|e| format!("connect {host}:{port}: {e}"))?;
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));

    let mut stream = if use_tls {
        let tls_cfg = build_client_tls_config(data_dir)?;
        let server_name = rustls_pki_types::ServerName::try_from(host.clone())
            .map_err(|_| format!("invalid TLS server name '{host}'"))?;
        let conn = rustls::ClientConnection::new(tls_cfg, server_name)
            .map_err(|e| format!("TLS handshake init: {e}"))?;
        ClientStream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp)))
    } else {
        ClientStream::Plain(tcp)
    };

    let mut rand_key = [0u8; 16];
    let mut rand_nonce = [0u8; 12];
    SystemRandom::new()
        .fill(&mut rand_key)
        .map_err(|_| "CSPRNG unavailable".to_string())?;
    SystemRandom::new()
        .fill(&mut rand_nonce)
        .map_err(|_| "CSPRNG unavailable".to_string())?;
    let ws_key = encode_base64(&rand_key);
    let nonce_hex = hex_encode(&rand_nonce);
    let ts_secs = now_millis() / 1000;
    let sig = identity.sign_ws_auth(ts_secs, &nonce_hex)?;

    let mut e2ee_priv: Option<EphemeralPrivateKey> = None;
    let mut e2ee_header = String::new();
    if use_e2ee {
        let priv_k = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new())
            .map_err(|_| "X25519 keygen failed".to_string())?;
        let pub_k = priv_k
            .compute_public_key()
            .map_err(|_| "X25519 pubkey failed".to_string())?;
        e2ee_header = format!("X-Ergon-E2EE-Pub: {}\r\n", hex_encode(pub_k.as_ref()));
        e2ee_priv = Some(priv_k);
    }

    let req = format!(
        "GET {ws_path} HTTP/1.1\r\n\
         Host: {host}:{port}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {ws_key}\r\n\
         Sec-WebSocket-Version: 13\r\n\
         X-Ergon-Node-Id: {}\r\n\
         X-Ergon-Timestamp: {ts_secs}\r\n\
         X-Ergon-Nonce: {nonce_hex}\r\n\
         X-Ergon-Signature: {sig}\r\n\
         {e2ee_header}\r\n",
        identity.node_id
    );
    stream
        .write_all(req.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("send ws upgrade: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| format!("read ws upgrade status: {e}"))?;
    if !status_line.contains("101") {
        return Err(format!("hub rejected ws upgrade: {}", status_line.trim()));
    }
    let mut resp_headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|e| format!("read ws header: {e}"))?;
        if line == "\r\n" || line == "\n" || line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            resp_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let expected_accept = ws_accept_key(&ws_key);
    let got_accept = resp_headers
        .get("sec-websocket-accept")
        .map(String::as_str)
        .unwrap_or("");
    if !tripwire::ct_eq(expected_accept.as_bytes(), got_accept.as_bytes()) {
        return Err("invalid Sec-WebSocket-Accept from hub".to_string());
    }

    let hub_e2ee_pub_str = resp_headers
        .get("x-ergon-e2ee-pub")
        .map(String::as_str)
        .unwrap_or("");
    if let Some(ref pinned_pub) = identity.hub_pubkey_hex {
        let got_hub_pub = resp_headers
            .get("x-ergon-hub-pub")
            .map(String::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !tripwire::ct_eq(pinned_pub.as_bytes(), got_hub_pub.as_bytes()) {
            return Err("rogue hub rejected: X-Ergon-Hub-Pub does not match pinned Hub key".to_string());
        }
        let got_hub_sig = resp_headers
            .get("x-ergon-hub-signature")
            .map(String::as_str)
            .unwrap_or("");
        verify_hub_ws_signature(
            pinned_pub,
            &identity.node_id,
            &ws_key,
            &nonce_hex,
            hub_e2ee_pub_str,
            got_hub_sig,
        )?;
    }

    let mut e2ee_key: Option<[u8; 32]> = None;
    if let (Some(priv_k), Some(hub_pub_hex)) = (e2ee_priv, resp_headers.get("x-ergon-e2ee-pub")) {
        let peer_bytes = hex_decode(hub_pub_hex)?;
        e2ee_key = Some(derive_x25519_session_key(
            priv_k,
            &peer_bytes,
            identity.node_id.as_bytes(),
        )?);
    }

    let mut stream = reader.into_inner();
    stream.set_tunnel_read_timeout(Some(Duration::from_millis(20)));

    // Drain any employee-side outbox items upon connecting
    let pending_outbox = list_outbox(data_dir);
    for item in pending_outbox {
        let sync_req = json!({
            "jsonrpc": "2.0",
            "id": format!("obx-{}", item.id),
            "method": item.kind,
            "params": item.payload,
        });
        if let Ok(bytes) = encode_ws_json(&sync_req, e2ee_key.as_ref()) {
            if write_ws_frame(&mut stream, WsOpcode::Text, &bytes, true).is_ok() {
                let _ = ack_outbox(data_dir, &item.id);
            }
        }
    }

    let sim_state = Arc::new(Mutex::new(desktop_driver::sim::VirtualDesktop::default()));
    let (out_tx, out_rx) = mpsc::channel::<Value>();
    // This PC tells the box what is on it now, and again every few hours, until the connection ends.
    let _inv_reporting = crate::pc_inventory::spawn_reporter(stop_flag.clone(), out_tx.clone());
    // This PC tells the box how its Ergon is doing (version, a newer one, put back) until the connection ends.
    let _update_reporting = crate::update_rings::spawn_reporter(data_dir.to_path_buf(), stop_flag.clone(), out_tx.clone());
    let mut last_hb_sent = std::time::Instant::now();

    while !stop_flag.load(Ordering::Acquire) {
        while let Ok(out_msg) = out_rx.try_recv() {
            if let Ok(bytes) = encode_ws_json(&out_msg, e2ee_key.as_ref()) {
                if write_ws_frame(&mut stream, WsOpcode::Text, &bytes, true).is_err() {
                    return Ok(());
                }
            }
        }
        if last_hb_sent.elapsed() >= Duration::from_secs(10) {
            let hb = json!({
                "jsonrpc": "2.0",
                "id": format!("hb-{}", now_millis()),
                "method": "heartbeat",
                "params": { "node_id": identity.node_id }
            });
            if let Ok(bytes) = encode_ws_json(&hb, e2ee_key.as_ref()) {
                if write_ws_frame(&mut stream, WsOpcode::Text, &bytes, true).is_err() {
                    break;
                }
            }
            last_hb_sent = std::time::Instant::now();
        }

        match read_ws_frame_nonblocking_idle(&mut stream) {
            Ok(None) => continue,
            Ok(Some(frame)) => match frame.opcode {
                WsOpcode::Close => break,
                WsOpcode::Ping => {
                    let _ = write_ws_frame(&mut stream, WsOpcode::Pong, &frame.payload, true);
                }
                WsOpcode::Pong => {}
                WsOpcode::Text | WsOpcode::Binary => {
                    let Ok(msg) = decode_ws_json(&frame.payload, e2ee_key.as_ref()) else {
                        continue;
                    };
                    let Some(method) = msg["method"].as_str().map(str::to_string) else {
                        continue;
                    };
                    let rpc_id = msg["id"].clone();
                    if method == "session.disconnect" {
                        let killed = tracker.kill_all();
                        let _ = append_node_audit(
                            data_dir,
                            msg["meta"]["actor_id"].as_str().unwrap_or("hub"),
                            msg["meta"]["actor_role"].as_str().unwrap_or("admin"),
                            msg["meta"]["ticket_id"].as_str(),
                            "session.disconnect",
                            true,
                            None,
                            None,
                        );
                        let reply = json!({
                            "jsonrpc": "2.0",
                            "id": rpc_id,
                            "result": { "ok": true, "disconnected": true, "killed_pids": killed }
                        });
                        if let Ok(bytes) = encode_ws_json(&reply, e2ee_key.as_ref()) {
                            let _ = write_ws_frame(&mut stream, WsOpcode::Text, &bytes, true);
                        }
                        let _ = write_ws_frame(&mut stream, WsOpcode::Close, b"", true);
                        return Ok(());
                    }

                    // Stop: end the programs running now and stay connected.
                    if method == "exec.stop" {
                        let killed = tracker.kill_all();
                        let _ = append_node_audit(
                            data_dir,
                            msg["meta"]["actor_id"].as_str().unwrap_or("hub"),
                            msg["meta"]["actor_role"].as_str().unwrap_or("employee"),
                            None,
                            "exec.stop",
                            true,
                            None,
                            None,
                        );
                        let reply = json!({
                            "jsonrpc": "2.0",
                            "id": rpc_id,
                            "result": { "ok": true, "killed_pids": killed }
                        });
                        if let Ok(bytes) = encode_ws_json(&reply, e2ee_key.as_ref()) {
                            let _ = write_ws_frame(&mut stream, WsOpcode::Text, &bytes, true);
                        }
                        continue;
                    }

                    // Dispatch RPC on a worker thread so `session.disconnect` can preempt
                    // long-running `exec.run` commands immediately (<50ms).
                    let w_dir = data_dir.to_path_buf();
                    let w_ident = identity.clone();
                    let w_params = msg["params"].clone();
                    let w_meta = msg["meta"].clone();
                    let w_tracker = tracker.clone();
                    let w_sim = sim_state.clone();
                    let w_tx = out_tx.clone();
                    std::thread::spawn(move || {
                        // Looking at the PC and patching it do not touch the simulated desktop and may take minutes.
                        let res = if crate::pc_inventory::is_node_method(&method) {
                            let res = crate::pc_inventory::node_rpc(&method, &w_params, w_tx.clone());
                            let (actor, role) = (w_meta["actor_id"].as_str().unwrap_or("hub"), w_meta["actor_role"].as_str().unwrap_or("admin"));
                            let _ = append_node_audit(&w_dir, actor, role, w_meta["ticket_id"].as_str(), &method, res.is_ok(), None, None);
                            res
                        } else {
                            let mut sim_guard = w_sim.lock().unwrap_or_else(|p| p.into_inner());
                            handle_node_rpc_request(&w_dir, &w_ident, &method, &w_params, &w_meta, &w_tracker, &mut sim_guard, None).0
                        };
                        let reply = match res {
                            Ok(val) => json!({ "jsonrpc": "2.0", "id": rpc_id, "result": val }),
                            Err(err) => json!({
                                "jsonrpc": "2.0",
                                "id": rpc_id,
                                "error": { "code": -32000, "message": err }
                            }),
                        };
                        let _ = w_tx.send(reply);
                    });
                }
                WsOpcode::Continuation => {}
            },
            Err(_) => break,
        }
    }
    Ok(())
}

pub fn run_node_agent_loop(
    data_dir: &Path,
    hub_url: &str,
    token: Option<&str>,
    name: &str,
    use_e2ee: bool,
    once: bool,
    stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    run_node_agent_loop_pinned(data_dir, hub_url, token, name, None, use_e2ee, once, stop_flag)
}

#[allow(clippy::too_many_arguments)]
pub fn run_node_agent_loop_pinned(
    data_dir: &Path,
    hub_url: &str,
    token: Option<&str>,
    name: &str,
    expected_hub_pubkey: Option<&str>,
    use_e2ee: bool,
    once: bool,
    stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("create node data dir: {e}"))?;
    let identity =
        enroll_or_load_identity_pinned(data_dir, hub_url, token, name, expected_hub_pubkey)?;
    let tracker = ActiveChildTracker::new();
    loop {
        if stop_flag.load(Ordering::Acquire) {
            tracker.kill_all();
            return Ok(());
        }
        let res = connect_and_serve_node_once(
            data_dir,
            &identity,
            use_e2ee,
            stop_flag.clone(),
            tracker.clone(),
        );
        if once || stop_flag.load(Ordering::Acquire) {
            tracker.kill_all();
            return res;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Utility for tests / callers needing deterministic replay-check state reset.
pub fn reset_nonce_cache_for_tests() {
    let mut guard = WS_NONCE_CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(m) = guard.as_mut() {
        m.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_idle_read_does_not_drop_the_tunnel() {
        struct Interrupted;
        impl Read for Interrupted {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::Interrupted.into())
            }
        }
        assert!(matches!(read_ws_frame_nonblocking_idle(&mut Interrupted), Ok(None)));
    }

    #[test]
    fn exec_run_is_mutating_even_when_the_caller_says_read_only() {
        assert!(is_mutating_rpc_method("exec.run"));
        assert!(!is_mutating_rpc_method("fs.read"));
    }

    #[test]
    fn a_computer_that_goes_silent_is_dropped() {
        let dir = std::env::temp_dir().join(format!("ergon-silent-node-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token =
            desktop_control::mint_pair_token(&dir, "alice", "admin", "Desk", None).unwrap();
        let node = desktop_control::pair_node_with_keys(
            &dir,
            token["token"].as_str().unwrap(),
            "Desk",
            "linux",
            "x86_64",
            Some("sim"),
            None,
            None,
        )
        .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // Connected, then nothing: what a sleeping or unplugged computer looks like.
        let _silent = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (hub_side, _) = listener.accept().unwrap();
        let (done_tx, done_rx) = mpsc::channel();
        let hub_dir = dir.clone();
        std::thread::spawn(move || {
            let _ = upgrade_and_serve_tunnel_io(hub_side, "key", hub_dir, node, None, None);
            let _ = done_tx.send(());
        });
        let closed = done_rx.recv_timeout(Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&dir);
        closed.expect("the hub kept a silent tunnel open");
    }

    #[test]
    fn rfc6455_sha1_test_vector() {
        // RFC 6455 Section 1.3 official example key -> accept
        assert_eq!(
            ws_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn e2ee_x25519_chacha20_roundtrip() {
        let rng = SystemRandom::new();
        let a_priv = EphemeralPrivateKey::generate(&X25519, &rng).unwrap();
        let a_pub = a_priv.compute_public_key().unwrap();
        let b_priv = EphemeralPrivateKey::generate(&X25519, &rng).unwrap();
        let b_pub = b_priv.compute_public_key().unwrap();

        let key_a = derive_x25519_session_key(a_priv, b_pub.as_ref(), b"node-test").unwrap();
        let key_b = derive_x25519_session_key(b_priv, a_pub.as_ref(), b"node-test").unwrap();
        assert_eq!(key_a, key_b);

        let env = seal_e2ee_envelope(&key_a, b"secret remote frame").unwrap();
        let plain = open_e2ee_envelope(&key_b, &env).unwrap();
        assert_eq!(plain, b"secret remote frame");
    }

    #[test]
    fn hub_identity_signs_and_verifies_upgrade_challenge() {
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-data").join(format!("hubid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let id1 = load_or_init_hub_identity(&dir).unwrap();
        let id2 = load_or_init_hub_identity(&dir).unwrap();
        assert_eq!(id1.ed25519_pubkey_hex, id2.ed25519_pubkey_hex);
        assert_eq!(id1.fingerprint.len(), 19);

        let sig = id1
            .sign_ws_upgrade("node-1", "wskey123", "nonce456", "e2eepub789")
            .unwrap();
        assert!(verify_hub_ws_signature(
            &id1.ed25519_pubkey_hex,
            "node-1",
            "wskey123",
            "nonce456",
            "e2eepub789",
            &sig
        )
        .is_ok());
        assert!(verify_hub_ws_signature(
            &id1.ed25519_pubkey_hex,
            "node-1",
            "wskey123",
            "tampered",
            "e2eepub789",
            &sig
        )
        .is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod older_computer_tests {
    #[test]
    fn an_older_computer_says_to_update_it() {
        assert!(super::plain_node_error("unsupported node RPC method 'fs.dirs'").contains("Update Ergon there"));
        assert_eq!(super::plain_node_error("access denied"), "access denied");
    }
}
