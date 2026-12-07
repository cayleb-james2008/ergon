import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  Download,
  Mic,
  MicOff,
  Phone,
  PhoneOff,
  Send,
  Volume2,
  X,
} from "lucide-react";
import { Drawer, VaulBottomDrawer } from "@/chrome/FocusSheet";
import { AnimatedBackground } from "@/components/ui/animated-background";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { PhasePill } from "@/parts";
import { sendVoiceTurn } from "@/lib/api";
import { scrubUserText } from "@/lib/v050";
import {
  cancelVoiceInstall,
  checkVoiceTurnComplete,
  getVoiceStatus,
  startVoiceInstall,
  synthesizeVoiceWav,
  transcribeVoiceWav,
  updateVoiceSettings,
  type VoiceProfileId,
  type VoiceStatusPayload,
} from "@/lib/voiceApi";
import {
  LiveMicSession,
  SpeechPlaybackQueue,
  splitIntoSpeechChunks,
} from "@/lib/audioCapture";
import { cn } from "@/lib/utils";

type CallPhase = "idle" | "listening" | "checking" | "thinking" | "speaking" | "muted";

const DEFAULT_VOICES = [
  { id: "af_heart", label: "Heart (Natural US)", engine: "kokoro" as const },
  { id: "af_bella", label: "Bella (Warm US)", engine: "kokoro" as const },
  { id: "af_nova", label: "Nova (Clear US)", engine: "kokoro" as const },
  { id: "am_michael", label: "Michael (Calm US)", engine: "kokoro" as const },
  { id: "am_fenrir", label: "Fenrir (Deep US)", engine: "kokoro" as const },
  { id: "bf_emma", label: "Emma (UK)", engine: "kokoro" as const },
  { id: "bm_george", label: "George (UK)", engine: "kokoro" as const },
];

// Only a real "no" from the person (or the system) gets the denied wording.
function micErrorMessage(err: unknown): string {
  const name = err instanceof DOMException ? err.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") {
    return "Ergon can't hear you because microphone access is off. Allow the microphone for Ergon in your browser or Windows privacy settings, then start the call again.";
  }
  if (name === "NotFoundError") return "No microphone found. Plug one in and start the call again.";
  return err instanceof Error ? err.message : "Could not open the microphone.";
}

export function VoiceDrawer({
  threadId,
  agentName = "Ergon",
  onTranscriptSent,
}: {
  threadId: string;
  agentName?: string;
  onTranscriptSent?: (userText: string, agentReply: string) => void;
}) {
  const displayName = agentName.trim() || "Ergon";
  const [open, setOpen] = useState(false);
  const [status, setStatus] = useState<VoiceStatusPayload | null>(null);
  const [selectedProfile, setSelectedProfile] = useState<VoiceProfileId>("standard");
  const [useBrowserFallback, setUseBrowserFallback] = useState(false);

  const [transcript, setTranscript] = useState("");
  const [reply, setReply] = useState("");
  const [lastEngine, setLastEngine] = useState<string>("");
  const [errorMsg, setErrorMsg] = useState<string>("");
  const [sending, setSending] = useState(false);

  // Live call state
  const [callActive, setCallActive] = useState(false);
  const [callPhase, setCallPhase] = useState<CallPhase>("idle");
  const [muted, setMuted] = useState(false);
  const [holdTalking, setHoldTalking] = useState(false);
  const [selectedVoice, setSelectedVoice] = useState("af_heart");
  const [callMode, setCallMode] = useState<"hands_free" | "push_to_talk">("hands_free");

  // Browser speech fallback state
  const [browserListening, setBrowserListening] = useState(false);

  const micRef = useRef<LiveMicSession | null>(null);
  const playbackRef = useRef<SpeechPlaybackQueue>(new SpeechPlaybackQueue());
  const speechActiveRef = useRef(false);
  const lastVoiceMsRef = useRef(0);
  const speechStartMsRef = useRef(0);
  const flushingRef = useRef(false);
  const bargeCooldownRef = useRef(0);

  const callModeRef = useRef(callMode);
  callModeRef.current = callMode;
  const callPhaseRef = useRef(callPhase);
  callPhaseRef.current = callPhase;
  const selectedVoiceRef = useRef(selectedVoice);
  selectedVoiceRef.current = selectedVoice;
  const speedRef = useRef(status?.settings?.speed ?? 1.0);
  speedRef.current = status?.settings?.speed ?? 1.0;

  const refreshStatus = useCallback(async () => {
    const res = await getVoiceStatus();
    if (res.ok && res.data?.ok) {
      setStatus(res.data);
      const nextProf = res.data.profile || res.data.hardware?.recommended_profile;
      if (nextProf === "standard" || nextProf === "studio") {
        setSelectedProfile(nextProf);
      }
      if (typeof res.data.settings?.voice === "string") setSelectedVoice(res.data.settings.voice);
      if (res.data.settings?.mode === "hands_free" || res.data.settings?.mode === "push_to_talk") {
        setCallMode(res.data.settings.mode);
      }
    }
  }, []);

  useEffect(() => {
    if (!open) return;
    void refreshStatus();
  }, [open, refreshStatus]);

  // Poll install / warmup progress while active.
  useEffect(() => {
    if (!open) return;
    const state = status?.state;
    if (state !== "installing" && state !== "starting") return;
    const timer = window.setInterval(() => {
      void refreshStatus();
    }, 800);
    return () => window.clearInterval(timer);
  }, [open, status?.state, refreshStatus]);

  const endCall = useCallback(() => {
    micRef.current?.stop();
    micRef.current = null;
    playbackRef.current.cancel();
    speechActiveRef.current = false;
    flushingRef.current = false;
    setCallActive(false);
    setMuted(false);
    setHoldTalking(false);
    setCallPhase("idle");
  }, []);

  // Stop active audio capture when drawer closes.
  useEffect(() => {
    if (!open && callActive) {
      endCall();
    }
  }, [open, callActive, endCall]);

  const speakResponseText = useCallback(
    async (spokenText: string) => {
      if (!spokenText.trim()) {
        setCallPhase(muted ? "muted" : "listening");
        return;
      }
      const chunks = splitIntoSpeechChunks(spokenText);
      if (chunks.length === 0) {
        setCallPhase(muted ? "muted" : "listening");
        return;
      }

      setCallPhase("speaking");
      await playbackRef.current.playSequential(
        chunks,
        async (chunk, signal) => {
          const r = await synthesizeVoiceWav(
            chunk,
            selectedVoiceRef.current,
            speedRef.current,
            signal
          );
          if (!r.ok) return null;
          setLastEngine(r.engine);
          return r.blob;
        },
        () => {
          setCallPhase((cur) => (cur === "idle" ? "idle" : muted ? "muted" : "listening"));
        }
      );
    },
    [muted]
  );

  const flushUserTurn = useCallback(async () => {
    if (flushingRef.current || !micRef.current) return;
    const wav = micRef.current.drainWav();
    if (!wav) return;

    flushingRef.current = true;
    speechActiveRef.current = false;
    setErrorMsg("");
    setCallPhase("thinking");

    try {
      const sttRes = await transcribeVoiceWav(wav);
      if (!sttRes.ok) {
        setErrorMsg(sttRes.error);
        setCallPhase(muted ? "muted" : "listening");
        return;
      }
      const clean = sttRes.data.text.trim();
      if (!clean) {
        setCallPhase(muted ? "muted" : "listening");
        return;
      }
      setTranscript(clean);

      const turnRes = await sendVoiceTurn({ transcript: clean, thread_id: threadId });
      if (!turnRes.ok) {
        setErrorMsg(turnRes.error || "Agent turn failed");
        setCallPhase(muted ? "muted" : "listening");
        return;
      }
      const spoken = scrubUserText(turnRes.data.spoken_text || turnRes.data.reply_text || "");
      setReply(spoken);
      onTranscriptSent?.(clean, spoken);
      await speakResponseText(spoken);
    } finally {
      flushingRef.current = false;
    }
  }, [muted, onTranscriptSent, speakResponseText, threadId]);

  const startLiveCall = useCallback(async () => {
    setErrorMsg("");
    const session = new LiveMicSession();
    try {
      await session.start((pcm16k, rms) => {
        if (callModeRef.current === "push_to_talk") {
          session.appendChunk(pcm16k);
          return;
        }
        const now = performance.now();
        // Barge-in if user speaks loudly while Ergon is speaking.
        if (callPhaseRef.current === "speaking" && rms > 0.032 && now - bargeCooldownRef.current > 400) {
          bargeCooldownRef.current = now;
          playbackRef.current.cancel();
          setCallPhase("listening");
        }
        if (flushingRef.current || callPhaseRef.current === "thinking") return;

        if (rms > 0.016) {
          if (!speechActiveRef.current) {
            speechActiveRef.current = true;
            speechStartMsRef.current = now;
          }
          lastVoiceMsRef.current = now;
          session.appendChunk(pcm16k);
        } else if (speechActiveRef.current) {
          session.appendChunk(pcm16k);
          const silenceMs = now - lastVoiceMsRef.current;
          const totalMs = now - speechStartMsRef.current;
          if (silenceMs > 520 && totalMs > 320 && !flushingRef.current) {
            flushingRef.current = true;
            setCallPhase("checking");
            const probeWav = session.peekRecentWav(8);
            void (async () => {
              const complete = probeWav ? await checkVoiceTurnComplete(probeWav) : true;
              flushingRef.current = false;
              if (complete || silenceMs > 1600) {
                void flushUserTurn();
              } else {
                setCallPhase("listening");
              }
            })();
          }
        }
      });
      micRef.current = session;
      setCallActive(true);
      setMuted(false);
      setCallPhase("listening");
    } catch (err) {
      session.stop();
      setErrorMsg(micErrorMessage(err));
    }
  }, [flushUserTurn]);

  const toggleMute = () => {
    const next = !muted;
    setMuted(next);
    micRef.current?.setMuted(next);
    setCallPhase(next ? "muted" : "listening");
  };

  const interruptPlayback = () => {
    playbackRef.current.cancel();
    setCallPhase(muted ? "muted" : "listening");
  };

  const handleInstallClick = async () => {
    setErrorMsg("");
    const res = await startVoiceInstall(selectedProfile);
    if (res.ok) {
      setStatus(res.data);
    } else {
      setErrorMsg(res.error);
    }
  };

  const handleCancelInstall = async () => {
    const res = await cancelVoiceInstall();
    if (res.ok) setStatus(res.data);
  };

  const startBrowserSpeechCapture = () => {
    const Win = window as unknown as {
      SpeechRecognition?: new () => {
        lang: string;
        onresult: (e: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void;
        onend: () => void;
        start: () => void;
      };
      webkitSpeechRecognition?: new () => {
        lang: string;
        onresult: (e: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void;
        onend: () => void;
        start: () => void;
      };
    };
    const SpeechRec = Win.SpeechRecognition || Win.webkitSpeechRecognition;
    if (!SpeechRec) {
      setErrorMsg("Browser speech recognition is unavailable — install Local Voice Chat instead.");
      return;
    }
    const rec = new SpeechRec();
    rec.lang = "en-US";
    setBrowserListening(true);
    rec.onresult = (e) => {
      const text = e.results?.[0]?.[0]?.transcript || "";
      if (text) setTranscript((prev) => (prev ? `${prev} ${text}` : text));
    };
    rec.onend = () => setBrowserListening(false);
    rec.start();
  };

  const handleManualSend = async () => {
    const clean = transcript.trim();
    if (!clean) return;
    setSending(true);
    setErrorMsg("");
    const r = await sendVoiceTurn({ transcript: clean, thread_id: threadId });
    setSending(false);
    if (r.ok) {
      const spoken = scrubUserText(r.data.spoken_text || r.data.reply_text || "");
      setReply(spoken);
      onTranscriptSent?.(clean, spoken);
      setTranscript("");
      if (spoken) {
        if (isInstalledReady) {
          await speakResponseText(spoken);
        } else if (typeof window !== "undefined" && "speechSynthesis" in window) {
          try {
            window.speechSynthesis.speak(new SpeechSynthesisUtterance(spoken));
          } catch {
            // ignore
          }
        }
      }
    } else {
      setErrorMsg(r.error || "Voice turn failed");
    }
  };

  const profiles = Array.isArray(status?.catalog?.profiles) ? status.catalog.profiles : [];
  const activeProfileObj = useMemo(
    () => profiles.find((p) => p.id === (status?.profile || selectedProfile)) || profiles[0],
    [profiles, selectedProfile, status?.profile]
  );
  const voiceChoices = activeProfileObj?.voices?.length ? activeProfileObj.voices : DEFAULT_VOICES;
  const installState = status?.state || "not_installed";
  const isInstalledReady =
    installState === "ready" || installState === "installed" || Boolean(status?.installed);

  const hardwareCpuCores = status?.hardware?.cpu_cores;
  const hardwareRamGb = status?.hardware?.ram_gb;
  const progressPercent = status?.progress?.percent ?? 10;
  const progressStage = status?.progress?.stage || "Installing local voice stack";
  const progressDetail = status?.progress?.detail || "Configuring isolated runtime and models";

  const phaseBadge = (): { label: string; tone: "active" | "info" | "warn" | "inactive" } => {
    if (!callActive) return { label: "Ready to call", tone: "inactive" };
    if (callPhase === "muted") return { label: "Muted", tone: "warn" };
    if (callPhase === "speaking") return { label: "Speaking", tone: "active" };
    if (callPhase === "thinking" || callPhase === "checking") return { label: "Thinking", tone: "info" };
    return { label: "Listening", tone: "active" };
  };

  return (
    <>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              variant="outline"
              size="sm"
              data-voice-call-trigger="1"
              aria-label={`Call ${displayName}`}
              onClick={() => setOpen(true)}
            >
              <Phone className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <span className="hidden sm:inline">Call {displayName}</span>
            </Button>
          }
        />
        <TooltipContent>Call {displayName} with local voice</TooltipContent>
      </Tooltip>

      <VaulBottomDrawer open={open} onOpenChange={setOpen}>
        <div className="flex min-w-0 items-start justify-between gap-3">
          <div className="min-w-0">
            <Drawer.Title className="text-title font-medium text-ink">
              Call {displayName}
            </Drawer.Title>
            <Drawer.Description className="mt-0.5 text-sm text-ink-2">
              {isInstalledReady && !useBrowserFallback
                ? "Local frontier voice: Parakeet v3 STT, Smart Turn v3, and Kokoro-82M."
                : "Hands-free local neural voice running privately on your computer."}
            </Drawer.Description>
          </div>
          <Drawer.Close asChild>
            <Button variant="ghost" size="icon-sm" aria-label="Close voice drawer">
              <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
            </Button>
          </Drawer.Close>
        </div>

        {errorMsg && (
          <p className="mt-3 rounded-lg border border-hairline bg-board px-3 py-2 text-xs text-danger">
            {errorMsg}
          </p>
        )}

        {/* State 1: Not installed yet -> Clean frontier tier picker + Install Voice Chat CTA */}
        {!isInstalledReady && !useBrowserFallback && installState !== "installing" && installState !== "starting" && status?.can_manage === false && (
          <div className="mt-4 flex flex-col items-start gap-3">
            <p className="text-sm text-ink-2">
              Your administrator can add local voice for everyone. You can talk using your browser now.
            </p>
            <Button size="sm" onClick={() => setUseBrowserFallback(true)}>
              Use browser voice
            </Button>
          </div>
        )}

        {!isInstalledReady && !useBrowserFallback && installState !== "installing" && installState !== "starting" && status?.can_manage !== false && (
          <div className="mt-4 flex min-w-0 flex-col gap-3">
            {typeof hardwareCpuCores === "number" && (
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-board px-3 py-2 text-xs text-ink-2">
                <span>
                  Detected: <strong className="font-medium text-ink">{hardwareCpuCores} cores · {hardwareRamGb ?? 16} GB RAM</strong>
                </span>
                <span className="font-mono text-ink-3">
                  {status?.hardware?.cuda_available && status?.hardware?.gpu_name
                    ? status.hardware.gpu_name
                    : "CPU ONNX fast path"}
                </span>
              </div>
            )}

            <div className="grid min-w-0 gap-2 sm:grid-cols-2">
              {(profiles.length > 0
                ? profiles
                : [
                    {
                      id: "standard" as VoiceProfileId,
                      name: "Frontier Standard",
                      subtitle: "Parakeet TDT v3 + Silero VAD + Smart Turn v3 + Kokoro-82M",
                      size_mb: 620,
                      recommended: true,
                      requires_gpu: false,
                      voices: DEFAULT_VOICES,
                    },
                    {
                      id: "studio" as VoiceProfileId,
                      name: "Frontier Studio Pro",
                      subtitle: "Standard stack + Qwen3-TTS 0.6B CUDA GPU",
                      size_mb: 1950,
                      recommended: false,
                      requires_gpu: true,
                      gpu_supported: false,
                      voices: DEFAULT_VOICES,
                    },
                  ]
              ).map((prof) => {
                const chosen = selectedProfile === prof.id;
                const gpuMissing = prof.requires_gpu && prof.gpu_supported === false;
                return (
                  <Button
                    key={prof.id}
                    variant={chosen ? "default" : "outline"}
                    className="h-auto sm:h-auto min-w-0 flex-col items-start gap-1 px-3 py-2.5 text-left whitespace-normal"
                    onClick={() => setSelectedProfile(prof.id)}
                  >
                    <div className="flex w-full items-center justify-between gap-2">
                      <span className="text-sm font-medium">{prof.name}</span>
                      <span className="text-xs opacity-75 tabular-nums">~{prof.size_mb} MB</span>
                    </div>
                    <span className="text-xs font-normal opacity-85">{prof.subtitle}</span>
                    {gpuMissing && (
                      <span className="text-xs font-normal opacity-75">
                        Requires CUDA GPU for Qwen3-TTS (falls back to Kokoro)
                      </span>
                    )}
                  </Button>
                );
              })}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
              <Button size="sm" onClick={() => void handleInstallClick()}>
                <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Install voice chat
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setUseBrowserFallback(true)}
              >
                Use browser voice instead
              </Button>
            </div>
          </div>
        )}

        {/* State 2: Downloading & warming up models */}
        {(installState === "installing" || installState === "starting") && !useBrowserFallback && (
          <div className="mt-4 flex flex-col gap-3 rounded-lg border border-hairline bg-board p-4">
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0">
                <p className="text-sm font-medium text-ink">{progressStage}</p>
                <p className="text-xs text-ink-2">{progressDetail}</p>
              </div>
              {status?.can_manage !== false && (
                <Button variant="outline" size="xs" onClick={() => void handleCancelInstall()}>
                  Cancel
                </Button>
              )}
            </div>
            <div className="flex items-center gap-3">
              <div
                role="progressbar"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={Math.round(progressPercent)}
                className="h-2 flex-1 overflow-hidden rounded-full bg-track"
              >
                <div
                  className="h-full rounded-full bg-blue transition-[width] duration-500"
                  style={{ width: `${Math.min(100, Math.max(2, progressPercent))}%` }}
                />
              </div>
              <span className="w-10 text-right text-sm tabular-nums text-ink-2">
                {Math.round(progressPercent)}%
              </span>
            </div>
          </div>
        )}

        {/* State 3: Installed Frontier Live Call Experience */}
        {(isInstalledReady || useBrowserFallback) &&
          installState !== "installing" &&
          installState !== "starting" && (
            <div className="mt-4 flex min-w-0 flex-col gap-3">
              {isInstalledReady && !useBrowserFallback ? (
                <>
                  <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-hairline bg-board px-3 py-2.5">
                    <div className="flex items-center gap-2">
                      <PhasePill phase={phaseBadge().label} tone={phaseBadge().tone} />
                      {lastEngine && (
                        <span className="font-mono text-xs text-ink-3">{lastEngine}</span>
                      )}
                    </div>

                    <div className="inline-flex rounded-lg bg-track p-0.5">
                      <AnimatedBackground
                        defaultValue={callMode}
                        onValueChange={(val) => {
                          if (val === "hands_free" || val === "push_to_talk") {
                            setCallMode(val);
                            void updateVoiceSettings({ mode: val });
                          }
                        }}
                        className="rounded-md bg-raised shadow-raised"
                      >
                        <Button
                          data-id="hands_free"
                          variant="ghost"
                          size="xs"
                          onClick={() => {
                            setCallMode("hands_free");
                            void updateVoiceSettings({ mode: "hands_free" });
                          }}
                          className="border-0 bg-transparent hover:bg-transparent"
                        >
                          Hands-free
                        </Button>
                        <Button
                          data-id="push_to_talk"
                          variant="ghost"
                          size="xs"
                          onClick={() => {
                            setCallMode("push_to_talk");
                            void updateVoiceSettings({ mode: "push_to_talk" });
                          }}
                          className="border-0 bg-transparent hover:bg-transparent"
                        >
                          Push to talk
                        </Button>
                      </AnimatedBackground>
                    </div>
                  </div>

                  {/* Call Controls */}
                  <div className="flex flex-wrap items-center gap-2">
                    {!callActive ? (
                      <Button size="sm" onClick={() => void startLiveCall()}>
                        <Phone className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                        Start live call
                      </Button>
                    ) : (
                      <>
                        {callMode === "push_to_talk" && (
                          <Button
                            size="sm"
                            variant={holdTalking ? "default" : "outline"}
                            onMouseDown={() => {
                              micRef.current?.clearBuffer();
                              setHoldTalking(true);
                              setCallPhase("listening");
                            }}
                            onMouseUp={() => {
                              setHoldTalking(false);
                              void flushUserTurn();
                            }}
                            onTouchStart={() => {
                              micRef.current?.clearBuffer();
                              setHoldTalking(true);
                              setCallPhase("listening");
                            }}
                            onTouchEnd={() => {
                              setHoldTalking(false);
                              void flushUserTurn();
                            }}
                          >
                            <Mic className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            {holdTalking ? "Release to send" : "Hold to speak"}
                          </Button>
                        )}
                        <Button variant="outline" size="sm" onClick={toggleMute}>
                          {muted ? (
                            <MicOff className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                          ) : (
                            <Mic className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                          )}
                          {muted ? "Unmute" : "Mute"}
                        </Button>
                        {callPhase === "speaking" && (
                          <Button variant="outline" size="sm" onClick={interruptPlayback}>
                            <Volume2 className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                            Interrupt
                          </Button>
                        )}
                        <Button variant="destructive-outline" size="sm" onClick={endCall}>
                          <PhoneOff className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                          End call
                        </Button>
                      </>
                    )}
                  </div>

                  {/* Voice selection strip */}
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-xs text-ink-3 mr-1">Voice:</span>
                    {voiceChoices.map((vc) => (
                      <Button
                        key={vc.id}
                        variant={selectedVoice === vc.id ? "default" : "outline"}
                        size="xs"
                        className={cn(selectedVoice === vc.id && "border-blue")}
                        onClick={() => {
                          setSelectedVoice(vc.id);
                          void updateVoiceSettings({ voice: vc.id });
                        }}
                      >
                        {selectedVoice === vc.id && (
                          <Check className="size-3" strokeWidth={1.5} aria-hidden="true" />
                        )}
                        {vc.label.split(" ")[0]}
                      </Button>
                    ))}
                  </div>
                </>
              ) : (
                <div className="flex items-center justify-between gap-2">
                  <Button
                    variant={browserListening ? "default" : "outline"}
                    size="sm"
                    onClick={startBrowserSpeechCapture}
                  >
                    <Mic className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                    {browserListening ? "Listening..." : "Browser microphone"}
                  </Button>
                  <Button
                    variant="ghost"
                    size="xs"
                    onClick={() => setUseBrowserFallback(false)}
                  >
                    Back to local voice install
                  </Button>
                </div>
              )}

              {/* Live / manual transcript input fallback */}
              <div className="flex items-center gap-2">
                <Input
                  value={transcript}
                  onChange={(e) => setTranscript(e.target.value)}
                  aria-label="Voice transcript"
                  placeholder={
                    isInstalledReady && !useBrowserFallback
                      ? "Your spoken transcript or typed turn appears here..."
                      : "Your spoken request appears here..."
                  }
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      void handleManualSend();
                    }
                  }}
                />
                <Button
                  size="sm"
                  loading={sending}
                  disabled={!transcript.trim()}
                  onClick={() => void handleManualSend()}
                >
                  <Send className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                  Send
                </Button>
              </div>

              {reply && (
                <div className="rounded-lg bg-board p-3 text-sm text-ink">
                  {reply}
                </div>
              )}
            </div>
          )}
      </VaulBottomDrawer>
    </>
  );
}
