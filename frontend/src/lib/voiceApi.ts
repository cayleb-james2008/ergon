export type VoiceProfileId = "standard" | "studio";

export type VoiceOption = {
  id: string;
  label: string;
  engine: "kokoro" | "phonon" | "qwen3_tts";
  group?: string;
};

export type VoiceProfileCatalogItem = {
  id: VoiceProfileId;
  name: string;
  subtitle: string;
  size_mb: number;
  recommended: boolean;
  requires_gpu: boolean;
  gpu_supported?: boolean;
  voices: VoiceOption[];
};

export type VoiceStatusPayload = {
  ok: boolean;
  /** False for an employee on a shared server: only an administrator installs or removes voice. */
  can_manage?: boolean;
  state: "not_installed" | "installing" | "starting" | "installed" | "ready" | "error";
  installed: boolean;
  sidecar_running: boolean;
  profile: VoiceProfileId;
  progress: {
    stage: string;
    detail: string;
    percent: number;
    bytes_downloaded: number;
    total_bytes: number;
    error: string | null;
  };
  hardware: {
    os: string;
    arch: string;
    cpu_cores: number;
    ram_gb: number;
    gpu_name: string | null;
    vram_mb: number | null;
    cuda_available: boolean;
    recommended_profile: VoiceProfileId;
  };
  catalog: {
    profiles: VoiceProfileCatalogItem[];
    components: Record<string, string>;
  };
  /** The Phonon voices are installed and this computer can run them. */
  phonon_ready?: boolean;
  settings: {
    voice: string;
    speed: number;
    mode: "hands_free" | "push_to_talk";
    barge_in: boolean;
  };
};

async function jsonReq<T>(url: string, init?: RequestInit): Promise<{ ok: true; data: T } | { ok: false; error: string }> {
  try {
    const res = await fetch(url, { credentials: "same-origin", ...init });
    const ct = res.headers.get("content-type") || "";
    if (!ct.toLowerCase().includes("application/json")) {
      return { ok: false, error: `Unexpected response type (${res.status})` };
    }
    const data = (await res.json().catch(() => null)) as (T & { error?: string }) | null;
    if (!data || typeof data !== "object") {
      return { ok: false, error: `Malformed JSON (${res.status})` };
    }
    if (!res.ok) {
      return { ok: false, error: data?.error || `HTTP ${res.status}` };
    }
    return { ok: true, data };
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err.message : "Network error" };
  }
}

export function getVoiceStatus() {
  return jsonReq<VoiceStatusPayload>("/api/voice/status");
}

export function startVoiceInstall(profile: VoiceProfileId) {
  return jsonReq<VoiceStatusPayload>("/api/voice/install", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ profile }),
  });
}

export function cancelVoiceInstall() {
  return jsonReq<VoiceStatusPayload>("/api/voice/install/cancel", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  });
}

export function uninstallVoiceModels() {
  return jsonReq<VoiceStatusPayload>("/api/voice/uninstall", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: "{}",
  });
}

export function updateVoiceSettings(patch: Partial<VoiceStatusPayload["settings"]>) {
  return jsonReq<{ ok: boolean; settings: VoiceStatusPayload["settings"] }>("/api/voice/settings", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(patch),
  });
}

export async function checkVoiceTurnComplete(wavBlob: Blob) {
  try {
    const res = await fetch("/api/voice/turn-check", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "audio/wav" },
      body: wavBlob,
    });
    const data = (await res.json().catch(() => ({}))) as {
      ok?: boolean;
      complete?: boolean;
      probability?: number;
      engine?: string;
    };
    return res.ok ? Boolean(data.complete) : true;
  } catch {
    return true;
  }
}

export async function transcribeVoiceWav(wavBlob: Blob) {
  return jsonReq<{ ok: boolean; text: string; speech?: boolean; latency_ms: number; model: string }>(
    "/api/voice/stt",
    {
      method: "POST",
      headers: { "Content-Type": "audio/wav" },
      body: wavBlob,
    }
  );
}

export async function synthesizeVoiceWav(
  text: string,
  voice: string,
  speed = 1.0,
  signal?: AbortSignal
): Promise<{ ok: true; blob: Blob; engine: string; latencyMs: number } | { ok: false; error: string }> {
  try {
    const res = await fetch("/api/voice/tts", {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ text, voice, speed }),
      signal,
    });
    if (!res.ok) {
      const errJson = (await res.json().catch(() => ({}))) as { error?: string };
      return { ok: false, error: errJson.error || `HTTP ${res.status}` };
    }
    const blob = await res.blob();
    return {
      ok: true,
      blob,
      engine: res.headers.get("X-Voice-Engine") || "kokoro-82m-v1.0",
      latencyMs: Number(res.headers.get("X-Voice-Latency-Ms") || "0"),
    };
  } catch (err) {
    return { ok: false, error: err instanceof Error ? err.message : "Audio cancelled" };
  }
}
