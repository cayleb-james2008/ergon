import { FocusSheet } from "@/chrome/FocusSheet";
import type { InteractiveArtifactPayload } from "@/lib/api";

/** A page an agent published: opens inside Ergon, never in a new browser tab. */
export function PublishedLinks({ page }: { page: InteractiveArtifactPayload }) {
  const title = page.title || "Page";
  return (
    <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-hairline bg-board px-3 py-2 text-sm">
      <span className="font-medium text-ink">Interactive page ready</span>
      <div className="flex flex-wrap items-center gap-3">
        <FocusSheet
          thing={`page:${page.id}`}
          triggerLabel="Open page"
          trigger={<span className="font-medium text-blue hover:underline">Open page</span>}
          body={(s) => (
            <div className="flex h-[70vh] flex-col gap-3">
              <div className="flex items-center justify-between gap-3">
                <s.Title className="min-w-0 truncate text-title font-medium text-ink">{title}</s.Title>
                <s.Close />
              </div>
              <iframe title={title} src={page.live_url} sandbox="" className="min-h-0 w-full flex-1 rounded-lg border border-hairline bg-surface" />
            </div>
          )}
        />
        <a href={page.markdown_url} download className="text-ink-2 hover:text-ink hover:underline">Markdown copy</a>
      </div>
    </div>
  );
}
