import { lazy, Suspense, useEffect, useState } from "react";
import { useStyledTool } from "@/lib/toolFrame";
import { call } from "@/lib/api";

const DeskView = lazy(() => import("@/views/DeskView").then((m) => ({ default: m.DeskView })));

/** The office desk is a company app that ships in a company's preset, not part of every Ergon: its address is "/ergon/office-desk". */
function OfficeDesk() {
  const [admin, setAdmin] = useState(false);
  useEffect(() => void call<{ local_admin?: boolean; user?: { role?: string } | null }>("/api/auth/me").then((r) => setAdmin(r.ok && (r.data.user?.role === "admin" || r.data.local_admin === true))), []);
  return (
    <div className="h-full min-h-0 overflow-y-auto p-3">
      <Suspense fallback={null}><DeskView isAdmin={admin} /></Suspense>
    </div>
  );
}

/** A company app shown inside Ergon, with Ergon's look added when the page can be read. */
export function ToolFrame({ name, url, className }: { name: string; url: string; className?: string }) {
  const tool = useStyledTool(url);
  if (url === "/ergon/office-desk") return <div className={className}><OfficeDesk /></div>;
  if (!tool.ready) return null;
  const mode = tool.doc !== null
    ? { srcDoc: tool.doc, sandbox: "allow-scripts allow-forms allow-popups" }
    : { src: url, sandbox: "allow-scripts allow-forms allow-same-origin allow-popups" };
  return <iframe title={name} {...mode} className={className ?? "h-[70vh] w-full rounded-xl border border-hairline bg-surface"} />;
}
