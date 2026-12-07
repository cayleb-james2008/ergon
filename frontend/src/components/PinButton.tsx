import { Pin as PinIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { usePins, type Pin } from "@/lib/pins";
import { cn } from "@/lib/utils";

/** Pin or unpin something to the sidebar, from the item itself. */
export function PinButton({ pin, user }: { pin: Pin; user?: string }) {
  const { isPinned, toggle } = usePins(user);
  const on = isPinned(pin);
  return (
    <Button variant="ghost" size="sm" aria-pressed={on} aria-label={`${on ? "Unpin" : "Pin"} ${pin.name} ${on ? "from" : "to"} the sidebar`} onClick={() => toggle(pin)}>
      <PinIcon className={cn("size-4", on ? "fill-current text-ink" : "text-icon")} strokeWidth={1.75} aria-hidden="true" />
    </Button>
  );
}
