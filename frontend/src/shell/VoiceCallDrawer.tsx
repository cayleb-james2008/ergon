import { useCallback, useEffect, useRef, useState } from "react";
import { Loader2, Mic, MicOff, PhoneCall, PhoneOff, Send, Volume2, VolumeX } from "lucide-react";
import { PanelModal } from "@/shell/PanelModal";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { fetchVoiceConfig, sendVoiceTurn, type VoiceConfigPayload } from "@/lib/api";
import { cn } from "@/lib/utils";

type TranscriptTurn = {
  id: string;
  speaker: "you" | "teammate" | "status";
  text: string;
  actions?: string[];
};

interface SpeechRecognitionResultLike {
  isFinal: boolean;
  0?: { transcript?: string };
}

interface SpeechRecognitionEventLike extends Event {
  results: ArrayLike<SpeechRecognitionResultLike>;
}

interface SpeechRecognitionErrorEventLike extends Event {
  error?: string;
}

interface SpeechRecognitionLike {
  continuous: boolean;
  interimResults: boolean;
  lang: string;
  onresult: ((ev: SpeechRecognitionEventLike) => void) | null;
  onerror: ((ev: SpeechRecognitionErrorEventLike) => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
  abort: () => void;
}

function getSpeechRecognitionCtor(): (new () => SpeechRecognitionLike) | null {
  if (typeof window === "undefined") return null;
  const w = window as unknown as {
    SpeechRecognition?: new () => SpeechRecognitionLike;
    webkitSpeechRecognition?: new () => SpeechRecognitionLike;
  };
  return w.SpeechRecognition ?? w.webkitSpeechRecognition ?? null;
}

function formatDuration(secs: number): string {
  const m = Math.floor(secs / 60);
  const s = secs % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function cancelSpeechOutput() {
  try {
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      window.speechSynthesis.cancel();
    }
  } catch {
    // Ignore speech synthesis availability errors in headless browsers.
  }
}

function speakText(text: string, onEnd?: () => void) {
  if (!text.trim()) return;
  try {
    if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
    window.speechSynthesis.cancel();
    const utter = new SpeechSynthesisUtterance(text);
    utter.rate = 1.0;
    utter.pitch = 1.0;
    if (onEnd) {
      utter.onend = onEnd;
      utter.onerror = onEnd;
    }
    window.speechSynthesis.speak(utter);
  } catch {
    onEnd?.();
  }
}

export function VoiceCallDrawer({
  open,
  onOpenChange,
  personName,
  threadId,
  onThreadUpdated,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  personName?: string;
  threadId?: string | null;
  onThreadUpdated?: (threadId: string) => void;
}) {
  const [config, setConfig] = useState<VoiceConfigPayload | null>(null);
  const [durationSecs, setDurationSecs] = useState(0);
  const [muted, setMuted] = useState(false);
  const [voiceOutputOn, setVoiceOutputOn] = useState(true);
  const [listening, setListening] = useState(false);
  const [speaking, setSpeaking] = useState(false);
  const [sending, setSending] = useState(false);
  const [interimText, setInterimText] = useState("");
  const [textDraft, setTextDraft] = useState("");
  const [micNote, setMicNote] = useState("");
  const [activeThreadId, setActiveThreadId] = useState<string | undefined>(threadId || undefined);
  const [turns, setTurns] = useState<TranscriptTurn[]>([]);

  const recognitionRef = useRef<SpeechRecognitionLike | null>(null);
  const transcriptEndRef = useRef<HTMLDivElement>(null);
  const sendingRef = useRef(false);

  const speechSupported = Boolean(getSpeechRecognitionCtor());

  useEffect(() => {
    setActiveThreadId(threadId || undefined);
  }, [threadId]);

  const stopRecognition = useCallback(() => {
    const rec = recognitionRef.current;
    recognitionRef.current = null;
    setListening(false);
    if (rec) {
      try {
        rec.onresult = null;
        rec.onerror = null;
        rec.onend = null;
        rec.stop();
      } catch {
        // Ignore stop errors if already stopped.
      }
    }
  }, []);

  useEffect(() => {
    if (!open) {
      stopRecognition();
      cancelSpeechOutput();
      setSpeaking(false);
      setInterimText("");
      return;
    }

    setDurationSecs(0);
    setMuted(false);
    setMicNote("");
    setTurns([]);

    let cancelled = false;
    void fetchVoiceConfig().then((r) => {
      if (cancelled) return;
      if (r.ok) setConfig(r.data);
    });

    const timer = window.setInterval(() => {
      setDurationSecs((s) => s + 1);
    }, 1000);

    return () => {
      cancelled = true;
      window.clearInterval(timer);
      stopRecognition();
      cancelSpeechOutput();
    };
  }, [open, stopRecognition]);

  useEffect(() => {
    transcriptEndRef.current?.scrollIntoView({ behavior: "auto" });
  }, [turns.length, interimText]);

  const submitTranscript = useCallback(
    async (rawText: string) => {
      const clean = rawText.trim();
      if (!clean || sendingRef.current) return;
      sendingRef.current = true;
      setSending(true);
      setMicNote("");
      cancelSpeechOutput();
      setSpeaking(false);

      const userTurn: TranscriptTurn = {
        id: `you-${Date.now()}`,
        speaker: "you",
        text: clean,
      };
      setTurns((prev) => [...prev, userTurn]);

      const res = await sendVoiceTurn({
        transcript: clean,
        thread_id: activeThreadId,
      });

      sendingRef.current = false;
      setSending(false);

      if (!res.ok) {
        setTurns((prev) => [
          ...prev,
          {
            id: `err-${Date.now()}`,
            speaker: "status",
            text: res.error || "Could not reach your teammate right now. Please try again.",
          },
        ]);
        return;
      }

      if (res.data.thread_id) {
        setActiveThreadId(res.data.thread_id);
        onThreadUpdated?.(res.data.thread_id);
      }

      const replyDisplay = res.data.reply_text || res.data.spoken_text || "All set.";
      const spoken = res.data.spoken_text || res.data.reply_text || "";
      const actions = [
        ...(Array.isArray(res.data.actions_taken) ? res.data.actions_taken : []),
        ...(Array.isArray(res.data.steps) ? res.data.steps : []),
      ].filter((x) => typeof x === "string" && x.trim().length > 0);

      setTurns((prev) => [
        ...prev,
        {
          id: `tm-${Date.now()}`,
          speaker: "teammate",
          text: replyDisplay,
          actions: actions.length > 0 ? actions.slice(0, 4) : undefined,
        },
      ]);

      if (voiceOutputOn && spoken) {
        setSpeaking(true);
        speakText(spoken, () => setSpeaking(false));
      }
    },
    [activeThreadId, onThreadUpdated, voiceOutputOn]
  );

  const handleToggleTalk = () => {
    // Barge-in cancel: tapping mic immediately stops teammate speech.
    cancelSpeechOutput();
    setSpeaking(false);

    if (listening) {
      stopRecognition();
      return;
    }

    const Ctor = getSpeechRecognitionCtor();
    if (!Ctor) {
      setMicNote("Voice typing is not available in this browser. Type below anytime.");
      return;
    }

    if (muted) setMuted(false);
    setMicNote("");

    try {
      const rec = new Ctor();
      rec.continuous = false;
      rec.interimResults = true;
      rec.lang = "en-US";
      rec.onresult = (ev) => {
        cancelSpeechOutput();
        setSpeaking(false);
        let finalStr = "";
        let interimStr = "";
        for (let i = 0; i < ev.results.length; i += 1) {
          const item = ev.results[i];
          const piece = item?.[0]?.transcript || "";
          if (item?.isFinal) finalStr += piece;
          else interimStr += piece;
        }
        setInterimText(interimStr.trim());
        if (finalStr.trim()) {
          setInterimText("");
          void submitTranscript(finalStr);
        }
      };
      rec.onerror = (ev) => {
        const code = ev?.error || "unavailable";
        if (code !== "aborted" && code !== "no-speech") {
          setMicNote("Could not access microphone — type below to keep talking.");
        }
        stopRecognition();
      };
      rec.onend = () => {
        setListening(false);
        recognitionRef.current = null;
      };
      recognitionRef.current = rec;
      rec.start();
      setListening(true);
    } catch {
      setMicNote("Could not start microphone — type below to keep talking.");
      stopRecognition();
    }
  };

  const handleToggleMute = () => {
    const nextMuted = !muted;
    setMuted(nextMuted);
    if (nextMuted) {
      stopRecognition();
    }
  };

  const handleToggleVoiceOutput = () => {
    const next = !voiceOutputOn;
    setVoiceOutputOn(next);
    if (!next) {
      cancelSpeechOutput();
      setSpeaking(false);
    }
  };

  const handleEndCall = () => {
    stopRecognition();
    cancelSpeechOutput();
    setSpeaking(false);
    onOpenChange(false);
  };

  const handleSendText = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!textDraft.trim() || sending) return;
    const msg = textDraft;
    setTextDraft("");
    await submitTranscript(msg);
  };

  const teammateLabel = config?.person_name || personName || "Your teammate";

  return (
    <PanelModal
      open={open}
      onOpenChange={(next) => {
        if (!next) {
          stopRecognition();
          cancelSpeechOutput();
          setSpeaking(false);
        }
        onOpenChange(next);
      }}
      title={`Call ${teammateLabel}`}
      description="Speak out loud or type below. You can interrupt anytime by tapping the mic or sending a message."
      panelId="voice-call-drawer"
      className="max-w-lg"
    >
      <div className="flex flex-col gap-3.5 pt-1">
        {/* Call status & controls bar */}
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-board/50 p-3">
          <div className="flex items-center gap-2.5">
            {listening ? (
              <Mic className="size-4 shrink-0 text-dot-green" strokeWidth={1.75} aria-hidden />
            ) : speaking ? (
              <Volume2 className="size-4 shrink-0 text-blue" strokeWidth={1.75} aria-hidden />
            ) : sending ? (
              <Loader2 className="size-4 shrink-0 text-blue motion-safe:animate-spin" strokeWidth={1.75} aria-hidden />
            ) : (
              <PhoneCall className="size-4 shrink-0 text-dot-online" strokeWidth={1.75} aria-hidden />
            )}
            <div className="flex flex-col">
              <span className="text-sm font-medium text-ink">
                {listening ? "Listening…" : speaking ? "Speaking…" : sending ? "Thinking…" : "Connected"}
              </span>
              <span id="voice-call-duration" className="mono text-xs text-ink-2">
                Call time {formatDuration(durationSecs)}
              </span>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5">
            <Button
              id="voice-mute-btn"
              type="button"
              size="sm"
              variant={muted ? "secondary" : "outline"}
              aria-pressed={muted}
              className="min-h-11 gap-1.5"
              onClick={handleToggleMute}
            >
              {muted ? <MicOff className="size-4" strokeWidth={1.5} aria-hidden /> : <Mic className="size-4" strokeWidth={1.5} aria-hidden />}
              <span>{muted ? "Muted" : "Mute"}</span>
            </Button>

            <Button
              id="voice-output-toggle"
              type="button"
              size="sm"
              variant={voiceOutputOn ? "outline" : "secondary"}
              aria-pressed={voiceOutputOn}
              className="min-h-11 gap-1.5"
              onClick={handleToggleVoiceOutput}
            >
              {voiceOutputOn ? <Volume2 className="size-4" strokeWidth={1.5} aria-hidden /> : <VolumeX className="size-4" strokeWidth={1.5} aria-hidden />}
              <span>{voiceOutputOn ? "Voice on" : "Voice off"}</span>
            </Button>

            <Button
              id="voice-end-call-btn"
              type="button"
              size="sm"
              variant="destructive"
              className="min-h-11 gap-1.5"
              onClick={handleEndCall}
            >
              <PhoneOff className="size-4" strokeWidth={1.5} aria-hidden />
              <span>End Call</span>
            </Button>
          </div>
        </div>

        {/* Big accessible Talk button */}
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-card border border-hairline bg-surface p-3">
          <div className="min-w-0 flex-1">
            <p className="text-sm font-medium text-ink">
              {speechSupported ? "Talk out loud" : "Type to talk"}
            </p>
            <p className="text-xs text-ink-2">
              {micNote
                ? micNote
                : speechSupported
                  ? "Tap the microphone to speak. Tapping again stops the teammate mid-sentence."
                  : "Voice input is not supported in this browser — use the text box below."}
            </p>
          </div>
          {speechSupported && (
            <Button
              id="voice-mic-btn"
              type="button"
              size="sm"
              variant={listening ? "destructive" : "default"}
              className="min-h-11 shrink-0 gap-2 px-4"
              onClick={handleToggleTalk}
            >
              {listening ? <MicOff className="size-4" strokeWidth={1.5} aria-hidden /> : <Mic className="size-4" strokeWidth={1.5} aria-hidden />}
              <span>{listening ? "Stop talking" : "Tap to speak"}</span>
            </Button>
          )}
        </div>

        {/* Scrolling Call Transcript */}
        <div
          id="voice-transcript"
          role="log"
          aria-live="polite"
          aria-label="Call transcript"
          className="flex max-h-64 min-h-40 flex-col gap-2.5 overflow-y-auto rounded-card border border-hairline bg-canvas p-3"
        >
          {turns.length === 0 && !interimText ? (
            <p className="text-sm text-ink-2">
              Say hello or type a question below — {teammateLabel} will answer right away.
            </p>
          ) : (
            turns.map((turn) => (
              <div
                key={turn.id}
                className={cn(
                  "flex flex-col gap-1 rounded-sm px-3 py-2 text-sm leading-5 [overflow-wrap:anywhere]",
                  turn.speaker === "you"
                    ? "ml-6 bg-board text-ink"
                    : turn.speaker === "status"
                      ? "border border-hairline bg-pill-warn-bg text-xs text-pill-warn-fg"
                      : "mr-4 border border-hairline bg-surface text-ink"
                )}
              >
                <span className="text-xs font-medium text-ink-2">
                  {turn.speaker === "you" ? "You" : turn.speaker === "status" ? "Notice" : teammateLabel}
                </span>
                <p className="whitespace-pre-wrap">{turn.text}</p>
                {turn.actions && turn.actions.length > 0 && (
                  <div className="mt-1 flex flex-wrap gap-1.5">
                    {turn.actions.map((act, idx) => (
                      <span
                        key={`${turn.id}-act-${idx}`}
                        className="rounded-chip border border-hairline bg-board/60 px-2 py-0.5 text-xs text-ink-2"
                      >
                        {act}
                      </span>
                    ))}
                  </div>
                )}
              </div>
            ))
          )}
          {interimText && (
            <div className="ml-6 rounded-sm bg-board/60 px-3 py-2 text-sm italic text-ink-2">
              {interimText}…
            </div>
          )}
          {sending && (
            <div className="flex items-center gap-2 text-xs text-ink-2">
              <Loader2 className="size-3.5 motion-safe:animate-spin" strokeWidth={1.5} aria-hidden />
              <span>{teammateLabel} is replying…</span>
            </div>
          )}
          <div ref={transcriptEndRef} />
        </div>

        {/* Always-available text-to-voice fallback form */}
        <form id="voice-fallback-form" onSubmit={(e) => void handleSendText(e)} className="flex flex-col gap-1.5">
          <label htmlFor="voice-fallback-input" className="text-xs font-medium text-ink-2">
            Type to speak with your teammate
          </label>
          <div className="flex items-center gap-2">
            <Input
              id="voice-fallback-input"
              value={textDraft}
              onChange={(e) => setTextDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.nativeEvent.isComposing || e.keyCode === 229)) {
                  e.preventDefault();
                }
              }}
              placeholder="Ask anything or ask me to check a file…"
              className="min-h-11 flex-1 bg-surface text-sm text-ink"
              disabled={sending}
            />
            <Button
              id="voice-fallback-send"
              type="submit"
              disabled={sending || !textDraft.trim()}
              className="min-h-11 shrink-0 gap-1.5 px-4"
            >
              <Send className="size-4" strokeWidth={1.5} aria-hidden />
              <span>Send</span>
            </Button>
          </div>
        </form>
      </div>
    </PanelModal>
  );
}
