import { useState } from "react";
import { Download, File, FileSpreadsheet, FileText, Image as ImageIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { kindOf } from "./kinds";

const NAMES: Record<string, string> = { docx: "Word document", doc: "Word document", xlsx: "Excel workbook", xls: "Excel workbook", pdf: "PDF", pptx: "PowerPoint deck", ppt: "PowerPoint deck", dwg: "Drawing", zip: "Compressed folder", mp3: "Audio", mp4: "Video", mov: "Video" };

/** A picture shown in the page. */
export function CanvasPicture({ src, name }: { src: string; name: string }) {
  const [broken, setBroken] = useState(false);
  if (broken) return <p className="rounded-lg bg-board px-4 py-3 text-sm text-ink-2">This picture cannot be shown here. Download it to open it.</p>;
  return (
    <div className="flex min-h-48 items-center justify-center rounded-lg border border-hairline bg-board p-4">
      <img src={src} alt={name} onError={() => setBroken(true)} className="max-h-[70vh] max-w-full rounded-sm bg-surface object-contain shadow-card" />
    </div>
  );
}

/** A kind of file the page cannot draw: what it is, and the ways to open it. */
export function Elsewhere({ path, size, href, computer }: { path: string; size: string; href: string; computer?: string }) {
  const e = path.split(".").pop()?.toLowerCase() ?? "";
  const Icon = /^xlsx?$/.test(e) ? FileSpreadsheet : kindOf(path) === "picture" ? ImageIcon : /^docx?$|^pdf$/.test(e) ? FileText : File;
  return (
    <div className="mx-auto flex max-w-sm flex-col items-center gap-3 rounded-lg border border-hairline bg-surface px-6 py-10 text-center">
      <Icon className="size-10 text-icon" strokeWidth={1.5} aria-hidden="true" />
      <div className="min-w-0 max-w-full">
        <p className="truncate text-ui font-medium text-ink">{path.split("/").pop()}</p>
        <p className="text-sm text-ink-2">{NAMES[e] ?? "File"} · {size}</p>
      </div>
      <p className="text-sm text-ink-2">This kind of file is not drawn here. {computer ? `Open it on ${computer}, or download` : "Download"} it to read it.</p>
      <Button variant="outline" size="sm" render={<a href={href} download={path.split("/").pop()} />}><Download className="size-4 text-icon" strokeWidth={1.75} aria-hidden="true" />Download</Button>
    </div>
  );
}
