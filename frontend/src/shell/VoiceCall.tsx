import { useCallback, useEffect, useRef, useState } from "react";
import { AudioLines, Download, LoaderCircle, Mic, MicOff, Phone, PhoneOff, Volume2, X } from "lucide-react";
import { Drawer, VaulBottomDrawer } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { PhasePill } from "@/parts";
import { scrubUserText, type ChatMessageEntry } from "@/lib/v050";
import {
  cancelVoiceInstall,
  checkVoiceTurnComplete,
  getVoiceStatus,
  startVoiceInstall,
  synthesizeVoiceWav,
  transcribeVoiceWav,
  type VoiceStatusPayload,
} from "@/lib/voiceApi";
import { LiveMicSession, SpeechPlaybackQueue, splitIntoSpeechChunks } from "@/lib/audioCapture";

type Phase = "listening" | "checking" | "thinking" | "speaking" | "muted";

const PHASE_LABEL: Record<Phase, string> = {
  listening: "Listening",
  checking: "Listening",
  thinking: "Thinking",
  speaking: "Speaking",
  muted: "Muted",
};

// What the recognizer makes of a stray sound in a quiet room: on its own it was not said to anyone.
const STRAY = /^(i|i['’]m|a|the|and|so|you|uh|um|uhm|ah|oh|eh|hm+|mm+|mhm|mm-hmm)[.,!?…]*$/i;

// Only a real "no" from the person (or the system) gets the denied wording.
function micErrorMessage(err: unknown): string {
  const name = err instanceof DOMException ? err.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") {
    return "Ergon can't hear you because microphone access is off. Allow the microphone for Ergon in your browser or Windows privacy settings, then start the call again.";
  }
  if (name === "NotFoundError") return "No microphone found. Plug one in and start the call again.";
  return err instanceof Error ? err.message : "Could not open the microphone.";
}

/** What is read aloud: plain words, the first few sentences. The full answer stays in the chat. */
function speakable(markdown: string): string {
  const plain = scrubUserText(markdown)
    .replace(/```[\s\S]*?```/g, " ")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[`*_#>|~]/g, "")
    .replace(/^\s*[-+]\s+/gm, "")
    .replace(/\s+/g, " ")
    .trim();
  return plain.length > 600 ? `${plain.slice(0, 600).replace(/\s\S*$/, "")}.` : plain;
}

/**
 * A phone call layered on the normal chat. The call is a pill in the top bar, so the whole app stays usable.
 * What is said goes into the chat like typed text, and the chat's answer is read aloud.
 */
export function VoiceCall({
  agentName = "Ergon",
  canStart = true,
  messages,
  busy,
  onSpeech,
}: {
  agentName?: string;
  /** Starting a call is offered here; a call already under way keeps its pill on every page. */
  canStart?: boolean;
  messages: ChatMessageEntry[];
  busy: boolean;
  onSpeech: (text: string) => void;
}) {
  const name = agentName.trim() || "Ergon";
  const [status, setStatus] = useState<VoiceStatusPayload | null>(null);
  const [setupOpen, setSetupOpen] = useState(false);
  const [active, setActive] = useState(false);
  const [phase, setPhase] = useState<Phase>("listening");
  const [muted, setMuted] = useState(false);
  const [errorMsg, setErrorMsg] = useState("");

  const micRef = useRef<LiveMicSession | null>(null);
  const playbackRef = useRef(new SpeechPlaybackQueue());
  const speechActiveRef = useRef(false);
  const flushingRef = useRef(false);
  const lastVoiceMsRef = useRef(0);
  const speechStartMsRef = useRef(0);
  const bargeCooldownRef = useRef(0);
  const phaseRef = useRef(phase);
  phaseRef.current = phase;
  const mutedRef = useRef(muted);
  mutedRef.current = muted;
  const statusRef = useRef(status);
  statusRef.current = status;
  // Set when something was said: the id of the last answer then, so only a newer one is read aloud.
  const waitingRef = useRef<string | null>(null);
  const messagesRef = useRef(messages);
  messagesRef.current = messages;
  const onSpeechRef = useRef(onSpeech);
  onSpeechRef.current = onSpeech;

  const refreshStatus = useCallback(async () => {
    const res = await getVoiceStatus();
    if (res.ok && res.data?.ok) setStatus(res.data);
    return res.ok ? res.data : null;
  }, []);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  const installState = status?.state;
  useEffect(() => {
    if (installState !== "installing" && installState !== "starting") return;
    const timer = window.setInterval(() => void refreshStatus(), 800);
    return () => window.clearInterval(timer);
  }, [installState, refreshStatus]);

  const ready = installState === "ready" || installState === "installed" || Boolean(status?.installed);
  const installing = installState === "installing" || installState === "starting";

  const endCall = useCallback(() => {
    micRef.current?.stop();
    micRef.current = null;
    playbackRef.current.cancel();
    speechActiveRef.current = false;
    flushingRef.current = false;
    waitingRef.current = null;
    setActive(false);
    setMuted(false);
  }, []);

  useEffect(() => endCall, [endCall]);

  const listening = () => setPhase(mutedRef.current ? "muted" : "listening");

  const speak = useCallback(async (text: string) => {
    const chunks = splitIntoSpeechChunks(text);
    if (chunks.length === 0) return listening();
    setPhase("speaking");
    const s = statusRef.current?.settings;
    await playbackRef.current.playSequential(
      chunks,
      async (chunk, signal) => {
        const r = await synthesizeVoiceWav(chunk, s?.voice || "af_heart", s?.speed ?? 1, signal);
        return r.ok ? r.blob : null;
      },
      listening
    );
  }, []);

  // The agent's answer lands in the chat; when it is done, read it aloud.
  useEffect(() => {
    const baseline = waitingRef.current;
    if (!active || baseline === null || busy) return;
    const last = messages[messages.length - 1];
    if (last?.role === "assistant" && last.id !== baseline) {
      waitingRef.current = null;
      void speak(speakable(last.content));
      return;
    }
    // The run can finish a moment before its answer is saved to the chat; give up quietly if none comes.
    const t = window.setTimeout(() => {
      waitingRef.current = null;
      listening();
    }, 8000);
    return () => window.clearTimeout(t);
  }, [active, busy, messages, speak]);

  const flushUserTurn = useCallback(async () => {
    const mic = micRef.current;
    if (flushingRef.current || !mic) return;
    const wav = mic.drainWav();
    if (!wav) return;
    flushingRef.current = true;
    speechActiveRef.current = false;
    setPhase("thinking");
    try {
      const stt = await transcribeVoiceWav(wav);
      if (!stt.ok) {
        setErrorMsg(stt.error);
        return listening();
      }
      const text = (stt.data.text || "").trim();
      // Noise is nothing to answer or complain about: keep listening.
      if (stt.data.speech === false || STRAY.test(text)) return listening();
      if (!text) {
        setErrorMsg("I didn't catch that. Say it again, a little closer to the microphone.");
        return listening();
      }
      const lastAssistant = [...messagesRef.current].reverse().find((m) => m.role === "assistant");
      waitingRef.current = lastAssistant?.id ?? "";
      onSpeechRef.current(text);
    } catch (err) {
      setErrorMsg(err instanceof Error ? err.message : "Voice hit a problem. Try again.");
      listening();
    } finally {
      flushingRef.current = false;
    }
  }, []);

  // A note about the call fades on its own, so it never sits over the page.
  useEffect(() => {
    if (!errorMsg || setupOpen) return;
    const t = window.setTimeout(() => setErrorMsg(""), 8000);
    return () => window.clearTimeout(t);
  }, [errorMsg, setupOpen]);

  const beginCall = useCallback(async () => {
    setErrorMsg("");
    const session = new LiveMicSession();
    try {
      await session.start((pcm16k, rms) => {
        const now = performance.now();
        // Talking over the agent stops it.
        if (phaseRef.current === "speaking" && rms > 0.032 && now - bargeCooldownRef.current > 400) {
          bargeCooldownRef.current = now;
          playbackRef.current.cancel();
          setPhase("listening");
        }
        if (flushingRef.current || phaseRef.current === "thinking") return;
        if (rms > 0.016) {
          if (!speechActiveRef.current) {
            speechActiveRef.current = true;
            speechStartMsRef.current = now;
            session.startUtterance();
          }
          lastVoiceMsRef.current = now;
          session.appendChunk(pcm16k);
        } else if (speechActiveRef.current) {
          session.appendChunk(pcm16k);
          const silenceMs = now - lastVoiceMsRef.current;
          if (silenceMs > 520 && now - speechStartMsRef.current > 320) {
            flushingRef.current = true;
            setPhase("checking");
            const probe = session.peekRecentWav(8);
            void (async () => {
              const complete = probe ? await checkVoiceTurnComplete(probe) : true;
              flushingRef.current = false;
              if (complete || silenceMs > 1600) void flushUserTurn();
              else setPhase("listening");
            })();
          }
        } else {
          session.holdPreroll(pcm16k);
        }
      });
      micRef.current = session;
      setActive(true);
      setMuted(false);
      setPhase("listening");
    } catch (err) {
      session.stop();
      setErrorMsg(micErrorMessage(err));
    }
  }, [flushUserTurn]);

  const onCallClick = async () => {
    const s = (await refreshStatus()) ?? status;
    const isReady = s?.state === "ready" || s?.state === "installed" || Boolean(s?.installed);
    if (isReady) void beginCall();
    else setSetupOpen(true);
  };

  const toggleMute = () => {
    const next = !muted;
    setMuted(next);
    micRef.current?.setMuted(next);
    setPhase(next ? "muted" : "listening");
  };

  const install = async () => {
    setErrorMsg("");
    const res = await startVoiceInstall("standard");
    if (res.ok) setStatus(res.data);
    else setErrorMsg(res.error);
  };

  const sizeMb = status?.catalog?.profiles?.[0]?.size_mb ?? 1200;
  const pct = Math.round(status?.progress?.percent ?? 0);

  return (
    <div className="relative">
      {active ? (
        <div
          data-voice-call-active="1"
          className="inline-flex h-8 items-center gap-1 rounded-full border border-hairline bg-board pl-2.5 pr-1"
        >
          {phase === "muted" ? (
            <MicOff className="size-3.5 shrink-0 text-ink-3" strokeWidth={1.75} aria-hidden="true" />
          ) : phase === "speaking" ? (
            <Volume2 className="size-3.5 shrink-0 text-success-foreground" strokeWidth={1.75} aria-hidden="true" />
          ) : phase === "thinking" || phase === "checking" ? (
            <LoaderCircle className="size-3.5 shrink-0 animate-spin text-blue motion-reduce:animate-none" strokeWidth={1.75} aria-hidden="true" />
          ) : (
            <AudioLines className="size-3.5 shrink-0 text-success-foreground" strokeWidth={1.75} aria-hidden="true" />
          )}
          <PhasePill phase={PHASE_LABEL[phase]} tone={phase === "muted" ? "warn" : phase === "thinking" || phase === "checking" ? "info" : "active"} />
          <Button variant="ghost" size="icon-sm" aria-label={muted ? "Unmute" : "Mute"} onClick={toggleMute}>
            {muted ? <MicOff className="size-4" strokeWidth={1.5} /> : <Mic className="size-4" strokeWidth={1.5} />}
          </Button>
          <Button variant="destructive-outline" size="icon-sm" aria-label="End call" onClick={endCall}>
            <PhoneOff className="size-4" strokeWidth={1.5} />
          </Button>
        </div>
      ) : !canStart ? null : (
        <Tooltip>
          <TooltipTrigger
            render={
              <Button variant="outline" size="sm" data-voice-call-trigger="1" aria-label={`Call ${name}`} onClick={() => void onCallClick()}>
                <Phone className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <span className="hidden sm:inline">Call {name}</span>
              </Button>
            }
          />
          <TooltipContent>Talk to {name} out loud. The chat keeps everything.</TooltipContent>
        </Tooltip>
      )}

      {errorMsg && !setupOpen && (
        <div role="alert" className="absolute right-0 top-full z-40 mt-2 flex w-72 items-start gap-2 rounded-lg border border-hairline bg-surface p-3 text-sm text-ink shadow-lift">
          <p className="min-w-0 flex-1">{errorMsg}</p>
          <Button variant="ghost" size="icon-sm" aria-label="Dismiss" onClick={() => setErrorMsg("")}>
            <X className="size-4" strokeWidth={1.5} />
          </Button>
        </div>
      )}

      <VaulBottomDrawer open={setupOpen} onOpenChange={setSetupOpen}>
        <div className="flex items-start justify-between gap-3">
          <div className="min-w-0">
            <Drawer.Title className="text-title font-medium text-ink">Set up voice</Drawer.Title>
            <Drawer.Description className="mt-0.5 text-sm text-ink-2">
              {ready
                ? "Voice is ready. It runs privately on this computer."
                : "Talk to your agent out loud. Voice runs privately on this computer."}
            </Drawer.Description>
          </div>
          <Drawer.Close asChild>
            <Button variant="ghost" size="icon-sm" aria-label="Close">
              <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
            </Button>
          </Drawer.Close>
        </div>

        {errorMsg && <p className="mt-3 rounded-lg border border-hairline bg-board px-3 py-2 text-sm text-danger">{errorMsg}</p>}

        <div className="mt-4 flex flex-col gap-3">
          {ready ? (
            <Button
              size="sm"
              className="self-start"
              onClick={() => {
                setSetupOpen(false);
                void beginCall();
              }}
            >
              <Phone className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              Start call
            </Button>
          ) : installing ? (
            <div className="flex flex-col gap-3 rounded-lg border border-hairline bg-board p-4">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <p className="text-sm font-medium text-ink">{status?.progress?.stage || "Setting up voice"}</p>
                  <p className="text-sm text-ink-2">{status?.progress?.detail}</p>
                </div>
                {status?.can_manage !== false && (
                  <Button variant="outline" size="xs" onClick={() => void cancelVoiceInstall().then((r) => r.ok && setStatus(r.data))}>
                    Cancel
                  </Button>
                )}
              </div>
              <div className="flex items-center gap-3">
                <div
                  role="progressbar"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={pct}
                  className="h-2 flex-1 overflow-hidden rounded-full bg-track"
                >
                  <div className="h-full rounded-full bg-blue transition-[width] duration-(--dur-sheet) ease-(--ease-house) motion-reduce:transition-none" style={{ width: `${Math.min(100, Math.max(2, pct))}%` }} />
                </div>
                <span className="w-10 text-right text-sm tabular-nums text-ink-2">{pct}%</span>
              </div>
            </div>
          ) : status?.can_manage === false ? (
            <p className="text-sm text-ink-2">Your administrator can add voice for everyone. Ask them to set it up.</p>
          ) : (
            <>
              <p className="text-sm text-ink-2">One-time download, about {sizeMb} MB. After that, calls work without a connection.</p>
              <Button size="sm" className="self-start" onClick={() => void install()}>
                <Download className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
                Download voice
              </Button>
            </>
          )}
        </div>
      </VaulBottomDrawer>
    </div>
  );
}
