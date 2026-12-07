// Pure Web Audio 16kHz PCM16 capture + WAV encoder + sentence-pipelined audio playback with barge-in.

export function encodeMonoPcm16Wav(samples: Float32Array, sampleRate = 16000): Blob {
  const numSamples = samples.length;
  const buffer = new ArrayBuffer(44 + numSamples * 2);
  const view = new DataView(buffer);

  const writeStr = (off: number, s: string) => {
    for (let i = 0; i < s.length; i++) view.setUint8(off + i, s.charCodeAt(i));
  };

  writeStr(0, "RIFF");
  view.setUint32(4, 36 + numSamples * 2, true);
  writeStr(8, "WAVE");
  writeStr(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // Mono
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, numSamples * 2, true);

  let offset = 44;
  for (let i = 0; i < numSamples; i++) {
    const s = Math.max(-1, Math.min(1, samples[i]));
    view.setInt16(offset, s < 0 ? s * 0x8000 : s * 0x7fff, true);
    offset += 2;
  }
  return new Blob([buffer], { type: "audio/wav" });
}

// Fallback when the browser cannot open a 16 kHz audio context: averaging each span of input
// samples acts as a low-pass filter, so loud highs do not fold back into the voice as noise.
export function resampleTo16k(input: Float32Array, sourceRate: number): Float32Array {
  // The browser reuses the microphone buffer after each callback, so even at 16 kHz the samples must be copied.
  if (sourceRate === 16000 || input.length === 0) return input.slice();
  const ratio = sourceRate / 16000;
  const targetLen = Math.max(1, Math.floor(input.length / ratio));
  const out = new Float32Array(targetLen);
  for (let i = 0; i < targetLen; i++) {
    const a = Math.floor(i * ratio);
    const b = Math.min(input.length, Math.max(a + 1, Math.floor((i + 1) * ratio)));
    let sum = 0;
    for (let k = a; k < b; k++) sum += input[k];
    out[i] = sum / (b - a);
  }
  return out;
}

export function splitIntoSpeechChunks(text: string): string[] {
  const clean = text.replace(/\s+/g, " ").trim();
  if (!clean) return [];
  const rawSentences = clean.match(/[^.!?]+[.!?]+|[^.!?]+$/g) || [clean];
  const merged: string[] = [];
  for (const s of rawSentences) {
    const t = s.trim();
    if (!t) continue;
    if (merged.length > 0 && merged[merged.length - 1].length < 48 && merged[merged.length - 1].length + t.length < 220) {
      merged[merged.length - 1] = `${merged[merged.length - 1]} ${t}`;
    } else {
      merged.push(t);
    }
  }
  return merged;
}

export class LiveMicSession {
  private stream: MediaStream | null = null;
  private ctx: AudioContext | null = null;
  private processor: ScriptProcessorNode | null = null;
  private source: MediaStreamAudioSourceNode | null = null;
  private chunks: Float32Array[] = [];
  private muted = false;
  private pre: Float32Array[] = [];

  async start(onFrame: (pcm16k: Float32Array, rms: number) => void): Promise<void> {
    if (!navigator.mediaDevices?.getUserMedia) {
      throw new Error("Microphone capture is unavailable in this browser context");
    }
    this.stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        channelCount: 1,
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: true,
      },
    });
    const AudioCtx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    // Let the browser resample properly to 16 kHz when it can.
    try {
      this.ctx = new AudioCtx({ sampleRate: 16000 });
    } catch {
      this.ctx = new AudioCtx();
    }
    const srcRate = this.ctx.sampleRate;
    this.source = this.ctx.createMediaStreamSource(this.stream);
    this.processor = this.ctx.createScriptProcessor(2048, 1, 1);

    const silentGain = this.ctx.createGain();
    silentGain.gain.value = 0;

    this.processor.onaudioprocess = (ev) => {
      if (this.muted) {
        onFrame(new Float32Array(0), 0);
        return;
      }
      const raw = ev.inputBuffer.getChannelData(0);
      const resampled = resampleTo16k(raw, srcRate);
      let sumSq = 0;
      for (let i = 0; i < resampled.length; i++) sumSq += resampled[i] * resampled[i];
      const rms = Math.sqrt(sumSq / Math.max(1, resampled.length));
      onFrame(resampled, rms);
    };

    this.source.connect(this.processor);
    this.processor.connect(silentGain);
    silentGain.connect(this.ctx.destination);
  }

  setMuted(m: boolean) {
    this.muted = m;
  }

  /** Keeps the last ~0.6 s heard before speech is detected, so the first word is not cut off. */
  holdPreroll(pcm16k: Float32Array) {
    this.pre.push(pcm16k);
    if (this.pre.length > 5) this.pre.shift();
  }

  /** Starts a new utterance with the held lead-in. */
  startUtterance() {
    this.chunks = [...this.pre];
    this.pre = [];
  }

  appendChunk(pcm16k: Float32Array) {
    if (pcm16k.length > 0) this.chunks.push(pcm16k);
  }

  drainWav(): Blob | null {
    if (this.chunks.length === 0) return null;
    const total = this.chunks.reduce((acc, c) => acc + c.length, 0);
    const merged = new Float32Array(total);
    let off = 0;
    for (const c of this.chunks) {
      merged.set(c, off);
      off += c.length;
    }
    this.chunks = [];
    return encodeMonoPcm16Wav(merged, 16000);
  }

  peekRecentWav(maxSeconds = 8): Blob | null {
    if (this.chunks.length === 0) return null;
    const maxSamples = 16000 * maxSeconds;
    const total = this.chunks.reduce((acc, c) => acc + c.length, 0);
    const merged = new Float32Array(Math.min(total, maxSamples));
    let skip = Math.max(0, total - maxSamples);
    let off = 0;
    for (const c of this.chunks) {
      if (skip >= c.length) {
        skip -= c.length;
        continue;
      }
      const slice = skip > 0 ? c.subarray(skip) : c;
      skip = 0;
      merged.set(slice, off);
      off += slice.length;
    }
    return encodeMonoPcm16Wav(merged, 16000);
  }

  clearBuffer() {
    this.chunks = [];
  }

  stop() {
    try {
      this.processor?.disconnect();
      this.source?.disconnect();
      void this.ctx?.close();
      this.stream?.getTracks().forEach((t) => t.stop());
    } catch {
      // ignore cleanup failures
    }
    this.processor = null;
    this.source = null;
    this.ctx = null;
    this.stream = null;
    this.chunks = [];
  }
}

export class SpeechPlaybackQueue {
  private currentAudio: HTMLAudioElement | null = null;
  private currentUrl: string | null = null;
  private abortController: AbortController | null = null;
  private cancelled = false;

  cancel() {
    this.cancelled = true;
    this.abortController?.abort();
    this.abortController = null;
    if (this.currentAudio) {
      try {
        this.currentAudio.pause();
        this.currentAudio.currentTime = 0;
      } catch {
        // ignore
      }
      this.currentAudio = null;
    }
    if (this.currentUrl) {
      URL.revokeObjectURL(this.currentUrl);
      this.currentUrl = null;
    }
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      try {
        window.speechSynthesis.cancel();
      } catch {
        // ignore
      }
    }
  }

  async playSequential(
    chunks: string[],
    fetchWav: (chunk: string, signal: AbortSignal) => Promise<Blob | null>,
    onDone: () => void
  ) {
    this.cancel();
    this.cancelled = false;
    this.abortController = new AbortController();
    const signal = this.abortController.signal;

    try {
      // Prefetch next chunk in parallel with current audio playback for near-zero gap between sentences.
      let pendingPromise: Promise<Blob | null> | null =
        chunks.length > 0 ? fetchWav(chunks[0], signal) : null;

      for (let i = 0; i < chunks.length; i++) {
        if (this.cancelled || signal.aborted) break;
        const blob = pendingPromise ? await pendingPromise : null;
        pendingPromise =
          i + 1 < chunks.length && !this.cancelled && !signal.aborted
            ? fetchWav(chunks[i + 1], signal)
            : null;
        if (!blob || this.cancelled || signal.aborted) continue;

        await this.playOneBlob(blob, signal);
      }
    } finally {
      onDone();
    }
  }

  private playOneBlob(blob: Blob, signal: AbortSignal): Promise<void> {
    return new Promise((resolve) => {
      if (this.cancelled || signal.aborted) {
        resolve();
        return;
      }
      const url = URL.createObjectURL(blob);
      const audio = new Audio(url);
      this.currentUrl = url;
      this.currentAudio = audio;
      const finish = () => {
        if (this.currentUrl === url) {
          URL.revokeObjectURL(url);
          this.currentUrl = null;
          this.currentAudio = null;
        }
        resolve();
      };
      audio.onended = finish;
      audio.onerror = finish;
      void audio.play().catch(finish);
    });
  }
}
