#!/usr/bin/env python3
"""
Ergon Frontier Local Voice Sidecar (v0.50)

Bound strictly to 127.0.0.1:<ephemeral> and authenticated via X-Voice-Token.
Provides:
  - GET  /health      : Readiness, active engines, latency metadata
  - POST /warmup      : Pre-loads Silero VAD, Parakeet TDT v3 (INT8), Smart Turn v3.2, Kokoro-82M (and optional Qwen3-TTS)
  - POST /turn-check  : Semantic end-of-turn prediction (Pipecat Smart Turn v3.2 ONNX, Whisper log-mel features)
  - POST /stt         : Local transcription (NVIDIA Parakeet TDT 0.6B v3 INT8 + Silero VAD)
  - POST /tts         : Local neural speech synthesis (Kokoro-82M v1.0, Phonon 31M for the "phonon:<Name>" voices, or optional Qwen3-TTS 0.6B CUDA)
  - POST /shutdown    : Clean shutdown
"""

from __future__ import annotations

import hmac
import io
import json
import math
import os
import signal
import sys
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

_DLL_DIR_HANDLES = []
if sys.platform == "win32" and hasattr(os, "add_dll_directory"):
    for _dll_dir in (
        Path(sys.prefix) / "Scripts",
        Path(sys.prefix),
        Path(sys.base_prefix),
    ):
        if _dll_dir.is_dir():
            try:
                _DLL_DIR_HANDLES.append(os.add_dll_directory(str(_dll_dir)))
            except OSError:
                pass

import numpy as np
import soundfile as sf

MAX_AUDIO_BYTES = 16 * 1024 * 1024
MAX_JSON_BYTES = 1024 * 1024


def _env_path(name: str, default: str = "") -> str:
    return os.environ.get(name, default).strip()


TOKEN = _env_path("ERGON_VOICE_TOKEN")
MODELS_DIR = _env_path("ERGON_VOICE_MODELS_DIR", os.path.join(os.getcwd(), "models"))
PROFILE = _env_path("ERGON_VOICE_PROFILE", "standard").lower()

_ENGINE_LOCK = threading.Lock()
_ENGINES = {
    "vad": None,
    "stt": None,
    "stt_plain": None,
    "smart_turn": None,
    "kokoro": None,
    "phonon": None,
    "qwen_tts": None,
    "qwen_error": None,
}
_MEL_FILTERS: np.ndarray | None = None
_HANN_WINDOW: np.ndarray | None = None


def _slaney_mel_filters(sr: int = 16000, n_fft: int = 400, n_mels: int = 80) -> np.ndarray:
    """Compute Slaney-normalized mel filterbank matching WhisperFeatureExtractor."""
    def hz_to_mel(hz: float) -> float:
        f_sp = 200.0 / 3.0
        min_log_hz = 1000.0
        min_log_mel = min_log_hz / f_sp
        logstep = math.log(6.4) / 27.0
        if hz >= min_log_hz:
            return min_log_mel + math.log(hz / min_log_hz) / logstep
        return hz / f_sp

    def mel_to_hz(mel: float) -> float:
        f_sp = 200.0 / 3.0
        min_log_hz = 1000.0
        min_log_mel = min_log_hz / f_sp
        logstep = math.log(6.4) / 27.0
        if mel >= min_log_mel:
            return min_log_hz * math.exp(logstep * (mel - min_log_mel))
        return f_sp * mel

    n_freqs = n_fft // 2 + 1
    fft_freqs = np.linspace(0.0, sr / 2.0, n_freqs, dtype=np.float64)
    mels = np.linspace(hz_to_mel(0.0), hz_to_mel(sr / 2.0), n_mels + 2, dtype=np.float64)
    filter_freqs = np.array([mel_to_hz(float(m)) for m in mels], dtype=np.float64)
    weights = np.zeros((n_mels, n_freqs), dtype=np.float64)

    for i in range(n_mels):
        low = filter_freqs[i]
        center = filter_freqs[i + 1]
        high = filter_freqs[i + 2]
        lower_slope = (fft_freqs - low) / max(center - low, 1e-12)
        upper_slope = (high - fft_freqs) / max(high - center, 1e-12)
        enorm = 2.0 / max(high - low, 1e-12)
        weights[i] = np.maximum(0.0, np.minimum(lower_slope, upper_slope)) * enorm

    return weights.astype(np.float32)


def _compute_whisper_log_mel(audio_16k: np.ndarray) -> np.ndarray:
    """Produce [1, 80, 800] log-mel tensor expected by Pipecat smart-turn-v3.2-cpu.onnx."""
    global _MEL_FILTERS, _HANN_WINDOW
    if _MEL_FILTERS is None:
        _MEL_FILTERS = _slaney_mel_filters(16000, 400, 80)
    if _HANN_WINDOW is None:
        _HANN_WINDOW = np.hanning(401)[:-1].astype(np.float32)

    target_samples = 16000 * 8
    wav = np.asarray(audio_16k, dtype=np.float32).reshape(-1)
    if wav.size > 0:
        peak = float(np.max(np.abs(wav)))
        if peak > 1.0:
            wav = wav / peak
    if wav.size > target_samples:
        wav = wav[-target_samples:]
    elif wav.size < target_samples:
        wav = np.pad(wav, (target_samples - wav.size, 0), mode="constant")

    n_fft = 400
    hop = 160
    padded = np.pad(wav, (n_fft // 2, n_fft // 2), mode="reflect")
    frames = np.lib.stride_tricks.sliding_window_view(padded, n_fft)[::hop]
    # Trim trailing frame so STFT has exactly 800 frames for 128000 samples.
    frames = frames[:800]
    spec = np.fft.rfft(frames * _HANN_WINDOW, n=n_fft, axis=1)
    magnitudes = (np.abs(spec) ** 2).astype(np.float32).T  # [201, 800]
    mel_spec = _MEL_FILTERS @ magnitudes
    log_spec = np.log10(np.maximum(mel_spec, 1e-10))
    log_spec = np.maximum(log_spec, float(np.max(log_spec)) - 8.0)
    log_spec = (log_spec + 4.0) / 4.0
    return log_spec[np.newaxis, :, :].astype(np.float32)


def _decode_wav_mono_16k(raw_bytes: bytes) -> tuple[np.ndarray, int]:
    audio, sr = sf.read(io.BytesIO(raw_bytes), dtype="float32", always_2d=True)
    mono = np.mean(audio, axis=1).astype(np.float32)
    if sr != 16000 and mono.size > 0:
        new_len = max(1, int(round(mono.size * 16000.0 / float(sr))))
        old_idx = np.linspace(0.0, 1.0, mono.size, dtype=np.float64)
        new_idx = np.linspace(0.0, 1.0, new_len, dtype=np.float64)
        mono = np.interp(new_idx, old_idx, mono).astype(np.float32)
        sr = 16000
    return mono, sr


def _encode_wav_pcm16(samples: np.ndarray, sr: int) -> bytes:
    buf = io.BytesIO()
    arr = np.asarray(samples, dtype=np.float32)
    if arr.size > 0:
        arr = np.clip(arr, -1.0, 1.0)
    sf.write(buf, arr, sr, format="WAV", subtype="PCM_16")
    return buf.getvalue()


def _ensure_vad():
    with _ENGINE_LOCK:
        if _ENGINES["vad"] is None:
            import onnx_asr
            _ENGINES["vad"] = onnx_asr.load_vad("silero", path=os.path.join(MODELS_DIR, "silero-vad"))
        return _ENGINES["vad"]


def _ensure_stt():
    with _ENGINE_LOCK:
        if _ENGINES["stt"] is None:
            import onnx_asr
            vad = onnx_asr.load_vad("silero", path=os.path.join(MODELS_DIR, "silero-vad")) if _ENGINES["vad"] is None else _ENGINES["vad"]
            _ENGINES["vad"] = vad
            base = onnx_asr.load_model(
                "nemo-conformer-tdt",
                path=os.path.join(MODELS_DIR, "parakeet-tdt-0.6b-v3-int8"),
                quantization="int8",
            )
            _ENGINES["stt_plain"] = base
            _ENGINES["stt"] = base.with_vad(vad)
        return _ENGINES["stt"]


def _ensure_smart_turn():
    with _ENGINE_LOCK:
        if _ENGINES["smart_turn"] is None:
            model_path = os.path.join(MODELS_DIR, "smart-turn-v3.2-cpu.onnx")
            if os.path.exists(model_path):
                import onnxruntime as ort
                so = ort.SessionOptions()
                so.execution_mode = ort.ExecutionMode.ORT_SEQUENTIAL
                so.inter_op_num_threads = 1
                so.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
                _ENGINES["smart_turn"] = ort.InferenceSession(
                    model_path, sess_options=so, providers=["CPUExecutionProvider"]
                )
        return _ENGINES["smart_turn"]


def _ensure_kokoro():
    with _ENGINE_LOCK:
        if _ENGINES["kokoro"] is None:
            from kokoro_onnx import Kokoro
            model_path = os.path.join(MODELS_DIR, "kokoro-v1.0.onnx")
            voices_path = os.path.join(MODELS_DIR, "voices-v1.0.bin")
            _ENGINES["kokoro"] = Kokoro(model_path, voices_path)
        return _ENGINES["kokoro"]


_PHONON_LOCK = threading.Lock()


def _ensure_phonon():
    with _ENGINE_LOCK:
        if _ENGINES["phonon"] is None:
            import ptts  # Rust wheel; the app only offers Phonon on CPUs that have the instructions it needs
            ptts.set_num_threads(min(4, os.cpu_count() or 4))  # its default is every core, which is 3x slower on a big PC
            base = os.path.join(MODELS_DIR, "phonon")
            _ENGINES["phonon"] = ptts.TTS(model=os.path.join(base, "model"), lang="en", quant="q8", voice_catalog=os.path.join(base, "voices"))
        return _ENGINES["phonon"]


def _ensure_qwen_tts():
    if PROFILE != "studio":
        return None
    with _ENGINE_LOCK:
        if _ENGINES["qwen_tts"] is not None:
            return _ENGINES["qwen_tts"]
        if _ENGINES["qwen_error"] is not None:
            return None
        try:
            import torch
            if not torch.cuda.is_available():
                _ENGINES["qwen_error"] = "CUDA GPU not available"
                return None
            from qwen_tts import Qwen3TTSModel
            _ENGINES["qwen_tts"] = Qwen3TTSModel.from_pretrained(
                "Qwen/Qwen3-TTS-12Hz-0.6B-CustomVoice",
                device_map="cuda:0",
                dtype=torch.bfloat16,
            )
            return _ENGINES["qwen_tts"]
        except Exception as exc:
            _ENGINES["qwen_error"] = str(exc)
            return None


def _run_stt(wav_bytes: bytes) -> dict:
    t0 = time.perf_counter()
    audio, sr = _decode_wav_mono_16k(wav_bytes)
    duration_ms = int(round(audio.size * 1000.0 / max(sr, 1)))
    if audio.size < 1600:
        return {"ok": True, "text": "", "speech": False, "latency_ms": 0, "duration_ms": duration_ms, "model": "nemo-parakeet-tdt-0.6b-v3"}

    # Peak RMS quick check to skip dead silence cleanly.
    rms = float(np.sqrt(np.mean(audio * audio)))
    if rms < 1e-4:
        return {"ok": True, "text": "", "speech": False, "latency_ms": int((time.perf_counter() - t0) * 1000), "duration_ms": duration_ms, "model": "nemo-parakeet-tdt-0.6b-v3"}

    stt = _ensure_stt()
    # The browser already cut this clip at the end of a sentence. Silero VAD on top of that can throw a short or quiet
    # clip away entirely (an empty transcript), so only long recordings go through it.
    if duration_ms <= 25000:
        stt = _ENGINES["stt_plain"]
        # Quiet microphones: bring the loudest sample up to a normal level, and give the first word some lead-in.
        peak = float(np.max(np.abs(audio)))
        if 0 < peak < 0.25:
            audio = audio * min(0.6 / peak, 20.0)
        audio = np.concatenate([np.zeros(sr // 5, np.float32), audio.astype(np.float32), np.zeros(sr // 5, np.float32)])
    # A fan, a cough or a bumped desk is not something said: ask the speech detector, so nothing is made of noise.
    clip = audio.astype(np.float32)[None, :]
    if not any(True for _ in next(iter(_ENGINES["vad"].segment_batch(clip, np.array([clip.shape[1]]), sr)))):
        return {"ok": True, "text": "", "speech": False, "latency_ms": int((time.perf_counter() - t0) * 1000), "duration_ms": duration_ms, "model": "nemo-parakeet-tdt-0.6b-v3"}
    tmp_path = None
    try:
        with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as tf:
            tmp_path = tf.name
        sf.write(tmp_path, audio, sr, format="WAV", subtype="PCM_16")
        raw = stt.recognize(tmp_path)
        if isinstance(raw, str):
            text = raw.strip()
        elif isinstance(raw, dict):
            text = str(raw.get("text", "")).strip()
        else:
            parts = []
            for seg in raw:
                if isinstance(seg, str):
                    parts.append(seg.strip())
                elif isinstance(seg, dict):
                    parts.append(str(seg.get("text", "")).strip())
                else:
                    parts.append(str(getattr(seg, "text", "")).strip())
            text = " ".join(p for p in parts if p).strip()
    finally:
        if tmp_path and os.path.exists(tmp_path):
            try:
                os.unlink(tmp_path)
            except OSError:
                pass

    return {
        "ok": True,
        "text": text,
        "speech": True,
        "latency_ms": int((time.perf_counter() - t0) * 1000),
        "duration_ms": duration_ms,
        "peak": round(float(np.max(np.abs(audio))), 3),
        "model": "nemo-parakeet-tdt-0.6b-v3",
    }


def _run_turn_check(wav_bytes: bytes) -> dict:
    t0 = time.perf_counter()
    audio, _ = _decode_wav_mono_16k(wav_bytes)
    session = _ensure_smart_turn()
    if session is not None:
        features = _compute_whisper_log_mel(audio)
        input_name = session.get_inputs()[0].name
        outputs = session.run(None, {input_name: features})
        raw = np.asarray(outputs[0]).reshape(-1)
        val = float(raw[-1]) if raw.size > 0 else 1.0
        # Handle either raw logit or probability cleanly.
        if val < 0.0 or val > 1.0:
            prob = 1.0 / (1.0 + math.exp(-max(-30.0, min(30.0, val))))
        else:
            prob = val
        return {
            "ok": True,
            "complete": prob >= 0.5,
            "probability": round(prob, 4),
            "latency_ms": int((time.perf_counter() - t0) * 1000),
            "engine": "smart-turn-v3.2",
        }

    # Fallback: trailing 350ms silence RMS check if smart-turn ONNX absent.
    tail = audio[-int(16000 * 0.35):] if audio.size > 1600 else audio
    tail_rms = float(np.sqrt(np.mean(tail * tail))) if tail.size > 0 else 0.0
    complete = tail_rms < 0.012
    return {
        "ok": True,
        "complete": complete,
        "probability": 0.9 if complete else 0.25,
        "latency_ms": int((time.perf_counter() - t0) * 1000),
        "engine": "rms-fallback",
    }


def _run_tts(text: str, voice: str, speed: float, engine: str | None, instruct: str | None) -> tuple[bytes, str, int]:
    t0 = time.perf_counter()
    clean_text = text.strip()
    if not clean_text:
        raise ValueError("text is empty")

    requested_engine = (engine or "").strip().lower()
    studio_speakers = {"vivian", "ryan", "serena", "dylan", "aiden", "ono_anna", "sohee"}
    use_qwen = requested_engine == "qwen3_tts" or (PROFILE == "studio" and voice.lower() in studio_speakers)

    if use_qwen:
        qwen = _ensure_qwen_tts()
        if qwen is not None:
            speaker_map = {
                "vivian": "Vivian",
                "ryan": "Ryan",
                "serena": "Serena",
                "dylan": "Dylan",
                "aiden": "Aiden",
            }
            speaker = speaker_map.get(voice.lower(), "Vivian")
            wavs, sr = qwen.generate_custom_voice(
                text=clean_text,
                language="English",
                speaker=speaker,
                instruct=instruct or "Speak naturally, clearly, and calmly like a helpful colleague.",
            )
            audio_bytes = _encode_wav_pcm16(wavs[0], int(sr))
            return audio_bytes, "qwen3-tts-0.6b", int((time.perf_counter() - t0) * 1000)

    name = voice.strip().removeprefix("phonon:")
    if voice.startswith("phonon:") and os.environ.get("ERGON_VOICE_PHONON") == "1":
        try:
            tts = _ensure_phonon()
            with _PHONON_LOCK:
                samples = tts.synth(clean_text, voice=name)
            return _encode_wav_pcm16(samples, int(tts.sample_rate)), "phonon-31m", int((time.perf_counter() - t0) * 1000)
        except Exception as exc:
            print(f"phonon failed, speaking with Kokoro instead: {exc}", file=sys.stderr, flush=True)
        voice = "af_heart"

    kokoro = _ensure_kokoro()
    safe_voice = voice.strip() or "af_heart"
    clamped_speed = max(0.75, min(1.35, float(speed or 1.0)))
    try:
        samples, sr = kokoro.create(clean_text, voice=safe_voice, speed=clamped_speed, lang="en-gb" if safe_voice.startswith("b") else "en-us")
    except Exception:
        samples, sr = kokoro.create(clean_text, voice="af_heart", speed=clamped_speed, lang="en-us")
    audio_bytes = _encode_wav_pcm16(samples, int(sr))
    return audio_bytes, "kokoro-82m-v1.0", int((time.perf_counter() - t0) * 1000)


class VoiceHandler(BaseHTTPRequestHandler):
    server_version = "ErgonVoiceSidecar/0.50"

    def log_message(self, format: str, *args) -> None:
        return

    def _authorized(self) -> bool:
        if not TOKEN:
            return False
        presented = self.headers.get("X-Voice-Token", "")
        return hmac.compare_digest(presented.encode("utf-8"), TOKEN.encode("utf-8"))

    def _send_json(self, code: int, payload: dict) -> None:
        raw = json.dumps(payload).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def _read_body(self, limit: int) -> bytes | None:
        try:
            length = int(self.headers.get("Content-Length", "0"))
        except ValueError:
            self._send_json(400, {"error": "invalid Content-Length"})
            return None
        if length < 0 or length > limit:
            self._send_json(413, {"error": f"payload exceeds {limit} byte limit"})
            return None
        return self.rfile.read(length) if length > 0 else b""

    def do_GET(self) -> None:
        if not self._authorized():
            self._send_json(401, {"error": "unauthorized"})
            return
        if self.path == "/health":
            self._send_json(
                200,
                {
                    "ok": True,
                    "profile": PROFILE,
                    "engines": {
                        "stt": "nemo-parakeet-tdt-0.6b-v3-int8",
                        "vad": "silero-vad-v5",
                        "turn_detection": "smart-turn-v3.2" if os.path.exists(os.path.join(MODELS_DIR, "smart-turn-v3.2-cpu.onnx")) else "rms-fallback",
                        "tts_standard": "kokoro-82m-v1.0",
                        "tts_studio_loaded": _ENGINES["qwen_tts"] is not None,
                    },
                },
            )
            return
        self._send_json(404, {"error": "not found"})

    def do_POST(self) -> None:
        if not self._authorized():
            self._send_json(401, {"error": "unauthorized"})
            return

        if self.path == "/warmup":
            t0 = time.perf_counter()
            try:
                _ensure_smart_turn()
                _ensure_stt()
                _ensure_kokoro()
                if PROFILE == "studio":
                    _ensure_qwen_tts()
                self._send_json(
                    200,
                    {
                        "ok": True,
                        "latency_ms": int((time.perf_counter() - t0) * 1000),
                        "qwen_error": _ENGINES["qwen_error"],
                    },
                )
            except Exception as exc:
                self._send_json(500, {"error": str(exc)})
            return

        if self.path == "/turn-check":
            body = self._read_body(MAX_AUDIO_BYTES)
            if body is None:
                return
            try:
                self._send_json(200, _run_turn_check(body))
            except Exception as exc:
                self._send_json(500, {"error": str(exc)})
            return

        if self.path == "/stt":
            body = self._read_body(MAX_AUDIO_BYTES)
            if body is None:
                return
            try:
                self._send_json(200, _run_stt(body))
            except Exception as exc:
                self._send_json(500, {"error": str(exc)})
            return

        if self.path == "/tts":
            body = self._read_body(MAX_JSON_BYTES)
            if body is None:
                return
            try:
                payload = json.loads(body.decode("utf-8") or "{}")
                wav_bytes, used_engine, latency_ms = _run_tts(
                    str(payload.get("text", "")),
                    str(payload.get("voice", "af_heart")),
                    float(payload.get("speed", 1.0)),
                    payload.get("engine"),
                    payload.get("instruct"),
                )
                self.send_response(200)
                self.send_header("Content-Type", "audio/wav")
                self.send_header("Content-Length", str(len(wav_bytes)))
                self.send_header("X-Voice-Engine", used_engine)
                self.send_header("X-Voice-Latency-Ms", str(latency_ms))
                self.end_headers()
                self.wfile.write(wav_bytes)
            except ValueError as exc:
                self._send_json(400, {"error": str(exc)})
            except Exception as exc:
                self._send_json(500, {"error": str(exc)})
            return

        if self.path == "/shutdown":
            self._send_json(200, {"ok": True})
            threading.Thread(target=self.server.shutdown, daemon=True).start()
            return

        self._send_json(404, {"error": "not found"})


def main() -> None:
    if not TOKEN:
        print("ERGON_VOICE_TOKEN is required", file=sys.stderr, flush=True)
        sys.exit(2)

    os.makedirs(MODELS_DIR, exist_ok=True)
    server = ThreadingHTTPServer(("127.0.0.1", 0), VoiceHandler)
    port = server.server_address[1]
    print(f"READY_PORT={port}", flush=True)

    def _stop_handler(_signum, _frame):
        threading.Thread(target=server.shutdown, daemon=True).start()

    for sig in (signal.SIGINT, signal.SIGTERM):
        try:
            signal.signal(sig, _stop_handler)
        except Exception:
            pass

    try:
        server.serve_forever(poll_interval=0.25)
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
