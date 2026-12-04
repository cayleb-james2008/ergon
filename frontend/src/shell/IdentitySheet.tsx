import { useEffect, useRef, useState, type FormEvent } from "react";
import { RefreshCw, X } from "lucide-react";
import { Drawer, VaulSideDrawer } from "@/chrome/FocusSheet";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Pill } from "@/components/kibo-ui/pill";
import { attachUserInvalidAriaSync } from "@/lib/formValidation";
import type { AgentIdentity } from "@/lib/v050";

const TONES: Array<{ id: string; label: string; hint: string }> = [
  { id: "warm", label: "Warm", hint: "Approachable & encouraging" },
  { id: "crisp", label: "Crisp", hint: "Concise & structured" },
  { id: "playful", label: "Playful", hint: "Upbeat & inventive" },
  { id: "analytical", label: "Analytical", hint: "Exact & evidence-first" },
];

export function IdentitySheet({
  open,
  onOpenChange,
  identity,
  onSave,
  onReroll,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  identity: AgentIdentity;
  onSave: (patch: {
    name?: string;
    tagline?: string;
    personality?: string;
    traits?: string[];
    tone?: string;
    greeting?: string;
  }) => Promise<AgentIdentity | null>;
  onReroll: () => Promise<AgentIdentity | null>;
}) {
  const formRef = useRef<HTMLFormElement>(null);
  const nameInputRef = useRef<HTMLInputElement>(null);

  const [name, setName] = useState(identity.name);
  const [tagline, setTagline] = useState(identity.tagline);
  const [tone, setTone] = useState(identity.tone || "warm");
  const [personality, setPersonality] = useState(identity.personality);
  const [traitsText, setTraitsText] = useState(identity.traits.join(", "));
  const [nameErr, setNameErr] = useState("");
  const [saving, setSaving] = useState(false);
  const [rerolling, setRerolling] = useState(false);

  const syncFromIdentity = (src: AgentIdentity) => {
    setName(src.name);
    setTagline(src.tagline);
    setTone(src.tone || "warm");
    setPersonality(src.personality);
    setTraitsText(src.traits.join(", "));
    setNameErr("");
  };

  useEffect(() => {
    if (open) syncFromIdentity(identity);
  }, [open, identity]);

  useEffect(() => {
    if (!open) return;
    return attachUserInvalidAriaSync(formRef.current);
  }, [open]);

  const validateNameValue = (raw: string): string => {
    const trimmed = raw.trim();
    if (!trimmed) return "Give your companion a name (1–32 characters).";
    const low = trimmed.toLowerCase();
    if (low === "rune") {
      return `The name "${trimmed}" is reserved.`;
    }
    return "";
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const err = validateNameValue(name);
    if (nameInputRef.current) {
      nameInputRef.current.setCustomValidity(err);
    }
    if (err || (formRef.current && !formRef.current.checkValidity())) {
      setNameErr(err || "Check the highlighted field before saving.");
      nameInputRef.current?.focus();
      formRef.current?.reportValidity();
      return;
    }

    const traits = traitsText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean)
      .slice(0, 6);

    setSaving(true);
    const saved = await onSave({
      name: name.trim(),
      tagline: tagline.trim(),
      tone: tone.trim() || "warm",
      personality: personality.trim(),
      traits,
    });
    setSaving(false);
    if (saved) {
      onOpenChange(false);
    }
  };

  const handleReroll = async () => {
    setRerolling(true);
    const next = await onReroll();
    setRerolling(false);
    if (next) {
      syncFromIdentity(next);
    }
  };

  const sourceLabel =
    identity.named_by === "user"
      ? "Named by you"
      : identity.named_by === "agent"
        ? "Self-named in chat"
        : "Starter companion";

  return (
    <VaulSideDrawer open={open} onOpenChange={onOpenChange} side="right">
      <div className="flex h-full min-h-0 flex-col">
        <div className="flex items-start justify-between gap-3 border-b border-hairline px-5 py-4">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <Drawer.Title className="text-title font-medium text-ink">
                Customize {identity.name}
              </Drawer.Title>
              <Pill className="h-5 px-2 text-xs text-ink-2">{sourceLabel}</Pill>
            </div>
            <Drawer.Description className="mt-1 text-sm text-ink-2">
              Name your long-running companion and tune their vibe, or let them evolve naturally in chat.
            </Drawer.Description>
          </div>
          <Drawer.Close asChild>
            <Button variant="ghost" size="icon-sm" aria-label="Close">
              <X className="size-4" strokeWidth={1.5} aria-hidden="true" />
            </Button>
          </Drawer.Close>
        </div>

        <form
          ref={formRef}
          method="post"
          action="/api/identity"
          noValidate
          aria-label={`Customize ${identity.name}`}
          onSubmit={(e) => void handleSubmit(e)}
          className="flex min-h-0 flex-1 flex-col justify-between overflow-y-auto px-5 py-4"
        >
          <div className="flex flex-col gap-4">
            <div className="field-group flex flex-col gap-1.5">
              <label htmlFor="companion-name" className="text-xs font-medium text-ink">
                Name <span aria-hidden="true">*</span>
              </label>
              <Input
                ref={nameInputRef}
                id="companion-name"
                name="name"
                type="text"
                required
                minLength={1}
                maxLength={32}
                enterKeyHint="next"
                autoComplete="nickname"
                data-error="companion-name-error"
                aria-invalid={nameErr ? "true" : "false"}
                aria-describedby="companion-name-help companion-name-error"
                value={name}
                onChange={(e) => {
                  const val = e.target.value;
                  setName(val);
                  if (nameErr) {
                    setNameErr("");
                    e.target.setCustomValidity("");
                  }
                }}
                onBlur={() => {
                  const err = validateNameValue(name);
                  setNameErr(err);
                  nameInputRef.current?.setCustomValidity(err);
                }}
                placeholder="e.g. Wren, Milo, Ada"
                className="min-h-11"
              />
              <span id="companion-name-help" className="text-xs text-ink-2">
                Up to 32 characters. Once you set a name, {name.trim() || identity.name} keeps it unless you ask for a rename.
              </span>
              {nameErr && (
                <span id="companion-name-error" role="status" aria-live="polite" className="text-xs text-danger">
                  {nameErr}
                </span>
              )}
            </div>

            <div className="field-group flex flex-col gap-1.5">
              <label htmlFor="companion-tagline" className="text-xs font-medium text-ink">
                Short role or vibe
              </label>
              <Input
                id="companion-tagline"
                name="tagline"
                type="text"
                maxLength={80}
                enterKeyHint="next"
                aria-describedby="companion-tagline-help"
                value={tagline}
                onChange={(e) => setTagline(e.target.value)}
                placeholder="e.g. Crisp operations & research partner"
                className="min-h-11"
              />
              <span id="companion-tagline-help" className="text-xs text-ink-2">
                Shown subtly below {name.trim() || identity.name} in the sidebar.
              </span>
            </div>

            <fieldset className="flex flex-col gap-2">
              <legend className="text-xs font-medium text-ink">Conversation tone</legend>
              <div className="grid gap-2 sm:grid-cols-2">
                {TONES.map((opt) => {
                  const radioId = `companion-tone-${opt.id}`;
                  const checked = tone.toLowerCase() === opt.id;
                  return (
                    <label
                      key={opt.id}
                      htmlFor={radioId}
                      className="flex min-h-12 cursor-pointer items-start gap-2.5 rounded-lg border border-hairline bg-board px-3 py-2 text-left transition-colors hover:bg-track"
                    >
                      <input
                        id={radioId}
                        type="radio"
                        name="tone"
                        value={opt.id}
                        checked={checked}
                        onChange={() => setTone(opt.id)}
                        className="mt-0.5 size-4 accent-blue"
                      />
                      <span className="flex min-w-0 flex-col">
                        <span className="text-sm font-medium text-ink">{opt.label}</span>
                        <span className="text-xs text-ink-2">{opt.hint}</span>
                      </span>
                    </label>
                  );
                })}
              </div>
            </fieldset>

            <div className="field-group flex flex-col gap-1.5">
              <label htmlFor="companion-personality" className="text-xs font-medium text-ink">
                Personality notes
              </label>
              <Textarea
                id="companion-personality"
                name="personality"
                rows={3}
                maxLength={360}
                aria-describedby="companion-personality-help"
                value={personality}
                onChange={(e) => setPersonality(e.target.value)}
                placeholder="Describe how they think, communicate, and handle tasks with you."
              />
              <span id="companion-personality-help" className="text-xs text-ink-2">
                Shapes every reply and updates automatically as you teach them in chat.
              </span>
            </div>

            <div className="field-group flex flex-col gap-1.5">
              <label htmlFor="companion-traits" className="text-xs font-medium text-ink">
                Traits
              </label>
              <Input
                id="companion-traits"
                name="traits"
                type="text"
                maxLength={160}
                enterKeyHint="done"
                aria-describedby="companion-traits-help"
                value={traitsText}
                onChange={(e) => setTraitsText(e.target.value)}
                placeholder="Structured, Plainspoken, Evidence-first"
                className="min-h-11"
              />
              <span id="companion-traits-help" className="text-xs text-ink-2">
                Comma-separated, up to 6 traits.
              </span>
            </div>
          </div>

          <div className="mt-5 flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-3">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={saving || rerolling}
              onClick={() => void handleReroll()}
            >
              <RefreshCw className="size-3.5" strokeWidth={1.5} aria-hidden="true" />
              {rerolling ? "Trying new starter…" : "Try a fresh personality"}
            </Button>

            <div className="flex items-center gap-2">
              <Button type="button" variant="outline" size="sm" onClick={() => onOpenChange(false)}>
                Cancel
              </Button>
              <Button type="submit" size="sm" disabled={saving || rerolling}>
                {saving ? "Saving…" : "Save companion"}
              </Button>
            </div>
          </div>
        </form>
      </div>
    </VaulSideDrawer>
  );
}
