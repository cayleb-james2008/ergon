//! Integration & security test suite for Ergon v0.50 Frontier Local Voice Engine.

use ergon_rs::{serve_with_gate, voice_engine, Config};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    root: PathBuf,
    cfg: Config,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base
            .join("test-data")
            .join(format!("voice-{}-{}-{label}", std::process::id(), id));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("data");
        let workspace_dir = data_dir.join("workspace");
        let memory_path = data_dir.join("memory.md");
        let cfg = Config {
            data_dir,
            workspace_dir,
            memory_path,
            model_base_url: "http://127.0.0.1:9/v1".to_string(),
            model_id: "stub".to_string(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        Self { root, cfg }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn spawn_test_http(cfg: Config, gate: &str) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let gate_s = gate.to_string();
    std::thread::spawn(move || {
        let _ = serve_with_gate(listener, cfg, Some(gate_s));
    });
    for _ in 0..40 {
        if TcpStream::connect(addr).is_ok() {
            return addr;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    addr
}

fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    gate: &str,
    content_type: &str,
    body: &[u8],
) -> (u16, HashMap<String, String>, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nX-Ergon-Gate: {gate}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body).unwrap();
    stream.flush().unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head_str = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head_str.split("\r\n");
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .unwrap_or("500")
        .parse::<u16>()
        .unwrap();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    (status, headers, raw[split + 4..].to_vec())
}

fn tiny_wav_bytes() -> Vec<u8> {
    let mut wav = Vec::with_capacity(44 + 3200);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + 3200).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&16000u32.to_le_bytes());
    wav.extend_from_slice(&32000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&3200u32.to_le_bytes());
    wav.resize(44 + 3200, 0);
    wav
}

fn spawn_mock_voice_sidecar(expected_token: &str) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let token = expected_token.to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tok = token.clone();
            std::thread::spawn(move || {
                let mut s = stream;
                let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = match s.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&chunk[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos);
                            let h = String::from_utf8_lossy(&buf[..pos]);
                            for line in h.split("\r\n") {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(pos) = header_end {
                        if buf.len() >= pos + 4 + content_len {
                            break;
                        }
                    }
                }
                let pos = match header_end {
                    Some(p) => p,
                    None => return,
                };
                let head_str = String::from_utf8_lossy(&buf[..pos]);
                let mut lines = head_str.split("\r\n");
                let req_line = lines.next().unwrap_or("");
                let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                let mut auth_ok = false;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("x-voice-token") && v.trim() == tok {
                            auth_ok = true;
                        }
                    }
                }
                if !auth_ok {
                    let resp = "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: 24\r\nConnection: close\r\n\r\n{\"error\":\"unauthorized\"}";
                    let _ = s.write_all(resp.as_bytes());
                    return;
                }
                let body = &buf[pos + 4..];
                match path {
                    "/turn-check" => {
                        let out = br#"{"ok":true,"complete":true,"probability":0.93,"latency_ms":11,"engine":"smart-turn-v3.2"}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len());
                        let _ = s.write_all(resp.as_bytes());
                        let _ = s.write_all(out);
                    }
                    "/stt" => {
                        assert!(body.starts_with(b"RIFF"));
                        let out = br#"{"ok":true,"text":"Check Q4 vendor renewal clauses","latency_ms":42,"model":"nemo-parakeet-tdt-0.6b-v3"}"#;
                        let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", out.len());
                        let _ = s.write_all(resp.as_bytes());
                        let _ = s.write_all(out);
                    }
                    "/tts" => {
                        let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                        assert!(!v["text"].as_str().unwrap_or("").is_empty());
                        let wav = tiny_wav_bytes();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nX-Voice-Engine: kokoro-82m-v1.0\r\nX-Voice-Latency-Ms: 28\r\nConnection: close\r\n\r\n",
                            wav.len()
                        );
                        let _ = s.write_all(resp.as_bytes());
                        let _ = s.write_all(&wav);
                    }
                    _ => {
                        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = s.write_all(resp.as_bytes());
                    }
                }
                let _ = s.flush();
            });
        }
    });
    addr
}

#[test]
fn voice_download_allowlist_and_hardware_catalog() {
    assert!(voice_engine::validate_model_download_url(
        "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx"
    ).is_ok());
    assert!(voice_engine::validate_model_download_url(
        "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/main/smart-turn-v3.2-cpu.onnx"
    ).is_ok());
    assert!(voice_engine::validate_model_download_url(
        "https://us.aws.cdn.hf.co/xet-bridge-us/model.onnx"
    ).is_ok());

    assert!(voice_engine::validate_model_download_url(
        "http://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx"
    ).is_err());
    assert!(voice_engine::validate_model_download_url("https://169.254.169.254/latest/meta-data").is_err());
    assert!(voice_engine::validate_model_download_url("https://evil.example/model.onnx").is_err());
    assert!(voice_engine::validate_model_download_url("https://evil-hf.co/model.onnx").is_err());

    let hw = voice_engine::detect_hardware();
    assert!(hw.cpu_cores >= 1);
    let cat = voice_engine::catalog_json(&hw);
    assert_eq!(cat["components"]["stt"], "NVIDIA Parakeet TDT 0.6B v3 (INT8 ONNX)");
    assert_eq!(cat["components"]["vad"], "Silero VAD v5");
    assert_eq!(cat["components"]["turn_detection"], "Pipecat Smart Turn v3.2");
    assert_eq!(cat["components"]["tts_default"], "Kokoro-82M v1.0");
    assert_eq!(cat["components"]["tts_studio"], "Qwen3-TTS 12Hz 0.6B CustomVoice");
}

#[test]
fn voice_http_routes_and_sidecar_roundtrip() {
    let tmp = TempDir::new("http-roundtrip");
    let gate = "voice-test-gate";
    let addr = spawn_test_http(tmp.cfg.clone(), gate);

    let (st, _h, body) = http_req(addr, "GET", "/api/voice/status", gate, "application/json", b"");
    assert_eq!(st, 200);
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["state"], "not_installed");
    assert!(v["catalog"]["profiles"].as_array().unwrap().len() >= 2);

    let (st, _h, body) = http_req(addr, "GET", "/api/voice/config", gate, "application/json", b"");
    assert_eq!(st, 200);
    let cv: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(cv["enabled"], true);

    let (st, _h, body) = http_req(
        addr,
        "POST",
        "/api/voice/settings",
        gate,
        "application/json",
        br#"{"voice":"af_nova","speed":2.5,"mode":"push_to_talk","barge_in":false}"#,
    );
    assert_eq!(st, 200);
    let sv: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(sv["settings"]["voice"], "af_nova");
    assert_eq!(sv["settings"]["speed"], 1.35);
    assert_eq!(sv["settings"]["mode"], "push_to_talk");
    assert_eq!(sv["settings"]["barge_in"], false);

    // Uninstalled TTS returns 503 with helpful message (not 500 panic).
    let (st, _h, err_body) = http_req(
        addr,
        "POST",
        "/api/voice/tts",
        gate,
        "application/json",
        br#"{"text":"Hello"}"#,
    );
    assert_eq!(st, 503);
    assert!(String::from_utf8_lossy(&err_body).contains("Install voice chat"));

    // Uninstall route cleanly returns not_installed.
    let (st, _h, un_body) = http_req(addr, "POST", "/api/voice/uninstall", gate, "application/json", b"{}");
    assert_eq!(st, 200);
    let un: Value = serde_json::from_slice(&un_body).unwrap();
    assert_eq!(un["state"], "not_installed");

    // Direct VoiceManager + authenticated loopback sidecar verification.
    let vm = voice_engine::VoiceManager::new(&tmp.cfg.data_dir);
    assert!(vm
        .attach_loopback_sidecar_for_test("http://10.0.0.5:9999", "t", "standard")
        .is_err());

    let sidecar_addr = spawn_mock_voice_sidecar("secret-loopback-token");
    vm.attach_loopback_sidecar_for_test(
        &format!("http://{sidecar_addr}"),
        "secret-loopback-token",
        "standard",
    )
    .unwrap();

    let wav_in = tiny_wav_bytes();
    let tc = vm.turn_check(&wav_in).unwrap();
    assert_eq!(tc["complete"], true);
    assert_eq!(tc["engine"], "smart-turn-v3.2");

    let stt = vm.transcribe(&wav_in).unwrap();
    assert_eq!(stt["text"], "Check Q4 vendor renewal clauses");

    let (tts_wav, tts_hdrs) = vm
        .synthesize(&json!({ "text": "Ready to help!", "voice": "af_heart", "speed": 1.0 }))
        .unwrap();
    assert!(tts_wav.starts_with(b"RIFF"));
    assert_eq!(tts_hdrs.get("x-voice-engine").map(String::as_str), Some("kokoro-82m-v1.0"));

    // Wrong token is rejected cleanly.
    vm.attach_loopback_sidecar_for_test(
        &format!("http://{sidecar_addr}"),
        "wrong-token",
        "standard",
    )
    .unwrap();
    assert!(vm.transcribe(&wav_in).is_err());
}
