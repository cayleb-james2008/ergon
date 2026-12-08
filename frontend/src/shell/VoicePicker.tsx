import { useRef, useState } from "react";
import { Loader2, Volume2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { synthesizeVoiceWav, updateVoiceSettings, type VoiceStatusPayload } from "@/lib/voiceApi";

/** Picks the voice Ergon speaks with in a call, and plays a short sample of it. */
export function VoicePicker({ status, onChange }: { status: VoiceStatusPayload; onChange: (next: VoiceStatusPayload) => void }) {
  const voices = (status.catalog.profiles.find((p) => p.id === "standard")?.voices ?? []).filter((v) => v.engine !== "phonon" || status.phonon_ready);
  const current = voices.some((v) => v.id === status.settings.voice) ? status.settings.voice : "af_heart";
  const audio = useRef<HTMLAudioElement | null>(null);
  const [busy, setBusy] = useState(false);

  const pick = async (voice: string) => {
    const r = await updateVoiceSettings({ voice });
    if (r.ok) onChange({ ...status, settings: r.data.settings });
  };
  const hear = async () => {
    setBusy(true);
    const r = await synthesizeVoiceWav("Hi, this is how I sound. Your two approvals are ready to review.", current, status.settings.speed);
    setBusy(false);
    if (!r.ok) return;
    audio.current?.pause();
    const a = new Audio(URL.createObjectURL(r.blob));
    a.onended = () => URL.revokeObjectURL(a.src);
    audio.current = a;
    void a.play();
  };
  const groups = [...new Set(voices.map((v) => v.group ?? "Voices"))];

  return (
    <div className="flex min-w-0 items-center gap-1">
      <select
        aria-label="Voice"
        data-testid="voice-picker"
        value={current}
        onChange={(e) => void pick(e.target.value)}
        className="min-h-8 min-w-0 max-w-[60vw] truncate rounded-md border border-hairline bg-surface px-2 text-xs text-ink"
      >
        {groups.map((g) => (
          <optgroup key={g} label={g}>
            {voices.filter((v) => (v.group ?? "Voices") === g).map((v) => (
              <option key={v.id} value={v.id}>{v.label}</option>
            ))}
          </optgroup>
        ))}
      </select>
      <Button variant="ghost" size="icon-sm" aria-label="Hear this voice" disabled={busy} onClick={() => void hear()}>
        {busy ? <Loader2 className="size-4 animate-spin" strokeWidth={1.5} /> : <Volume2 className="size-4" strokeWidth={1.5} />}
      </Button>
    </div>
  );
}
