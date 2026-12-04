import { useState } from "react";
import { Mic, Send, Volume2, X } from "lucide-react";
import { Drawer, VaulBottomDrawer } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { sendVoiceTurn } from "@/lib/api";
import { scrubUserText } from "@/lib/v050";

export function VoiceDrawer({
  threadId,
  onTranscriptSent,
}: {
  threadId: string;
  onTranscriptSent?: (userText: string, agentReply: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [transcript, setTranscript] = useState("");
  const [reply, setReply] = useState("");
  const [sending, setSending] = useState(false);
  const [listening, setListening] = useState(false);

  const startSpeechCapture = () => {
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
    if (!SpeechRec) return;
    const rec = new SpeechRec();
    rec.lang = "en-US";
    setListening(true);
    rec.onresult = (e) => {
      const text = e.results?.[0]?.[0]?.transcript || "";
      if (text) setTranscript((prev) => (prev ? `${prev} ${text}` : text));
    };
    rec.onend = () => setListening(false);
    rec.start();
  };

  const handleSend = async () => {
    const clean = transcript.trim();
    if (!clean) return;
    setSending(true);
    const r = await sendVoiceTurn({ transcript: clean, thread_id: threadId });
    setSending(false);
    if (r.ok) {
      const spoken = scrubUserText(r.data.spoken_text || r.data.reply_text || "");
      setReply(spoken);
      onTranscriptSent?.(clean, spoken);
      setTranscript("");
      if (spoken && typeof window !== "undefined" && "speechSynthesis" in window) {
        try {
          window.speechSynthesis.speak(new SpeechSynthesisUtterance(spoken));
        } catch {
          // ignore speech synthesis errors
        }
      }
    }
  };

  return (
    <>
      <Tooltip>
        <TooltipTrigger
          render={
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Voice input"
              onClick={() => setOpen(true)}
            >
              <Mic className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            </Button>
          }
        />
        <TooltipContent>Talk to Ergon</TooltipContent>
      </Tooltip>

      <VaulBottomDrawer open={open} onOpenChange={setOpen}>
      <div className="flex items-start justify-between gap-3">
        <div>
          <Drawer.Title className="text-title font-medium text-ink">
            Voice assistant
          </Drawer.Title>
          <Drawer.Description className="mt-0.5 text-sm text-ink-2">
            Speak or type a voice turn for your agent.
          </Drawer.Description>
        </div>
        <Drawer.Close asChild>
          <Button variant="ghost" size="icon-sm" aria-label="Close voice drawer">
            <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
          </Button>
        </Drawer.Close>
      </div>

      <div className="mt-4 flex flex-col gap-3">
        <div className="flex items-center gap-2">
          <Button
            variant={listening ? "default" : "outline"}
            size="sm"
            onClick={startSpeechCapture}
          >
            <Mic className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
            {listening ? "Listening..." : "Start microphone"}
          </Button>
          {reply && (
            <span className="inline-flex items-center gap-1.5 text-xs text-ink-2">
              <Volume2 className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <span>Spoken reply ready</span>
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <Input
            value={transcript}
            onChange={(e) => setTranscript(e.target.value)}
            aria-label="Voice transcript"
            placeholder="Your spoken request appears here..."
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void handleSend();
              }
            }}
          />
          <Button size="sm" loading={sending} disabled={!transcript.trim()} onClick={() => void handleSend()}>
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
    </VaulBottomDrawer>
    </>
  );
}
