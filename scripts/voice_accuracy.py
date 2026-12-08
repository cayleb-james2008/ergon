#!/usr/bin/env python3
"""Compare the old and new browser-capture paths on spoken estimator-style questions.

Needs: pip install sherpa-onnx scipy numpy, plus the Parakeet TDT v3 int8 model and a Piper voice
(github.com/k2-fsa/sherpa-onnx releases: asr-models, tts-models). Usage:
  voice_accuracy.py <parakeet_dir> <piper_dir>
The speaker is synthetic, so this checks the capture path, not a real person's accent.
"""
import sys, re, glob
import numpy as np, sherpa_onnx
from scipy.signal import resample_poly

QUESTIONS = [
    "What kind of jobs are on hold?",
    "Which jobs are running on line C today?",
    "Is line M down for maintenance this week?",
    "Show me the estimate for Henderson Builders.",
    "What is waiting on a manufacturer change for the Okafor kitchen?",
    "How many cabinets ship from line A to line S on Friday?",
    "Draft a reply to Lindqvist Construction about their change request.",
    "Which estimates are still waiting on a price from the manufacturer?",
    "Put the Delgado job on hold until the countertop arrives.",
    "What is on line K right now?",
    "Send me a summary of today's jobs and what needs my yes.",
    "Did the Patel remodel order go out yet?",
]

def norm(t): return re.sub(r"[^a-z0-9 ]", "", t.lower().replace("-", " ")).split()
def wer(ref, hyp):
    r, h = norm(ref), norm(hyp)
    d = np.zeros((len(r) + 1, len(h) + 1), int); d[:, 0] = range(len(r) + 1); d[0, :] = range(len(h) + 1)
    for i in range(1, len(r) + 1):
        for j in range(1, len(h) + 1):
            d[i, j] = min(d[i-1, j] + 1, d[i, j-1] + 1, d[i-1, j-1] + (r[i-1] != h[j-1]))
    return d[-1, -1], len(r)

def old_resample(x, sr):  # the previous in-browser linear interpolation, no low-pass
    n = round(len(x) * 16000 / sr); ratio = sr / 16000
    idx = np.arange(n) * ratio; i0 = np.floor(idx).astype(int); i1 = np.minimum(len(x) - 1, i0 + 1)
    f = idx - i0; return (x[i0] * (1 - f) + x[i1] * f).astype(np.float32)

def frames(x, n=2048): return [x[i:i+n] for i in range(0, len(x) - n + 1, n)]
def rms(f): return float(np.sqrt(np.mean(f * f))) if len(f) else 0.0

def capture(x16, preroll):
    """Mimic the call loop: speech starts at the first frame over 0.016 RMS, ends after ~0.5 s quiet."""
    out, held, on, quiet = [], [], False, 0
    for f in frames(x16):
        if rms(f) > 0.016:
            if not on:
                on = True; out = list(held) if preroll else []
            out.append(f); quiet = 0
        else:
            if on:
                out.append(f); quiet += 1
                if quiet >= 4: break
            else:
                held.append(f); held = held[-5:]
    return np.concatenate(out) if out else np.zeros(1600, np.float32)

def main(pk, pp):
    rec = sherpa_onnx.OfflineRecognizer.from_transducer(
        encoder=f"{pk}/encoder.int8.onnx", decoder=f"{pk}/decoder.int8.onnx", joiner=f"{pk}/joiner.int8.onnx",
        tokens=f"{pk}/tokens.txt", model_type="nemo_transducer", num_threads=4)
    tts = sherpa_onnx.OfflineTts(sherpa_onnx.OfflineTtsConfig(model=sherpa_onnx.OfflineTtsModelConfig(
        vits=sherpa_onnx.OfflineTtsVitsModelConfig(model=glob.glob(f"{pp}/*.onnx")[0], tokens=f"{pp}/tokens.txt", data_dir=f"{pp}/espeak-ng-data"))))
    rng = np.random.default_rng(7)
    tot = {"old": [0, 0], "new": [0, 0], "clean": [0, 0]}
    for q in QUESTIONS:
        a = tts.generate(q, sid=0, speed=1.0); s = np.array(a.samples, np.float32); sr = a.sample_rate
        s = s / (np.abs(s).max() + 1e-9) * 0.12                      # a quiet talker
        mic = resample_poly(s, 48000, sr)                             # the microphone at 48 kHz
        mic = np.concatenate([np.zeros(int(0.4 * 48000)), mic, np.zeros(int(0.8 * 48000))])
        mic = mic + rng.normal(0, 0.004, mic.shape)                   # room noise
        mic = mic.astype(np.float32)
        paths = {"old": capture(old_resample(mic, 48000), False),
                 "new": capture(resample_poly(mic, 1, 3).astype(np.float32), True),
                 "clean": resample_poly(s, 16000, sr).astype(np.float32)}
        row = []
        for k, x in paths.items():
            st = rec.create_stream(); st.accept_waveform(16000, x); rec.decode_stream(st)
            e, n = wer(q, st.result.text); tot[k][0] += e; tot[k][1] += n; row.append(f"{k}: {st.result.text!r}")
        print(f"Q: {q}\n   " + "\n   ".join(row))
    print()
    for k, (e, n) in tot.items(): print(f"{k:5s} word errors {e}/{n}  = {100*e/n:.1f}%")

if __name__ == "__main__": main(sys.argv[1], sys.argv[2])
