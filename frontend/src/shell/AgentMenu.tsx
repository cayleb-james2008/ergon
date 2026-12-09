import { useEffect, useRef, useState, type FormEvent } from "react";
import { Input } from "@/components/ui/input";
import { AGENT_ICONS, AgentIcon } from "@/components/AgentIcon";
import { cn } from "@/lib/utils";
import type { AgentIdentity } from "@/lib/v050";

const TONES = [["warm", "Warm"], ["crisp", "Crisp"], ["playful", "Playful"], ["analytical", "Analytical"]] as const;

type Patch = { name?: string; icon?: string; tone?: string; personality?: string };

/** Right-click the agent to rename it, give it a picture, or change how it talks. */
export function AgentMenu({ at, identity, onSave, onClose }: { at: { x: number; y: number }; identity: AgentIdentity; onSave: (p: Patch) => Promise<unknown>; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [name, setName] = useState(identity.name);
  const [vibe, setVibe] = useState("");
  useEffect(() => {
    const away = (e: Event) => { if (!ref.current?.contains(e.target as Node)) onClose(); };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    document.addEventListener("pointerdown", away);
    document.addEventListener("keydown", key);
    return () => { document.removeEventListener("pointerdown", away); document.removeEventListener("keydown", key); };
  }, [onClose]);
  const left = Math.max(8, Math.min(at.x, window.innerWidth - 276));
  const top = Math.max(8, Math.min(at.y, window.innerHeight - 380));
  const submit = (e: FormEvent, patch: Patch) => { e.preventDefault(); void onSave(patch); onClose(); };
  const label = "text-sm font-medium text-ink";
  return (
    <div ref={ref} role="menu" aria-label={`Customize ${identity.name}`} style={{ left, top }} className="fixed z-50 flex w-[268px] flex-col gap-3 rounded-xl border border-hairline bg-surface p-3 shadow-lg">
      <form onSubmit={(e) => name.trim() && submit(e, { name: name.trim() })} className="flex flex-col gap-1.5">
        <label htmlFor="agent-menu-name" className={label}>Name</label>
        <Input id="agent-menu-name" value={name} maxLength={32} onChange={(e) => setName(e.target.value)} autoFocus />
      </form>
      <div className="flex flex-col gap-1.5">
        <span className={label}>Picture</span>
        <div className="grid grid-cols-5 gap-1">
          {Object.keys(AGENT_ICONS).map((k) => (
            <button key={k} type="button" aria-label={k} aria-pressed={identity.icon === k} onClick={() => { void onSave({ icon: k }); onClose(); }}
              className={cn("focus-ring tactile-control flex size-10 items-center justify-center rounded-lg text-icon hover:bg-board", identity.icon === k && "bg-board text-ink")}>
              <AgentIcon name={k} className="size-5" />
            </button>
          ))}
        </div>
      </div>
      <div className="flex flex-col gap-1.5">
        <span className={label}>How it talks</span>
        <div className="flex justify-between">
          {TONES.map(([id, text]) => (
            <button key={id} type="button" aria-pressed={identity.tone === id} onClick={() => { void onSave({ tone: id }); onClose(); }}
              className={cn("focus-ring tactile-control h-8 rounded-lg px-1.5 text-sm text-ink-2 hover:bg-board", identity.tone === id && "bg-board font-medium text-ink")}>{text}</button>
          ))}
        </div>
      </div>
      <form onSubmit={(e) => vibe.trim() && submit(e, { personality: vibe.trim() })} className="flex flex-col gap-1.5">
        <label htmlFor="agent-menu-vibe" className={label}>Personality</label>
        <Input id="agent-menu-vibe" value={vibe} maxLength={360} placeholder={identity.personality || "e.g. Short and direct"} onChange={(e) => setVibe(e.target.value)} />
      </form>
    </div>
  );
}
