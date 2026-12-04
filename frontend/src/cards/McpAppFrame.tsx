import { AppWindow } from "lucide-react";

/** Sandboxed MCP App iframe surface (strictly sandbox="allow-scripts"). */
export function McpAppFrame({ url, title }: { url: string; title?: string }) {
  return (
    <section
      aria-label={title || "Interactive app output"}
      className="overflow-hidden rounded-lg border border-hairline bg-surface shadow-card"
    >
      <div className="flex items-center justify-between border-b border-hairline bg-board px-3 py-2">
        <span className="inline-flex items-center gap-2 text-xs font-medium text-ink-2">
          <AppWindow className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
          <span>{title || "Interactive app"}</span>
        </span>
        <span className="font-mono text-xs text-ink-3">sandbox</span>
      </div>
      <iframe
        src={url}
        title={title || "Interactive MCP App"}
        sandbox="allow-scripts"
        className="h-72 w-full border-0 bg-surface"
      />
    </section>
  );
}
