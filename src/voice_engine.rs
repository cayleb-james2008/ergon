//! Frontier Local Voice Engine (`VoiceManager`):
//! - Hardware-aware profile recommendation (`standard`: Kokoro-82M v1.0 + Parakeet TDT v3 INT8 + Silero VAD v5 + Pipecat Smart Turn v3.2;
//!   optional `studio`: + Qwen3-TTS 0.6B CustomVoice on CUDA GPUs >= 6 GB VRAM).
//! - Zero-prerequisite managed bootstrap via standalone `uv` + Python 3.12 venv under `<DATA_DIR>/voice/`.
//! - Every download pinned to an exact URL + SHA-256 (checked before use), redirects re-checked against a host allowlist.
//! - Ephemeral `127.0.0.1` loopback Python sidecar authenticated with `X-Voice-Token`.

use crate::records::now_millis;
use crate::voice_phonon_pack::{PHONON_FILES, PHONON_VOICES};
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

const VOICE_REQUIREMENTS_LOCK: &str = include_str!("voice-requirements.lock");
const VOICE_STUDIO_REQUIREMENTS_LOCK: &str = include_str!("voice-studio-requirements.lock");

/// Exact uv release we install, and the managed CPython build it creates the venv with.
const UV_VERSION: &str = "0.13.13";
const VOICE_PYTHON_VERSION: &str = "3.12.16";

/// A downloaded file pinned to one exact URL, SHA-256 and size. `path` is relative to the download dir.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PinnedFile {
    pub(crate) url: &'static str,
    pub(crate) sha256: &'static str,
    pub(crate) size: u64,
    pub(crate) path: &'static str,
    pub(crate) label: &'static str,
}

const UV_FILES: &[(&str, &str, PinnedFile)] = &[
    ("windows", "x86_64", PinnedFile {
        url: "https://github.com/astral-sh/uv/releases/download/0.13.13/uv-x86_64-pc-windows-msvc.zip",
        sha256: "b656d0fee47bfac6d2656743c74131b248aaadcfa7359fa0b0c05b07d8ed576a",
        size: 15_732_878,
        path: "uv.zip",
        label: "Downloading voice files",
    }),
    ("linux", "x86_64", PinnedFile {
        url: "https://github.com/astral-sh/uv/releases/download/0.13.13/uv-x86_64-unknown-linux-gnu.tar.gz",
        sha256: "f5721ccf97321af0b405ca7d615a830a332848e3dfb293bcd93e95c829ab37a9",
        size: 17_316_400,
        path: "uv.tar.gz",
        label: "Downloading voice files",
    }),
    ("linux", "aarch64", PinnedFile {
        url: "https://github.com/astral-sh/uv/releases/download/0.13.13/uv-aarch64-unknown-linux-gnu.tar.gz",
        sha256: "0fde2c32458c8679c6abfd391a99a3c313527d777859ac2331aa9882bff0aa9e",
        size: 16_264_870,
        path: "uv.tar.gz",
        label: "Downloading voice files",
    }),
];

/// Every model file the sidecar loads, downloaded into `<voice>/models/` before it starts.
const MODEL_FILES: &[PinnedFile] = &[
    PinnedFile {
        url: "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx",
        sha256: "7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5",
        size: 325_532_387,
        path: "kokoro-v1.0.onnx",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin",
        sha256: "bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d",
        size: 28_214_398,
        path: "voices-v1.0.bin",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/f766f81d3cfdf7737ac64aad813d91bbfd56bf93/smart-turn-v3.2-cpu.onnx",
        sha256: "2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f",
        size: 8_679_182,
        path: "smart-turn-v3.2-cpu.onnx",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce/config.json",
        sha256: "666903c76b9798caf2c210afd4f6cd60b08a8dbf9800ec8d7a3bc0d2148ac466",
        size: 97,
        path: "parakeet-tdt-0.6b-v3-int8/config.json",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce/decoder_joint-model.int8.onnx",
        sha256: "eea7483ee3d1a30375daedc8ed83e3960c91b098812127a0d99d1c8977667a70",
        size: 18_202_004,
        path: "parakeet-tdt-0.6b-v3-int8/decoder_joint-model.int8.onnx",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce/encoder-model.int8.onnx",
        sha256: "6139d2fa7e1b086097b277c7149725edbab89cc7c7ae64b23c741be4055aff09",
        size: 652_183_999,
        path: "parakeet-tdt-0.6b-v3-int8/encoder-model.int8.onnx",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce/vocab.txt",
        sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
        size: 93_939,
        path: "parakeet-tdt-0.6b-v3-int8/vocab.txt",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://huggingface.co/istupakov/silero-vad-onnx/resolve/b3e3ee3cce4c11ceb63b1a0b229d916069c1ddf6/config.json",
        sha256: "1094039d370c82889582ba739a3d1caac5754c8b3a17a66a534200c9f72086e2",
        size: 30,
        path: "silero-vad/config.json",
        label: "Downloading voice files",
    },
    PinnedFile {
        url: "https://huggingface.co/istupakov/silero-vad-onnx/resolve/b3e3ee3cce4c11ceb63b1a0b229d916069c1ddf6/silero_vad.onnx",
        sha256: "1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3",
        size: 2_327_524,
        path: "silero-vad/silero_vad.onnx",
        label: "Downloading voice files",
    },
];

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
    phonon_tried: AtomicBool,
}

impl Drop for VoiceManager {
    fn drop(&mut self) {
        self.stop_sidecar();
    }
}

/// A voice folder copied from another computer (a preinstalled pack) has a Python link pointing at the old
/// place. Pointing it at the Python that travelled in the folder needs no network.
fn repair_moved_pack(voice_dir: &Path) {
    let venv = voice_dir.join(".venv");
    let uv = voice_dir.join("bin").join(if cfg!(windows) { "uv.exe" } else { "uv" });
    if venv_python_path(&venv).exists() || !voice_dir.join("python").is_dir() || !uv.is_file() || load_manifest(voice_dir)["version"].as_u64().is_none() {
        return;
    }
    let _ = run_hidden_cmd(
        &uv,
        &["venv", "--allow-existing", "--managed-python", "--python", VOICE_PYTHON_VERSION, "--offline", "--no-python-downloads", ".venv"],
        voice_dir,
    );
}

impl VoiceManager {
    pub fn new(data_dir: &Path) -> Arc<Self> {
        let voice_dir = data_dir.join("voice");
        repair_moved_pack(&voice_dir);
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
            phonon_tried: AtomicBool::new(false),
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
        p.detail = "Voice is on this computer".to_string();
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
            "phonon_ready": phonon_supported() && phonon_present(&self.voice_dir),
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
                1_200_000_000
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

        self.set_progress("installing", "Setting up voice", "Nothing else on this computer is changed", 16);
        let venv_dir = self.voice_dir.join(".venv");
        if !venv_python_path(&venv_dir).exists() {
            run_hidden_cmd(
                &uv_bin,
                &[
                    "venv",
                    "--managed-python",
                    "--python",
                    VOICE_PYTHON_VERSION,
                    venv_dir.to_str().unwrap_or(".venv"),
                ],
                &self.voice_dir,
            )?;
        }
        self.check_cancelled()?;

        // Python packages come only from the embedded lock files: exact versions, every wheel hash-checked.
        self.set_progress(
            "installing",
            "Installing voice components",
            "This takes a few minutes",
            20,
        );
        self.install_requirements(&uv_bin, profile)?;

        // Download every pinned model file (SHA-256 checked) so the sidecar never fetches anything itself.
        let models_dir = self.voice_dir.join("models");
        let files: Vec<&PinnedFile> = MODEL_FILES.iter().chain(PHONON_FILES.iter().filter(|_| phonon_supported())).collect();
        let total: u64 = files.iter().map(|f| f.size).sum();
        let mut done = 0u64;
        for file in files {
            self.check_cancelled()?;
            let pct_start = 30 + (done * 60 / total) as u8;
            done += file.size;
            let pct_end = 30 + (done * 60 / total) as u8;
            self.download_verified(file, &models_dir.join(file.path), pct_start, pct_end)?;
        }
        self.check_cancelled()?;

        // Pre-warm Parakeet TDT v3 INT8 + Silero VAD + Kokoro-82M inside the sidecar so first call is instant.
        self.set_progress(
            "starting",
            "Getting the voice ready",
            "Almost there",
            92,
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
        p.detail = "Voice is on this computer".to_string();
        p.percent = 100;
        p.error = None;
        Ok(())
    }

    /// Installs the embedded lock files into the voice venv (a no-op for what is already there).
    fn install_requirements(&self, uv_bin: &Path, profile: &str) -> Result<(), String> {
        let venv_py = venv_python_path(&self.voice_dir.join(".venv"));
        let py_str = venv_py.to_str().ok_or("invalid venv python path")?;
        let mut locks = vec![("voice-requirements.lock", VOICE_REQUIREMENTS_LOCK)];
        if profile == PROFILE_STUDIO && self.hardware.cuda_available {
            locks.push(("voice-studio-requirements.lock", VOICE_STUDIO_REQUIREMENTS_LOCK));
        }
        for (name, contents) in locks {
            let lock_path = self.voice_dir.join(name);
            atomic_write_bytes(&lock_path, contents.as_bytes()).map_err(|e| e.to_string())?;
            let lock_str = lock_path.to_str().ok_or("invalid lock file path")?;
            run_hidden_cmd(uv_bin, &["pip", "install", "--python", py_str, "--require-hashes", "-r", lock_str], &self.voice_dir)?;
            self.check_cancelled()?;
        }
        Ok(())
    }

    /// A voice pack installed before Phonon existed gets it added quietly in the background, once per run. Kokoro keeps
    /// working throughout, and a failure just leaves the Phonon voices out until the next start.
    pub fn top_up_phonon(self: &Arc<Self>) {
        if !is_bundle_complete(&self.voice_dir, &load_manifest(&self.voice_dir)) || !phonon_supported() || phonon_present(&self.voice_dir) || self.phonon_tried.swap(true, Ordering::SeqCst) {
            return;
        }
        let mgr = Arc::clone(self);
        std::thread::Builder::new()
            .name("ergon-voice-phonon".into())
            .spawn(move || {
                let profile = load_manifest(&mgr.voice_dir)["profile"].as_str().map(normalize_profile).unwrap_or_default();
                let result = mgr.ensure_uv_binary().and_then(|uv| mgr.install_requirements(&uv, &profile)).and_then(|_| {
                    PHONON_FILES.iter().try_for_each(|f| download_pinned(f, &mgr.voice_dir.join("models").join(f.path), |_| Ok(())))
                });
                if let Err(e) = result {
                    eprintln!("voice: could not add the Phonon voices: {e}");
                }
            })
            .ok();
    }

    fn ensure_uv_binary(&self) -> Result<PathBuf, String> {
        let bin_dir = self.voice_dir.join("bin");
        let local_uv = bin_dir.join(if cfg!(windows) { "uv.exe" } else { "uv" });
        if uv_is_pinned_version(&local_uv) {
            return Ok(local_uv);
        }
        let _ = std::fs::remove_file(&local_uv);

        self.set_progress(
            "installing",
            "Setting up voice",
            "Getting the tools it needs",
            8,
        );

        // The archive is SHA-256 checked before it is renamed into place, so only verified bytes are extracted.
        let file = uv_pinned_file()?;
        let archive = bin_dir.join(file.path);
        self.download_verified(&file, &archive, 8, 15)?;
        if cfg!(windows) {
            extract_uv_exe_from_zip(&archive, &local_uv)?;
        } else {
            extract_uv_from_targz(&archive, &bin_dir, &local_uv)?;
        }
        let _ = std::fs::remove_file(&archive);
        Ok(local_uv)
    }

    /// Downloads `file.url` to `dest` (see `download_pinned`), reporting progress and honouring cancel.
    fn download_verified(&self, file: &PinnedFile, dest: &Path, pct_start: u8, pct_end: u8) -> Result<(), String> {
        let mut last_tick = Instant::now();
        download_pinned(file, dest, |written| {
            self.check_cancelled()?;
            if last_tick.elapsed() >= Duration::from_millis(200) {
                last_tick = Instant::now();
                let frac = (written as f64 / file.size as f64).clamp(0.0, 1.0);
                let mut p = self.progress.lock().unwrap();
                p.stage = file.label.to_string();
                p.bytes_downloaded = written;
                p.total_bytes = file.size;
                p.percent = (pct_start as f64 + frac * (pct_end - pct_start) as f64) as u8;
                p.detail = format!("{:.1} / {:.1} MB", written as f64 / 1_048_576.0, file.size as f64 / 1_048_576.0);
            }
            Ok(())
        })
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
            .env("ERGON_VOICE_PHONON", if phonon_supported() { "1" } else { "0" })
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Every standard model is pre-downloaded and hash-checked; only Studio's Qwen3-TTS still loads from the hub.
        if profile != PROFILE_STUDIO {
            cmd.env("HF_HUB_OFFLINE", "1");
        }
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

/// Downloads `file.url` to `dest`, keeping it only if its size and SHA-256 match the pin.
/// An existing `dest` is re-hashed first and reused only if it still matches. `tick` gets the bytes
/// written so far after every chunk and can stop the download by returning an error.
pub(crate) fn download_pinned(file: &PinnedFile, dest: &Path, tick: impl FnMut(u64) -> Result<(), String>) -> Result<(), String> {
    if file_matches_pin(dest, file) {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let mut tmp_name = dest.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".part");
    let tmp = dest.with_file_name(tmp_name);
    if let Err(e) = stream_pinned(file, &tmp, tick) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, dest).map_err(|e| format!("finalize {}: {e}", dest.display()))
}

fn stream_pinned(file: &PinnedFile, tmp: &Path, mut tick: impl FnMut(u64) -> Result<(), String>) -> Result<(), String> {
    use sha2::{Digest, Sha256};

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout(Duration::from_secs(1800))
        .redirects(0)
        .build();
    // Follow redirects by hand so every hop is checked against the host allowlist.
    let mut url = file.url.to_string();
    let mut resp = None;
    for _ in 0..6 {
        validate_model_download_url(&url)?;
        let r = agent
            .get(&url)
            .set("User-Agent", "Ergon/0.50")
            .call()
            .map_err(|e| format!("download failed ({url}): {e}"))?;
        if !(300..400).contains(&r.status()) {
            resp = Some(r);
            break;
        }
        let location = r
            .header("Location")
            .ok_or_else(|| format!("redirect without Location from {url}"))?;
        url = resolve_redirect(&url, location)?;
    }
    let resp = resp.ok_or_else(|| format!("too many redirects downloading {}", file.url))?;

    let mut out = std::fs::File::create(tmp)
        .map_err(|e| format!("create download temp {}: {e}", tmp.display()))?;
    let mut reader = resp.into_reader();
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut written = 0u64;

    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("read download stream: {e}"))?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > file.size {
            return Err(format!("{} is larger than the expected {} bytes; discarded", file.path, file.size));
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("write download temp: {e}"))?;
        tick(written)?;
    }
    out.flush().map_err(|e| format!("flush download: {e}"))?;
    let got = hex_lower(&hasher.finalize());
    if written != file.size || got != file.sha256 {
        return Err(format!(
            "checksum mismatch for {}: expected sha256 {} ({} bytes), got {} ({} bytes); file discarded",
            file.path, file.sha256, file.size, got, written
        ));
    }
    Ok(())
}

pub fn validate_model_download_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    #[cfg(test)]
    if trimmed.starts_with("http://127.0.0.1:") {
        return Ok(());
    }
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

fn resolve_redirect(from: &str, location: &str) -> Result<String, String> {
    if location.contains("://") {
        return Ok(location.to_string());
    }
    if !location.starts_with('/') || location.starts_with("//") {
        return Err(format!("unsupported redirect location: {location}"));
    }
    let scheme_end = from.find("://").map(|i| i + 3).unwrap_or(0);
    let origin_end = from[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(from.len());
    Ok(format!("{}{location}", &from[..origin_end]))
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn file_matches_pin(path: &Path, file: &PinnedFile) -> bool {
    use sha2::{Digest, Sha256};
    if std::fs::metadata(path).map(|m| m.len()).ok() != Some(file.size) {
        return false;
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut hasher = Sha256::new();
    if std::io::copy(&mut f, &mut hasher).is_err() {
        return false;
    }
    hex_lower(&hasher.finalize()) == file.sha256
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

/// Phonon's Rust wheel needs AVX2, FMA and F16C; on a CPU without them it would crash the voice process, so it is not offered.
fn phonon_supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") && std::arch::is_x86_feature_detected!("f16c")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        true
    }
}

/// Kokoro's English voices, all inside the voice file Ergon already downloads: first letter accent, second gender.
const KOKORO_VOICES: &str = "af_alloy af_aoede af_bella af_heart af_jessica af_kore af_nicole af_nova af_river af_sarah af_sky am_adam am_echo am_eric am_fenrir am_liam am_michael am_onyx am_puck am_santa bf_alice bf_emma bf_isabella bf_lily bm_daniel bm_fable bm_george bm_lewis";

fn voice_list(with_phonon: bool) -> Vec<Value> {
    let kokoro = KOKORO_VOICES.split(' ').map(|id| {
        let (accent, gender) = (if id.starts_with('b') { "UK" } else { "US" }, if id[1..].starts_with('f') { "female" } else { "male" });
        let name = id[3..].chars().next().map(|c| c.to_uppercase().collect::<String>() + &id[4..]).unwrap_or_default();
        json!({ "id": id, "label": format!("{name} ({accent}, {gender})"), "engine": "kokoro", "group": "Kokoro" })
    });
    let phonon = PHONON_VOICES.iter().filter(move |_| with_phonon).map(|(n, accent, gender)| {
        let (label, group) = if *accent == "characters" { (n.to_string(), "Characters") } else { (format!("{n} ({accent}, {gender})"), "Phonon") };
        json!({ "id": format!("phonon:{n}"), "label": label, "engine": "phonon", "group": group })
    });
    kokoro.chain(phonon).collect()
}

pub fn catalog_json(hw: &HardwareProfile) -> Value {
    let catalog = json!({
        "profiles": [
            {
                "id": PROFILE_STANDARD,
                "name": "Standard voice",
                "subtitle": "Natural voice, works on any computer",
                "size_mb": 1200,
                "recommended": hw.recommended_profile == PROFILE_STANDARD,
                "requires_gpu": false,
                "voices": voice_list(phonon_supported()),
            },
            {
                "id": PROFILE_STUDIO,
                "name": "Better voice",
                "subtitle": "Even more natural, needs a graphics card",
                "size_mb": 1950,
                "recommended": hw.recommended_profile == PROFILE_STUDIO,
                "requires_gpu": true,
                "gpu_supported": hw.cuda_available,
                "voices": [
                    { "id": "af_heart", "label": "Heart (Fast)", "engine": "kokoro" },
                    { "id": "Vivian", "label": "Vivian (Studio)", "engine": "qwen3_tts" },
                    { "id": "Ryan", "label": "Ryan (Studio)", "engine": "qwen3_tts" },
                    { "id": "Serena", "label": "Serena (Studio)", "engine": "qwen3_tts" },
                    { "id": "af_nova", "label": "Nova (Fast)", "engine": "kokoro" },
                    { "id": "am_michael", "label": "Michael (Fast)", "engine": "kokoro" }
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
    });
    catalog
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

fn phonon_present(voice_dir: &Path) -> bool {
    PHONON_FILES.iter().all(|f| voice_dir.join("models").join(f.path).exists())
}

fn is_bundle_complete(voice_dir: &Path, manifest: &Value) -> bool {
    let models = voice_dir.join("models");
    manifest["version"].as_u64().is_some()
        && venv_python_path(&voice_dir.join(".venv")).exists()
        && MODEL_FILES.iter().all(|f| models.join(f.path).exists())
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

fn uv_pinned_file() -> Result<PinnedFile, String> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    UV_FILES
        .iter()
        .find(|(o, a, _)| *o == os && *a == arch)
        .map(|(_, _, f)| *f)
        .ok_or_else(|| format!("unsupported platform for auto-uv install: {os}/{arch}"))
}

fn uv_is_pinned_version(uv: &Path) -> bool {
    let mut cmd = Command::new(uv);
    cmd.arg("--version").stdin(Stdio::null());
    apply_no_window(&mut cmd);
    cmd.output()
        .map(|o| {
            o.status.success()
                && String::from_utf8_lossy(&o.stdout).split_whitespace().nth(1) == Some(UV_VERSION)
        })
        .unwrap_or(false)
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
    // uv fails the first time on Windows ("Missing expected target directory") when its Python folder does not exist yet.
    let _ = std::fs::create_dir_all(cwd.join("python"));
    // uv keeps its Python inside the voice folder, so the whole folder can be copied to another computer.
    cmd.args(args)
        .current_dir(cwd)
        .env("UV_PYTHON_INSTALL_DIR", cwd.join("python"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::AtomicUsize;

    const GOOD: &[u8] = b"pinned voice model bytes";

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        hex_lower(&Sha256::digest(bytes))
    }

    /// Loopback stub: `/good` serves GOOD, `/bad` serves other bytes of the same length,
    /// `/hop` redirects to `/good`, `/evil` redirects off the allowlist.
    fn stub_server() -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                counter.fetch_add(1, Ordering::SeqCst);
                let mut s = stream;
                let mut line = String::new();
                let _ = BufReader::new(&s).read_line(&mut line);
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let bad = vec![b'x'; GOOD.len()];
                let (head, body): (String, &[u8]) = match path.as_str() {
                    "/good" => ("200 OK".into(), GOOD),
                    "/bad" => ("200 OK".into(), &bad),
                    "/hop" => ("302 Found\r\nLocation: /good".into(), b""),
                    _ => ("302 Found\r\nLocation: https://evil.example/model.onnx".into(), b""),
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(body);
            }
        });
        (base, hits)
    }

    fn pin(base: &str, path: &str) -> PinnedFile {
        PinnedFile {
            url: Box::leak(format!("{base}{path}").into_boxed_str()),
            sha256: Box::leak(sha256_hex(GOOD).into_boxed_str()),
            size: GOOD.len() as u64,
            path: "model.onnx",
            label: "test",
        }
    }

    fn manager(name: &str) -> (Arc<VoiceManager>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ergon-voice-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (VoiceManager::new(&dir), dir.join("models").join("model.onnx"))
    }

    #[cfg(unix)]
    #[test]
    fn a_voice_pack_copied_from_another_computer_gets_its_python_link_repaired() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ergon-voice-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let voice = dir.join("voice");
        std::fs::create_dir_all(voice.join("bin")).unwrap();
        std::fs::create_dir_all(voice.join("python")).unwrap();
        std::fs::create_dir_all(voice.join(".venv/bin")).unwrap();
        std::fs::write(voice.join("manifest.json"), r#"{"version":1}"#).unwrap();
        // A stand-in uv that records its arguments and, like the real one, relinks .venv/bin/python.
        let uv = voice.join("bin/uv");
        std::fs::write(&uv, "#!/bin/sh\necho \"$@\" > ../uv-called\nrm -f .venv/bin/python\nln -s /bin/sh .venv/bin/python\n").unwrap();
        std::fs::set_permissions(&uv, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::os::unix::fs::symlink("/nowhere/python3.12", voice.join(".venv/bin/python")).unwrap();
        repair_moved_pack(&voice);
        let called = std::fs::read_to_string(dir.join("uv-called")).unwrap();
        assert!(called.contains("--allow-existing") && called.contains("--offline") && called.contains("--no-python-downloads"), "{called}");
        assert!(venv_python_path(&voice.join(".venv")).exists());
    }

    #[test]
    fn voice_verified_download_writes_matching_bytes_via_redirect() {
        let (base, _) = stub_server();
        let (vm, dest) = manager("good");
        vm.download_verified(&pin(&base, "/hop"), &dest, 0, 10).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), GOOD);
    }

    #[test]
    fn voice_verified_download_rejects_wrong_bytes_and_leaves_no_file() {
        let (base, _) = stub_server();
        let (vm, dest) = manager("bad");
        let err = vm.download_verified(&pin(&base, "/bad"), &dest, 0, 10).unwrap_err();
        assert!(err.contains("checksum mismatch"), "{err}");
        assert!(!dest.exists());
        assert!(!dest.with_file_name("model.onnx.part").exists());
    }

    #[test]
    fn voice_verified_download_refuses_redirect_off_allowlist() {
        let (base, _) = stub_server();
        let (vm, dest) = manager("evil");
        let err = vm.download_verified(&pin(&base, "/evil"), &dest, 0, 10).unwrap_err();
        assert!(err.contains("disallowed voice model host: evil.example"), "{err}");
        assert!(!dest.exists());
    }

    #[test]
    fn voice_verified_download_replaces_tampered_file_and_reuses_good_one() {
        let (base, hits) = stub_server();
        let (vm, dest) = manager("existing");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, vec![b'x'; GOOD.len()]).unwrap();
        vm.download_verified(&pin(&base, "/good"), &dest, 0, 10).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), GOOD);
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        vm.download_verified(&pin(&base, "/good"), &dest, 0, 10).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1, "a matching file is not downloaded again");
    }

    #[test]
    fn voice_every_download_is_pinned_with_a_sha256() {
        let all = UV_FILES.iter().map(|(_, _, f)| f).chain(MODEL_FILES.iter()).chain(PHONON_FILES.iter());
        for f in all {
            assert!(validate_model_download_url(f.url).is_ok(), "{}", f.url);
            assert!(f.url.starts_with("https://"), "{}", f.url);
            assert!(!f.url.contains("latest") && !f.url.contains("/resolve/main/"), "{}", f.url);
            if f.url.starts_with("https://huggingface.co/") {
                let rev = f.url.split("/resolve/").nth(1).unwrap().split('/').next().unwrap();
                assert!(rev.len() == 40 && rev.chars().all(|c| c.is_ascii_hexdigit()), "{}", f.url);
            }
            assert!(
                f.sha256.len() == 64 && f.sha256.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
                "{}",
                f.url
            );
            assert!(f.size > 0, "{}", f.url);
        }
        assert!(UV_FILES.iter().all(|(_, _, f)| f.url.contains(&format!("/download/{UV_VERSION}/"))));
        for lock in [VOICE_REQUIREMENTS_LOCK, VOICE_STUDIO_REQUIREMENTS_LOCK] {
            for line in lock.lines().filter(|l| !l.starts_with(' ') && !l.starts_with('#') && !l.is_empty()) {
                assert!(line.contains("==") && line.ends_with('\\'), "unpinned or unhashed: {line}");
            }
        }
    }

    #[test]
    fn voice_every_listed_voice_has_its_file() {
        let voice_files = PHONON_FILES.iter().filter(|f| f.path.starts_with("phonon/voices/voices/")).count();
        assert_eq!(voice_files, PHONON_VOICES.len());
        assert!(PHONON_FILES.iter().any(|f| f.path == "phonon/model/model.q8.gguf"));
        assert!(PHONON_FILES.iter().any(|f| f.path == "phonon/voices/voices.jsonl"));
        let all = voice_list(true);
        assert_eq!(all.len(), KOKORO_VOICES.split(' ').count() + PHONON_VOICES.len());
        assert_eq!(all[0]["label"], "Alloy (US, female)");
        assert!(all.iter().any(|v| v["id"] == "bm_george" && v["label"] == "George (UK, male)"));
        assert!(all.iter().any(|v| v["id"] == "phonon:Captain Silas Blackwater" && v["group"] == "Characters"));
        assert_eq!(voice_list(false).len(), KOKORO_VOICES.split(' ').count());
        assert!(all.iter().all(|v| v["id"].as_str().unwrap().len() <= 48), "update_settings refuses longer voice ids");
        assert!(VOICE_REQUIREMENTS_LOCK.contains("\nptts==0.8.2 \\\n"));
    }

    #[test]
    fn voice_validate_url_refuses_raw_githubusercontent() {
        assert!(validate_model_download_url("https://raw.githubusercontent.com/a/b/main/x.onnx").is_err());
        assert!(validate_model_download_url("https://release-assets.githubusercontent.com/x").is_ok());
    }
}
