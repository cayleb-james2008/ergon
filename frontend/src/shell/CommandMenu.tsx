import { Activity, FileText, LifeBuoy, MessageSquare, Pencil, Settings, ShieldCheck, SlidersHorizontal } from "lucide-react";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { openThing } from "@/chrome/FocusSheet";
import type { WorkspaceFile } from "@/lib/api";
import { scrubUserText, type SwarmSummary } from "@/lib/v050";
import type { AppFace, UiMode } from "@/state/useErgonState";

export function CommandMenu({
  open,
  onOpenChange,
  agentName = "Companion",
  uiMode,
  showManage,
  tasks,
  files,
  onNavigate,
  onOpenSwarm,
  onOpenInspector,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  agentName?: string;
  uiMode: UiMode;
  showManage: boolean;
  tasks: SwarmSummary[];
  files: WorkspaceFile[];
  onNavigate: (face: AppFace) => void;
  onOpenSwarm: (swarmId: string) => void;
  onOpenInspector: () => void;
}) {
  const run = (fn: () => void) => {
    onOpenChange(false);
    fn();
  };

  return (
    <CommandDialog
      open={open}
      onOpenChange={onOpenChange}
    >
      <CommandInput placeholder="Search tasks, files, or jump to a view..." />
      <CommandList>
        <CommandEmpty>No matching tasks or commands found.</CommandEmpty>

        <CommandGroup heading="Workspace">
          <CommandItem onSelect={() => run(() => onNavigate("chat"))}>
            <MessageSquare className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>Open {agentName} chat</span>
          </CommandItem>
          <CommandItem onSelect={() => run(() => openThing("identity"))}>
            <Pencil className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>Name or customize {agentName}</span>
          </CommandItem>
          <CommandItem onSelect={() => run(() => onNavigate("live"))}>
            <Activity className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>Open Live View</span>
          </CommandItem>
          {showManage && (
            <CommandItem onSelect={() => run(() => onNavigate("manage"))}>
              <ShieldCheck className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <span>Open Management</span>
            </CommandItem>
          )}
          {uiMode === "advanced" && (
            <CommandItem onSelect={() => run(onOpenInspector)}>
              <SlidersHorizontal className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
              <span>Open Inspector &amp; Harness</span>
            </CommandItem>
          )}
          <CommandItem onSelect={() => run(() => openThing("help"))}>
            <LifeBuoy className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>Need help (IT ticket)</span>
          </CommandItem>
          <CommandItem onSelect={() => run(() => openThing("settings"))}>
            <Settings className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
            <span>Settings</span>
          </CommandItem>
        </CommandGroup>

        {tasks.length > 0 && (
          <CommandGroup heading="Tasks">
            {tasks.slice(0, 6).map((t) => (
              <CommandItem key={t.id} onSelect={() => run(() => onOpenSwarm(t.id))}>
                <Activity className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <span>{scrubUserText(t.title) || t.id}</span>
              </CommandItem>
            ))}
          </CommandGroup>
        )}

        {files.length > 0 && (
          <CommandGroup heading="Files">
            {files.slice(0, 6).map((f) => (
              <CommandItem key={f.path} onSelect={() => run(() => openThing(`file:${f.path}`))}>
                <FileText className="size-4 text-icon" strokeWidth={1.5} aria-hidden="true" />
                <span>{f.name || f.path}</span>
              </CommandItem>
            ))}
          </CommandGroup>
        )}
      </CommandList>
    </CommandDialog>
  );
}
