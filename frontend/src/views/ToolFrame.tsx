import { useStyledTool } from "@/lib/toolFrame";

/** A company app shown inside Ergon, with Ergon's look added when the page can be read. */
export function ToolFrame({ name, url, className }: { name: string; url: string; className?: string }) {
  const tool = useStyledTool(url);
  if (!tool.ready) return null;
  const mode = tool.doc !== null
    ? { srcDoc: tool.doc, sandbox: "allow-scripts allow-forms allow-popups" }
    : { src: url, sandbox: "allow-scripts allow-forms allow-same-origin allow-popups" };
  return <iframe title={name} {...mode} className={className ?? "h-[70vh] w-full rounded-xl border border-hairline bg-surface"} />;
}
