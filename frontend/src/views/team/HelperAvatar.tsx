import { cn } from "@/lib/utils";
import { hueFor, inferRole, ROLE_META } from "./roles";

/** Initials on the helper's own tint, with its role glyph in the corner. */
export function HelperAvatar({ name, role, size = 30, working }: { name: string; role?: string; size?: number; working?: boolean }) {
  const hue = hueFor(name);
  const Icon = ROLE_META[inferRole(name, role)].icon;
  return (
    <span
      className={cn("relative inline-flex shrink-0 items-center justify-center rounded-full text-[12px] font-medium", working && "ring-2 ring-blue/40")}
      style={{ width: size, height: size, background: `hsl(${hue} 70% 92%)`, color: `hsl(${hue} 55% 28%)` }}
      aria-hidden="true"
    >
      {String(name || "?").slice(0, 2).toUpperCase()}
      <span className="absolute -bottom-0.5 -right-0.5 flex size-4 items-center justify-center rounded-full border border-hairline bg-surface text-icon">
        <Icon className="size-2.5 shrink-0" strokeWidth={1.75} />
      </span>
    </span>
  );
}
