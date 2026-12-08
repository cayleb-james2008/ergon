import { lazy, Suspense, useEffect, useRef, useState } from "react";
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

const APP_PAGE = /^\/api\/company\/apps\/([a-z0-9-]+)\//;

/** What a company app may ask of Ergon, and the one route each ask takes. The app is named by this frame, never by the page. */
function appCall(slug: string, draft: boolean, op: string, a: Record<string, unknown>) {
  const base = `/api/company/apps/${slug}`;
  const table = `${base}/t/${encodeURIComponent(String(a.table ?? ""))}`;
  const row = `${table}/${encodeURIComponent(String(a.id ?? ""))}`;
  switch (op) {
    case "me": return call(`${base}/me`);
    case "people": return call(`${base}/people`);
    case "list": return call(typeof a.have === "number" ? `${table}?have=${a.have}` : table);
    case "add": return call(table, { method: "POST", body: { rows: a.rows } });
    case "set": return call(row, { method: "PATCH", body: { set: a.fields } });
    case "remove": return call(row, { method: "DELETE" });
    // A preview before the yes tells nobody anything.
    case "notify": return draft ? Promise.resolve({ ok: true as const, data: { sent: 0 } }) : call(`${base}/notify`, { method: "POST", body: { text: a.text, to: a.to } });
    default: return Promise.resolve({ ok: false as const, error: "Ergon does not do that.", status: 400 });
  }
}

/** A company app: locked in (no network, no cookies, no way to reach another app) and handed who is using it and its tables through this window. */
function AppFrame({ name, url, slug, className }: { name: string; url: string; slug: string; className?: string }) {
  const frame = useRef<HTMLIFrameElement>(null);
  useEffect(() => {
    const draft = /[?&]draft=1/.test(url), preview = /preview$/.test(name);
    const onAsk = async (e: MessageEvent) => {
      const win = frame.current?.contentWindow;
      const m = e.data as { ergonApp?: number; id?: number; op?: string; args?: Record<string, unknown> } | null;
      if (!win || e.source !== win || m?.ergonApp !== 1) return;
      const a = m.args ?? {};
      // A thumbnail is a snapshot: it reads each table once and never polls.
      const snap = preview && m.op === "list" && typeof a.have === "number";
      const r = snap ? { ok: true as const, data: { rev: a.have, same: true } } : await appCall(slug, draft, String(m.op), a);
      win.postMessage({ ergonApp: 1, id: m.id, ok: r.ok, data: r.ok ? r.data : undefined, error: r.ok ? undefined : r.error || "That did not work." }, "*");
    };
    window.addEventListener("message", onAsk);
    return () => window.removeEventListener("message", onAsk);
  }, [slug, url, name]);
  return <iframe ref={frame} title={name} src={url} sandbox="allow-scripts allow-forms" className={className ?? "h-[70vh] w-full rounded-xl border border-hairline bg-surface"} />;
}

/** A company app shown inside Ergon, with Ergon's look added when the page can be read. */
export function ToolFrame({ name, url, className }: { name: string; url: string; className?: string }) {
  const tool = useStyledTool(url);
  if (url === "/ergon/office-desk") return <div className={className}><OfficeDesk /></div>;
  const app = APP_PAGE.exec(url);
  if (app) return <AppFrame name={name} url={url} slug={app[1]} className={className} />;
  if (!tool.ready) return null;
  const mode = tool.doc !== null
    ? { srcDoc: tool.doc, sandbox: "allow-scripts allow-forms allow-popups" }
    : { src: url, sandbox: "allow-scripts allow-forms allow-same-origin allow-popups" };
  return <iframe title={name} {...mode} className={className ?? "h-[70vh] w-full rounded-xl border border-hairline bg-surface"} />;
}
