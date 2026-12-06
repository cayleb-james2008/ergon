import { useEffect, useState } from "react";
import { Mail } from "lucide-react";
import { FocusSheet } from "@/chrome/FocusSheet";
import { DeskView } from "@/views/DeskView";
import { call } from "@/lib/api";
import { cn } from "@/lib/utils";

/** Sidebar entry for the office desk. Appears only once a company has set the desk up. */
export function DeskSheet({ collapsed, isAdmin, closeMenu }: { collapsed?: boolean; isAdmin: boolean; closeMenu?: () => void }) {
  const [ready, setReady] = useState(false);
  useEffect(() => void call<{ employees: unknown[] }>("/api/desk/directory").then((r) => setReady(r.ok && r.data.employees.length > 0)), []);
  if (!ready) return null;
  return (
    <FocusSheet
      thing="desk"
      closeMenu={closeMenu}
      triggerLabel="Office desk"
      trigger={
        <span className={cn("flex h-9 w-full items-center gap-2.5 rounded-lg px-2.5 text-sm font-medium text-ink-2 transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-board hover:text-ink active:bg-track", collapsed && "justify-center px-0")}>
          <Mail className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />
          {!collapsed && <span>Office desk</span>}
        </span>
      }
      contentClassName="max-w-3xl"
      body={(s) => (
        <div className="flex flex-col gap-4">
          <div className="flex items-start justify-end gap-3">
            <s.Title className="sr-only">Office desk</s.Title>
            <s.Desc className="sr-only">Company mail and customer estimates.</s.Desc>
            <s.Close />
          </div>
          <DeskView isAdmin={isAdmin} />
        </div>
      )}
    />
  );
}
