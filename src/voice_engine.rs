//! Frontier Local Voice Engine (`VoiceManager`):
//! - Hardware-aware profile recommendation (`standard`: Kokoro-82M v1.0 + Parakeet TDT v3 INT8 + Silero VAD v5 + Pipecat Smart Turn v3.2;
//!   optional `studio`: + Qwen3-TTS 0.6B CustomVoice on CUDA GPUs >= 6 GB VRAM).
//! - Zero-prerequisite managed bootstrap via standalone `uv` + Python 3.12 venv under `<DATA_DIR>/voice/`.
//! - Strict HTTPS host allowlist for asset downloads, atomic download progress, clean cancellation & removal.
//! - Ephemeral `127.0.0.1` loopback Python sidecar authenticated with `X-Voice-Token`.

use crate::records::now_millis;
use crate::tools::{atomic_write_bytes, atomic_write_bytes_with_mode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const VOICE_SIDECAR_PY: &str = include_str!("voice_sidecar.py");

pub const PROFILE_STANDARD: &str = "standard";
pub const PROFILE_STUDIO: &str = "studio";

const KOKORO_MODEL_URL: &str =
    "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx";
const KOKORO_VOICES_URL: &str =
    "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin";
const SMART_TURN_URL: &str =
    "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/main/smart-turn-v3.2-cpu.onnx";

const ALLOWED_MODEL_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "huggingface.co",
    "cas-bridge.xethub.hf.co",
    "cdn-lfs.hf.co",
    "cdn-lfs-us-1.hf.co",
    "cdn-lfs-us-1.huggingface.co",
];

fn is_allowed_model_host(host: &str) -> bool {
    if host.is_empty()
        || host.contains("..")
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return false;
    }
    ALLOWED_MODEL_HOSTS.contains(&host)
        || host.ends_with(".hf.co")
        || host.ends_with(".huggingface.co")
        || host.ends_with(".githubusercontent.com")
}

#[derive(Clone, Debug)]
pub struct HardwareProfile {
    pub os: String,
    pub arch: String,
    pub cpu_cores: usize,
    pub ram_gb: f64,
    pub gpu_name: Option<String>,
    pub vram_mb: Option<u64>,
    pub cuda_available: bool,
    pub recommended_profile: String,
}

#[derive(Clone, Debug, Default)]
pub struct InstallProgress {
    pub state: String, // not_installed | installing | starting | ready | error
    pub profile: String,
    pub stage: String,
    pub detail: String,
    pub percent: u8,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}

type SidecarHttpResponse = (u16, HashMap<String, String>, Vec<u8>);

struct SidecarHandle {
    base_url: String,
    token: String,
    child: Option<Child>,
}

pub struct VoiceManager {
    voice_dir: PathBuf,
    progress: Arc<Mutex<InstallProgress>>,
    cancel_flag: Arc<AtomicBool>,
    sidecar: Arc<Mutex<Option<SidecarHandle>>>,
    start_lock: Arc<Mutex<()>>,
    settings: Arc<Mutex<Value>>,
    hardware: HardwareProfile,
}

impl Drop for VoiceManager {
    fn drop(&mut self) {
        self.stop_sidecar();
    }
}

impl VoiceManager {
    pub fn new(data_dir: &Path) -> Arc<Self> {
        let voice_dir = data_dir.join("voice");
        let hardware = detect_hardware();
        let manifest = load_manifest(&voice_dir);
        let settings = load_settings(&voice_dir, &hardware);

        let initial_state = if is_bundle_complete(&voice_dir, &manifest) {
            "installed"
        } else {
            "not_installed"
        };
        let initial_profile = manifest["profile"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(&hardware.recommended_profile)
            .to_string();

        Arc::new(Self {
            voice_dir,
            progress: Arc::new(Mutex::new(InstallProgress {
                state: if initial_state == "installed" {
                    "installed".to_string()
                } else {
                    "not_installed".to_string()
                },
                profile: initial_profile,
                stage: if initial_state == "installed" {
                    "Installed locally".to_string()
                } else {
                    "Ready to install".to_string()
                },
                detail: String::new(),
                percent: if initial_state == "installed" { 100 } else { 0 },
                bytes_downloaded: 0,
                total_bytes: 0,
                error: None,
            })),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            sidecar: Arc::new(Mutex::new(None)),
            start_lock: Arc::new(Mutex::new(())),
            settings: Arc::new(Mutex::new(settings)),
            hardware,
        })
    }

    /// Loopback-only hook for automated tests verifying Rust proxy & route integration without fetching ~600MB of weights.
    pub fn attach_loopback_sidecar_for_test(
        &self,
        base_url: &str,
        token: &str,
        profile: &str,
    ) -> Result<(), String> {
        let host = extract_loopback_host(base_url)?;
        if host != "127.0.0.1" && host != "::1" && host != "localhost" {
            return Err("external voice sidecar override must bind strictly to loopback".into());
        }
        *self.sidecar.lock().unwrap() = Some(SidecarHandle {
            base_url: base_url.trim_end_matches('/').to_string(),
            token: token.to_string(),
            child: None,
        });
        let mut p = self.progress.lock().unwrap();
        p.state = "ready".to_string();
        p.profile = normalize_profile(profile);
        p.stage = "Voice ready".to_string();
        p.detail = "Local frontier voice stack active".to_string();
        p.percent = 100;
        p.error = None;
        Ok(())
    }

    pub fn hardware(&self) -> &HardwareProfile {
        &self.hardware
    }

    pub fn status_json(&self) -> Value {
        let mut p = self.progress.lock().unwrap().clone();
        let sidecar_running = self.sidecar.lock().unwrap().is_some();
        if p.state == "installed" && sidecar_running {
            p.state = "ready".to_string();
        }
        let manifest = load_manifest(&self.voice_dir);
        let settings = self.settings.lock().unwrap().clone();
        let installed = p.state == "ready" || is_bundle_complete(&self.voice_dir, &manifest);

        json!({
            "ok": true,
            "state": p.state,
            "installed": installed,
            "sidecar_running": sidecar_running,
            "profile": p.profile,
            "progress": {
                "stage": p.stage,
                "detail": p.detail,
                "percent": p.percent,
                "bytes_downloaded": p.bytes_downloaded,
                "total_bytes": p.total_bytes,
                "error": p.error,
            },
            "hardware": {
                "os": self.hardware.os,
                "arch": self.hardware.arch,
                "cpu_cores": self.hardware.cpu_cores,
                "ram_gb": self.hardware.ram_gb,
                "gpu_name": self.hardware.gpu_name,
                "vram_mb": self.hardware.vram_mb,
                "cuda_available": self.hardware.cuda_available,
                "recommended_profile": self.hardware.recommended_profile,
            },
            "catalog": catalog_json(&self.hardware),
            "settings": settings,
            "manifest": manifest,
        })
    }

    pub fn update_settings(&self, patch: &Value) -> Result<Value, String> {
        let mut cfg = self.settings.lock().unwrap();
        if let Some(v) = patch["voice"].as_str() {
            let trimmed = v.trim();
            if !trimmed.is_empty() && trimmed.len() <= 48 {
                cfg["voice"] = json!(trimmed);
            }
        }
        if let Some(speed) = patch["speed"].as_f64() {
            cfg["speed"] = json!(speed.clamp(0.75, 1.35));
        }
        if let Some(mode) = patch["mode"].as_str() {
            if matches!(mode, "hands_free" | "push_to_talk") {
                cfg["mode"] = json!(mode);
            }
        }
        if let Some(barge) = patch["barge_in"].as_bool() {
            cfg["barge_in"] = json!(barge);
        }
        let _ = std::fs::create_dir_all(&self.voice_dir);
        let raw = serde_json::to_vec_pretty(&*cfg).map_err(|e| e.to_string())?;
        atomic_write_bytes(&self.voice_dir.join("settings.json"), &raw)
            .map_err(|e| e.to_string())?;
        Ok(cfg.clone())
    }

    pub fn start_install(self: &Arc<Self>, requested_profile: Option<&str>) -> Value {
        let profile = normalize_profile(
            requested_profile.unwrap_or(&self.hardware.recommended_profile),
        );
        {
            let mut p = self.progress.lock().unwrap();
            if p.state == "installing" || p.state == "starting" {
                return self.status_json();
            }
            self.cancel_flag.store(false, Ordering::SeqCst);
            p.state = "installing".to_string();
            p.profile = profile.clone();
            p.stage = "Preparing isolated voice runtime".to_string();
            p.detail = "Checking local tools and hardware".to_string();
            p.percent = 4;
            p.bytes_downloaded = 0;
            p.total_bytes = if profile == PROFILE_STUDIO {
                1_950_000_000
            } else {
                620_000_000
            };
            p.error = None;
        }

        let mgr = Arc::clone(self);
        std::thread::Builder::new()
            .name("ergon-voice-installer".into())
            .spawn(move || {
                if let Err(err) = mgr.run_install_pipeline(&profile) {
                    let mut p = mgr.progress.lock().unwrap();
                    if mgr.cancel_flag.load(Ordering::SeqCst) {
                        p.state = "not_installed".to_string();
                        p.stage = "Install cancelled".to_string();
                        p.detail = String::new();
                        p.percent = 0;
                        p.error = None;
                    } else {
                        p.state = "error".to_string();
                        p.stage = "Voice setup hit an error".to_string();
                        p.error = Some(err.clone());
                        p.detail = err;
                    }
                }
            })
            .ok();

        self.status_json()
    }

    pub fn cancel_install(&self) -> Value {
        self.cancel_flag.store(true, Ordering::SeqCst);
        let mut p = self.progress.lock().unwrap();
        if p.state == "installing" || p.state == "starting" {
            p.state = "not_installed".to_string();
            p.stage = "Cancelling setup".to_string();
            p.detail = "Stopping downloads cleanly".to_string();
            p.percent = 0;
        }
        drop(p);
        self.status_json()
    }

    pub fn uninstall(&self) -> Result<Value, String> {
        self.cancel_flag.store(true, Ordering::SeqCst);
        self.stop_sidecar();
        if self.voice_dir.exists() {
            let _ = std::fs::remove_dir_all(&self.voice_dir);
        }
        let mut p = self.progress.lock().unwrap();
        *p = InstallProgress {
            state: "not_installed".to_string(),
            profile: self.hardware.recommended_profile.clone(),
            stage: "Ready to install".to_string(),
            detail: String::new(),
            percent: 0,
            bytes_downloaded: 0,
            total_bytes: 0,
            error: None,
        };
        drop(p);
        Ok(self.status_json())
    }

    pub fn ensure_ready(&self) -> Result<(), String> {
        if self.sidecar.lock().unwrap().is_some() {
            return Ok(());
        }
        let _guard = self.start_lock.lock().unwrap();
        if self.sidecar.lock().unwrap().is_some() {
            return Ok(());
        }
        let manifest = load_manifest(&self.voice_dir);
        if !is_bundle_complete(&self.voice_dir, &manifest) {
            return Err("Voice chat models are not installed yet. Click Install voice chat first.".into());
        }
        let profile = manifest["profile"]
            .as_str()
            .unwrap_or(&self.hardware.recommended_profile)
            .to_string();
        self.spawn_sidecar(&profile)
    }

    pub fn turn_check(&self, wav_bytes: &[u8]) -> Result<Value, String> {
        self.ensure_ready()?;
        let (status, _headers, body) =
            self.call_sidecar("POST", "/turn-check", Some(("audio/wav", wav_bytes)))?;
        if status >= 400 {
            return Err(format!("turn-check failed ({status}): {}", String::from_utf8_lossy(&body)));
        }
        serde_json::from_slice(&body).map_err(|e| format!("invalid turn-check JSON: {e}"))
    }

    pub fn transcribe(&self, wav_bytes: &[u8]) -> Result<Value, String> {
        self.ensure_ready()?;
        let (status, _headers, body) =
            self.call_sidecar("POST", "/stt", Some(("audio/wav", wav_bytes)))?;
        if status >= 400 {
            return Err(format!("speech recognition failed ({status}): {}", String::from_utf8_lossy(&body)));
        }
        serde_json::from_slice(&body).map_err(|e| format!("invalid stt JSON: {e}"))
    }

    pub fn synthesize(&self, req: &Value) -> Result<(Vec<u8>, HashMap<String, String>), String> {
        self.ensure_ready()?;
        let payload = serde_json::to_vec(req).map_err(|e| e.to_string())?;
        let (status, headers, body) =
            self.call_sidecar("POST", "/tts", Some(("application/json", &payload)))?;
        if status >= 400 {
            return Err(format!("speech synthesis failed ({status}): {}", String::from_utf8_lossy(&body)));
        }
        Ok((body, headers))
    }

    fn run_install_pipeline(&self, profile: &str) -> Result<(), String> {
        std::fs::create_dir_all(self.voice_dir.join("bin"))
            .map_err(|e| format!("create voice bin dir: {e}"))?;
        std::fs::create_dir_all(self.voice_dir.join("models"))
            .map_err(|e| format!("create voice models dir: {e}"))?;

        let uv_bin = self.ensure_uv_binary()?;
        self.check_cancelled()?;

        self.set_progress("installing", "Creating isolated Python 3.12 runtime", "Zero changes to system Python", 16);
        let venv_dir = self.voice_dir.join(".venv");
        if !venv_python_path(&venv_dir).exists() {
            run_hidden_cmd(
                &uv_bin,
                &[
                    "venv",
                    "--python",
                    "3.12",
                    venv_dir.to_str().unwrap_or(".venv"),
                ],
                &self.voice_dir,
            )?;
        }
        self.check_cancelled()?;

        let venv_py = venv_python_path(&venv_dir);
        self.set_progress(
            "installing",
            "Installing ONNX voice inference packages",
            "Parakeet TDT v3, Silero VAD, Kokoro-82M, Smart Turn runtime",
            28,
        );
        let py_str = venv_py.to_str().ok_or("invalid venv python path")?;
        let mut pip_args = vec![
            "pip",
            "install",
            "--python",
            py_str,
            "onnx-asr[cpu,hub]",
            "kokoro-onnx",
            "soundfile",
            "numpy",
        ];
        if cfg!(windows) {
            pip_args.push("msvc-runtime");
        }
        if profile == PROFILE_STUDIO && self.hardware.cuda_available {
            pip_args.push("qwen-tts");
        }
        run_hidden_cmd(&uv_bin, &pip_args, &self.voice_dir)?;
        self.check_cancelled()?;

        // Download pinned frontier ONNX files with strict HTTPS host allowlist + byte progress.
        let models_dir = self.voice_dir.join("models");
        let downloads = [
            (
                KOKORO_MODEL_URL,
                models_dir.join("kokoro-v1.0.onnx"),
                "Downloading Kokoro-82M neural TTS model (~326 MB)",
                40u8,
                68u8,
            ),
            (
                KOKORO_VOICES_URL,
                models_dir.join("voices-v1.0.bin"),
                "Downloading Kokoro speaker voice pack (~28 MB)",
                68u8,
                74u8,
            ),
            (
                SMART_TURN_URL,
                models_dir.join("smart-turn-v3.2-cpu.onnx"),
                "Downloading Pipecat Smart Turn v3.2 turn detector (~8 MB)",
                74u8,
                78u8,
            ),
        ];

        for (url, dest, stage_label, pct_start, pct_end) in downloads {
            self.check_cancelled()?;
            if !dest.exists() || std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0) < 1024 {
                self.download_allowlisted_file(url, &dest, stage_label, pct_start, pct_end)?;
            }
        }
        self.check_cancelled()?;

        // Pre-warm Parakeet TDT v3 INT8 + Silero VAD + Kokoro-82M inside the sidecar so first call is instant.
        self.set_progress(
            "starting",
            "Downloading & warming up Parakeet TDT v3 speech model",
            "Preparing live low-latency call session",
            82,
        );
        self.spawn_sidecar(profile)?;
        let (status, _hdr, body) = self.call_sidecar("POST", "/warmup", Some(("application/json", b"{}")))?;
        if status >= 400 {
            return Err(format!("sidecar warmup failed ({status}): {}", String::from_utf8_lossy(&body)));
        }

        let manifest = json!({
            "version": 1,
            "profile": profile,
            "installed_ms": now_millis(),
            "stt": "nemo-parakeet-tdt-0.6b-v3-int8",
            "vad": "silero-vad-v5",
            "turn_detection": "smart-turn-v3.2",
            "tts_standard": "kokoro-82m-v1.0",
            "tts_studio": if profile == PROFILE_STUDIO { "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice" } else { "" },
        });
        let raw_manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
        atomic_write_bytes(&self.voice_dir.join("manifest.json"), &raw_manifest)
            .map_err(|e| e.to_string())?;

        let mut p = self.progress.lock().unwrap();
        p.state = "ready".to_string();
        p.profile = profile.to_string();
        p.stage = "Voice chat ready".to_string();
        p.detail = "Local frontier speech & voice ready".to_string();
        p.percent = 100;
        p.error = None;
        Ok(())
    }

    fn ensure_uv_binary(&self) -> Result<PathBuf, String> {
        let local_uv = self
            .voice_dir
            .join("bin")
            .join(if cfg!(windows) { "uv.exe" } else { "uv" });
        if local_uv.exists() {
            return Ok(local_uv);
        }
        // Check PATH first (`uv --version`).
        if let Some(found) = find_in_path(if cfg!(windows) { "uv.exe" } else { "uv" }) {
            return Ok(found);
        }

        self.set_progress(
            "installing",
            "Fetching standalone uv runtime manager",
            "Installing isolated Python toolchain",
            8,
        );

        let url = uv_download_url()?;
        if cfg!(windows) {
            let zip_path = self.voice_dir.join("bin").join("uv.zip");
            self.download_allowlisted_file(url, &zip_path, "Downloading standalone uv", 8, 15)?;
            extract_uv_exe_from_zip(&zip_path, &local_uv)?;
            let _ = std::fs::remove_file(&zip_path);
        } else {
            let tgz_path = self.voice_dir.join("bin").join("uv.tar.gz");
            self.download_allowlisted_file(url, &tgz_path, "Downloading standalone uv", 8, 15)?;
            extract_uv_from_targz(&tgz_path, &self.voice_dir.join("bin"), &local_uv)?;
            let _ = std::fs::remove_file(&tgz_path);
        }
        Ok(local_uv)
    }

    fn download_allowlisted_file(
        &self,
        url: &str,
        dest: &Path,
        stage_label: &str,
        pct_start: u8,
        pct_end: u8,
    ) -> Result<(), String> {
        validate_model_download_url(url)?;

        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout(Duration::from_secs(1800))
            .redirects(6)
            .build();
        let resp = agent
            .get(url)
            .set("User-Agent", "Ergon/0.50")
            .call()
            .map_err(|e| format!("download failed ({url}): {e}"))?;

        // Also validate the final resolved host after any CDN redirects.
        validate_model_download_url(resp.get_url())?;

        let content_len = resp
            .header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let tmp = dest.with_extension("part");
        let mut out = std::fs::File::create(&tmp)
            .map_err(|e| format!("create download temp {}: {e}", tmp.display()))?;
        let mut reader = resp.into_reader();
        let mut buf = [0u8; 32 * 1024];
        let mut written = 0u64;
        let mut last_tick = Instant::now();

        loop {
            self.check_cancelled()?;
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("read download stream: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("write download temp: {e}"))?;
            written += n as u64;
            if last_tick.elapsed() >= Duration::from_millis(200) {
                last_tick = Instant::now();
                let mut p = self.progress.lock().unwrap();
                p.stage = stage_label.to_string();
                p.bytes_downloaded = written;
                if content_len > 0 {
                    p.total_bytes = content_len;
                    let frac = (written as f64 / content_len as f64).clamp(0.0, 1.0);
                    p.percent = (pct_start as f64 + frac * (pct_end - pct_start) as f64) as u8;
                    p.detail = format!(
                        "{:.1} / {:.1} MB",
                        written as f64 / 1_048_576.0,
                        content_len as f64 / 1_048_576.0
                    );
                }
            }
        }
        out.flush().map_err(|e| format!("flush download: {e}"))?;
        drop(out);
        if dest.exists() {
            let _ = std::fs::remove_file(dest);
        }
        std::fs::rename(&tmp, dest).map_err(|e| format!("finalize model file: {e}"))?;
        Ok(())
    }

    fn spawn_sidecar(&self, profile: &str) -> Result<(), String> {
        let script_path = self.voice_dir.join("voice_sidecar.py");
        atomic_write_bytes(&script_path, VOICE_SIDECAR_PY.as_bytes())
            .map_err(|e| e.to_string())?;
        let py_bin = venv_python_path(&self.voice_dir.join(".venv"));
        if !py_bin.exists() {
            return Err("Voice Python runtime is missing — re-install voice chat".into());
        }

        let token = generate_ephemeral_token();
        let mut cmd = Command::new(&py_bin);
        cmd.arg(&script_path)
            .current_dir(&self.voice_dir)
            .env("PYTHONUNBUFFERED", "1")
            .env("ERGON_VOICE_TOKEN", &token)
            .env("ERGON_VOICE_MODELS_DIR", self.voice_dir.join("models"))
            .env("ERGON_VOICE_PROFILE", profile)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        apply_no_window(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to launch voice sidecar: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or("voice sidecar stdout unavailable")?;
        let stderr = child.stderr.take();
        let err_tail: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        if let Some(err_stream) = stderr {
            let err_sink = err_tail.clone();
            std::thread::Builder::new()
                .name("ergon-voice-stderr".into())
                .spawn(move || {
                    let mut reader = BufReader::new(err_stream);
                    let mut line = String::new();
                    while let Ok(n) = reader.read_line(&mut line) {
                        if n == 0 {
                            break;
                        }
                        if let Ok(mut buf) = err_sink.lock() {
                            buf.push_str(&line);
                            if buf.len() > 1500 {
                                let mut keep_from = buf.len().saturating_sub(1500);
                                while keep_from < buf.len() && !buf.is_char_boundary(keep_from) {
                                    keep_from += 1;
                                }
                                let drained = buf.split_off(keep_from);
                                *buf = drained;
                            }
                        }
                        line.clear();
                    }
                })
                .ok();
        }

        let (tx, rx) = std::sync::mpsc::channel::<Result<u16, String>>();
        std::thread::Builder::new()
            .name("ergon-voice-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                while let Ok(n) = reader.read_line(&mut line) {
                    if n == 0 {
                        break;
                    }
                    if let Some(rest) = line.trim().strip_prefix("READY_PORT=") {
                        if let Ok(port) = rest.parse::<u16>() {
                            let _ = tx.send(Ok(port));
                            break;
                        }
                    }
                    line.clear();
                }
                let _ = tx.send(Err("voice sidecar exited before reporting READY_PORT".into()));
            })
            .ok();

        let port = match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(Ok(port)) => port,
            Ok(Err(e)) => {
                let _ = child.kill();
                let _ = child.wait();
                let detail = err_tail.lock().map(|s| s.trim().to_string()).unwrap_or_default();
                if detail.is_empty() {
                    return Err(e);
                }
                return Err(format!("{e}: {detail}"));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                let detail = err_tail.lock().map(|s| s.trim().to_string()).unwrap_or_default();
                if detail.is_empty() {
                    return Err("timed out waiting for local voice sidecar port".into());
                }
                return Err(format!("timed out waiting for local voice sidecar port: {detail}"));
            }
        };

        let base_url = format!("http://127.0.0.1:{port}");
        *self.sidecar.lock().unwrap() = Some(SidecarHandle {
            base_url,
            token,
            child: Some(child),
        });
        Ok(())
    }

    fn stop_sidecar(&self) {
        let handle = self.sidecar.lock().unwrap().take();
        if let Some(mut h) = handle {
            if let Some(mut child) = h.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    fn call_sidecar(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, &[u8])>,
    ) -> Result<SidecarHttpResponse, String> {
        let (base_url, token) = {
            let guard = self.sidecar.lock().unwrap();
            let h = guard
                .as_ref()
                .ok_or_else(|| "local voice sidecar is not running".to_string())?;
            (h.base_url.clone(), h.token.clone())
        };
        let timeout = if path == "/warmup" {
            Duration::from_secs(600)
        } else {
            Duration::from_secs(120)
        };
        http_loopback_request(&base_url, &token, method, path, body, timeout)
    }

    fn check_cancelled(&self) -> Result<(), String> {
        if self.cancel_flag.load(Ordering::SeqCst) {
            Err("cancelled by user".into())
        } else {
            Ok(())
        }
    }

    fn set_progress(&self, state: &str, stage: &str, detail: &str, percent: u8) {
        let mut p = self.progress.lock().unwrap();
        p.state = state.to_string();
        p.stage = stage.to_string();
        p.detail = detail.to_string();
        p.percent = percent;
    }
}

pub fn normalize_profile(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case(PROFILE_STUDIO) {
        PROFILE_STUDIO.to_string()
    } else {
        PROFILE_STANDARD.to_string()
    }
}

pub fn validate_model_download_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .ok_or_else(|| format!("voice download URL must use https://: {trimmed}"))?;
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if !is_allowed_model_host(&host) {
        return Err(format!("disallowed voice model host: {host}"));
    }
    Ok(())
}

pub fn detect_hardware() -> HardwareProfile {
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let ram_gb = detect_ram_gb();
    let (gpu_name, vram_mb) = detect_nvidia_gpu();
    let cuda_available = gpu_name.is_some() && vram_mb.unwrap_or(0) >= 4096;
    let recommended_profile = if vram_mb.unwrap_or(0) >= 6144 {
        PROFILE_STUDIO.to_string()
    } else {
        PROFILE_STANDARD.to_string()
    };

    HardwareProfile {
        os,
        arch,
        cpu_cores,
        ram_gb,
        gpu_name,
        vram_mb,
        cuda_available,
        recommended_profile,
    }
}

pub fn catalog_json(hw: &HardwareProfile) -> Value {
    json!({
        "profiles": [
            {
                "id": PROFILE_STANDARD,
                "name": "Frontier Standard",
                "subtitle": "Parakeet TDT v3 + Silero VAD + Smart Turn v3 + Kokoro-82M",
                "size_mb": 620,
                "recommended": hw.recommended_profile == PROFILE_STANDARD,
                "requires_gpu": false,
                "voices": [
                    { "id": "af_heart", "label": "Heart (Natural US)", "engine": "kokoro" },
                    { "id": "af_bella", "label": "Bella (Warm US)", "engine": "kokoro" },
                    { "id": "af_nova", "label": "Nova (Clear US)", "engine": "kokoro" },
                    { "id": "am_michael", "label": "Michael (Calm US)", "engine": "kokoro" },
                    { "id": "am_fenrir", "label": "Fenrir (Deep US)", "engine": "kokoro" },
                    { "id": "bf_emma", "label": "Emma (UK)", "engine": "kokoro" },
                    { "id": "bm_george", "label": "George (UK)", "engine": "kokoro" }
                ]
            },
            {
                "id": PROFILE_STUDIO,
                "name": "Frontier Studio Pro",
                "subtitle": "Standard stack + Qwen3-TTS 0.6B GPU CustomVoice",
                "size_mb": 1950,
                "recommended": hw.recommended_profile == PROFILE_STUDIO,
                "requires_gpu": true,
                "gpu_supported": hw.cuda_available,
                "voices": [
                    { "id": "af_heart", "label": "Heart (Kokoro Fast)", "engine": "kokoro" },
                    { "id": "Vivian", "label": "Vivian (Qwen3 Studio)", "engine": "qwen3_tts" },
                    { "id": "Ryan", "label": "Ryan (Qwen3 Studio)", "engine": "qwen3_tts" },
                    { "id": "Serena", "label": "Serena (Qwen3 Studio)", "engine": "qwen3_tts" },
                    { "id": "af_nova", "label": "Nova (Kokoro Fast)", "engine": "kokoro" },
                    { "id": "am_michael", "label": "Michael (Kokoro Fast)", "engine": "kokoro" }
                ]
            }
        ],
        "components": {
            "stt": "NVIDIA Parakeet TDT 0.6B v3 (INT8 ONNX)",
            "vad": "Silero VAD v5",
            "turn_detection": "Pipecat Smart Turn v3.2",
            "tts_default": "Kokoro-82M v1.0",
            "tts_studio": "Qwen3-TTS 12Hz 0.6B CustomVoice"
        }
    })
}

fn load_manifest(voice_dir: &Path) -> Value {
    std::fs::read_to_string(voice_dir.join("manifest.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}))
}

fn load_settings(voice_dir: &Path, _hw: &HardwareProfile) -> Value {
    std::fs::read_to_string(voice_dir.join("settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| {
            json!({
                "voice": "af_heart",
                "speed": 1.0,
                "mode": "hands_free",
                "barge_in": true
            })
        })
}

fn is_bundle_complete(voice_dir: &Path, manifest: &Value) -> bool {
    let models = voice_dir.join("models");
    manifest["version"].as_u64().is_some()
        && venv_python_path(&voice_dir.join(".venv")).exists()
        && models.join("kokoro-v1.0.onnx").exists()
        && models.join("voices-v1.0.bin").exists()
}

fn venv_python_path(venv_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        venv_dir.join("Scripts").join("python.exe")
    } else {
        venv_dir.join("bin").join("python")
    }
}

fn detect_ram_gb() -> f64 {
    #[cfg(target_os = "linux")]
    if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb_str) = rest.split_whitespace().next() {
                    if let Ok(kb) = kb_str.parse::<f64>() {
                        return ((kb / 1_048_576.0) * 10.0).round() / 10.0;
                    }
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-Command",
            "[math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)",
        ]);
        apply_no_window(&mut cmd);
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                if let Ok(val) = String::from_utf8_lossy(&out.stdout).trim().parse::<f64>() {
                    return val;
                }
            }
        }
    }
    16.0
}

fn detect_nvidia_gpu() -> (Option<String>, Option<u64>) {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=name,memory.total",
        "--format=csv,noheader,nounits",
    ]);
    apply_no_window(&mut cmd);
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = text.lines().next() {
                let mut parts = first.split(',').map(str::trim);
                if let (Some(name), Some(mb_s)) = (parts.next(), parts.next()) {
                    let mb = mb_s.parse::<u64>().ok();
                    if !name.is_empty() {
                        return (Some(name.to_string()), mb);
                    }
                }
            }
        }
    }
    (None, None)
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn uv_download_url() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => {
            Ok("https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-pc-windows-msvc.zip")
        }
        ("linux", "x86_64") => {
            Ok("https://github.com/astral-sh/uv/releases/latest/download/uv-x86_64-unknown-linux-gnu.tar.gz")
        }
        ("linux", "aarch64") => {
            Ok("https://github.com/astral-sh/uv/releases/latest/download/uv-aarch64-unknown-linux-gnu.tar.gz")
        }
        (os, arch) => Err(format!("unsupported platform for auto-uv install: {os}/{arch}")),
    }
}

fn extract_uv_from_targz(archive: &Path, bin_dir: &Path, dest_uv: &Path) -> Result<(), String> {
    let mut cmd = Command::new("tar");
    cmd.args([
        "-xzf",
        archive.to_str().ok_or("invalid tar path")?,
        "-C",
        bin_dir.to_str().ok_or("invalid bin path")?,
    ]);
    let out = cmd.output().map_err(|e| format!("tar extract failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("tar failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    if dest_uv.exists() {
        return Ok(());
    }
    // Check one level deep (`uv-x86_64-unknown-linux-gnu/uv`).
    if let Ok(entries) = std::fs::read_dir(bin_dir) {
        for entry in entries.flatten() {
            let nested = entry.path().join("uv");
            if nested.is_file() {
                std::fs::copy(&nested, dest_uv).map_err(|e| format!("copy uv binary: {e}"))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(dest_uv, std::fs::Permissions::from_mode(0o755));
                }
                return Ok(());
            }
        }
    }
    Err("uv executable not found inside downloaded archive".into())
}

fn extract_uv_exe_from_zip(zip_path: &Path, dest_uv_exe: &Path) -> Result<(), String> {
    let data = std::fs::read(zip_path).map_err(|e| format!("read uv zip: {e}"))?;
    let bytes = find_zip_entry_bytes(&data, "uv.exe")?;
    atomic_write_bytes_with_mode(dest_uv_exe, &bytes, Some(0o755)).map_err(|e| e.to_string())
}

/// Pure-Rust ZIP Central Directory reader locating a clean basename entry (supports data-descriptor bit 3 ZIPs).
fn find_zip_entry_bytes(data: &[u8], target_basename: &str) -> Result<Vec<u8>, String> {
    let min_eocd = 22usize;
    if data.len() < min_eocd {
        return Err("invalid zip archive".into());
    }
    let search_start = data.len().saturating_sub(65_557);
    let eocd_off = (search_start..=data.len() - min_eocd)
        .rev()
        .find(|&i| &data[i..i + 4] == b"PK\x05\x06")
        .ok_or("zip end-of-central-directory signature not found")?;

    let cd_size = u32::from_le_bytes([
        data[eocd_off + 12],
        data[eocd_off + 13],
        data[eocd_off + 14],
        data[eocd_off + 15],
    ]) as usize;
    let cd_off = u32::from_le_bytes([
        data[eocd_off + 16],
        data[eocd_off + 17],
        data[eocd_off + 18],
        data[eocd_off + 19],
    ]) as usize;

    let mut pos = cd_off;
    let cd_end = cd_off.saturating_add(cd_size).min(data.len());
    while pos + 46 <= cd_end {
        if &data[pos..pos + 4] != b"PK\x01\x02" {
            break;
        }
        let method = u16::from_le_bytes([data[pos + 10], data[pos + 11]]);
        let comp_size = u32::from_le_bytes([
            data[pos + 20],
            data[pos + 21],
            data[pos + 22],
            data[pos + 23],
        ]) as usize;
        let name_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[pos + 30], data[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[pos + 32], data[pos + 33]]) as usize;
        let local_off = u32::from_le_bytes([
            data[pos + 42],
            data[pos + 43],
            data[pos + 44],
            data[pos + 45],
        ]) as usize;
        let name_start = pos + 46;
        if name_start + name_len > data.len() {
            return Err("truncated zip central directory".into());
        }
        let name = String::from_utf8_lossy(&data[name_start..name_start + name_len]);
        let clean_name = name.rsplit('/').next().unwrap_or(&name);
        if clean_name.eq_ignore_ascii_case(target_basename) && !name.contains("..") {
            if local_off + 30 > data.len() || &data[local_off..local_off + 4] != b"PK\x03\x04" {
                return Err("corrupt zip local header".into());
            }
            let l_name_len =
                u16::from_le_bytes([data[local_off + 26], data[local_off + 27]]) as usize;
            let l_extra_len =
                u16::from_le_bytes([data[local_off + 28], data[local_off + 29]]) as usize;
            let data_start = local_off + 30 + l_name_len + l_extra_len;
            if data_start + comp_size > data.len() {
                return Err("truncated zip payload".into());
            }
            let payload = &data[data_start..data_start + comp_size];
            return match method {
                0 => Ok(payload.to_vec()),
                8 => miniz_oxide::inflate::decompress_to_vec(payload)
                    .map_err(|e| format!("deflate decompress failed: {e:?}")),
                other => Err(format!("unsupported zip compression method {other}")),
            };
        }
        pos = name_start + name_len + extra_len + comment_len;
    }
    Err(format!("{target_basename} not found in zip archive"))
}

fn run_hidden_cmd(bin: &Path, args: &[&str], cwd: &Path) -> Result<(), String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);
    let out = cmd.output().map_err(|e| format!("run {}: {e}", bin.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "{} failed ({}): {}{}",
            bin.display(),
            out.status,
            stderr.trim(),
            if stderr.trim().is_empty() { stdout.trim() } else { "" }
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn apply_no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn apply_no_window(_cmd: &mut Command) {}

fn generate_ephemeral_token() -> String {
    use ring::rand::{SecureRandom, SystemRandom};
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 24];
    let _ = rng.fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn extract_loopback_host(base_url: &str) -> Result<String, String> {
    let rest = base_url
        .trim()
        .strip_prefix("http://")
        .ok_or_else(|| "loopback sidecar URL must start with http://".to_string())?;
    let host_port = rest.split('/').next().unwrap_or("");
    let host = if let Some(h) = host_port.strip_prefix('[') {
        h.split(']').next().unwrap_or("").to_string()
    } else {
        host_port.split(':').next().unwrap_or("").to_string()
    };
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !ip.is_loopback() {
            return Err(format!("non-loopback IP rejected: {ip}"));
        }
    } else if !host.eq_ignore_ascii_case("localhost") {
        return Err(format!("non-loopback host rejected: {host}"));
    }
    Ok(host)
}

fn http_loopback_request(
    base_url: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<(&str, &[u8])>,
    timeout: Duration,
) -> Result<SidecarHttpResponse, String> {
    extract_loopback_host(base_url)?;
    let addr = base_url
        .trim()
        .strip_prefix("http://")
        .ok_or("invalid loopback URL")?
        .split('/')
        .next()
        .ok_or("missing host:port")?;
    let mut stream = TcpStream::connect(addr).map_err(|e| format!("connect voice sidecar: {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let (ct, payload) = body.unwrap_or(("application/json", b""));
    let req_head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nX-Voice-Token: {token}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream
        .write_all(req_head.as_bytes())
        .and_then(|_| stream.write_all(payload))
        .and_then(|_| stream.flush())
        .map_err(|e| format!("write voice sidecar: {e}"))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("read voice sidecar: {e}"))?;
    let split_pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("malformed HTTP response from voice sidecar")?;
    let head_str = String::from_utf8_lossy(&raw[..split_pos]);
    let mut lines = head_str.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Ok((status, headers, raw[split_pos + 4..].to_vec()))
}
