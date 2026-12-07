import { useEffect, useState, type ReactNode } from "react";
import { Download, FileCode, FileSpreadsheet, FileText, LoaderCircle } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { FocusSheet } from "@/chrome/FocusSheet";
import { Tag } from "@/parts";
import { call, type WorkspaceFile, type WorkspaceFileContent } from "@/lib/api";
import { parseDelimited } from "@/lib/tableParse";

function FileIcon({ ext }: { ext?: string }) {
  const e = String(ext ?? "").toLowerCase();
  if (e === "csv" || e === "tsv" || e === "xlsx") {
    return <FileSpreadsheet className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />;
  }
  if (e === "ts" || e === "tsx" || e === "json" || e === "rs") {
    return <FileCode className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />;
  }
  return <FileText className="size-4 shrink-0 text-icon" strokeWidth={1.5} aria-hidden="true" />;
}

export function FilePreviewTrigger({
  file,
  collapsed,
  company,
  row,
}: {
  file: WorkspaceFile;
  collapsed?: boolean;
  /** A file from the company files library instead of this person's workspace. */
  company?: boolean;
  /** The list row to show instead of the plain one. */
  row?: ReactNode;
}) {
  const api = company ? "/api/company/files/content" : "/api/files/content";
  const [content, setContent] = useState<WorkspaceFileContent | null>(null);
  const [loading, setLoading] = useState(false);

  const load = async () => {
    setLoading(true);
    const r = await call<WorkspaceFileContent>(
      `${api}?path=${encodeURIComponent(file.path)}`
    );
    setLoading(false);
    if (r.ok) setContent(r.data);
  };

  useEffect(() => {
    setContent(null);
  }, [file.path]);

  const extLower = String(file.ext ?? "").toLowerCase();
  const displayName = file.name || file.path;
  const isCsv = extLower === "csv" || extLower === "tsv";
  const rows =
    isCsv && content?.content
      ? parseDelimited(content.content, extLower === "tsv" ? "\t" : ",")
      : [];

  return (
    <FocusSheet
      thing={`file:${file.path}`}
      triggerLabel={displayName}
      onOpen={() => void load()}
      trigger={
        row ?? <span className="flex h-8 w-full items-center gap-2 rounded-lg px-2 text-sm text-ink-2 transition-colors duration-(--dur-press) ease-(--ease-house) hover:bg-board hover:text-ink">
          <FileIcon ext={file.ext} />
          {!collapsed && <span className="min-w-0 flex-1 truncate">{displayName}</span>}
        </span>
      }
      body={(s) => (
        <div className="flex flex-col gap-4">
          <div className="flex items-start justify-between gap-3">
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <Tag k="mint">{extLower || "file"}</Tag>
                {content?.sha256 && (
                  <span className="font-mono text-xs text-ink-3">
                    {content.sha256.slice(0, 12)}
                  </span>
                )}
              </div>
              <s.Title className="mt-1.5 truncate text-title font-medium text-ink">
                {displayName}
              </s.Title>
              <s.Sub className="truncate font-mono text-xs text-ink-3">{file.path}</s.Sub>
            </div>
            <s.Close />
          </div>

          {loading ? (
            <div className="flex items-center gap-2 py-8 text-sm text-ink-2">
              <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" strokeWidth={1.5} aria-hidden="true" />
              <span>Loading file preview...</span>
            </div>
          ) : rows.length > 1 ? (
            <div className="overflow-x-auto rounded-lg border border-hairline">
              <Table>
                <TableHeader>
                  <TableRow>
                    {rows[0].map((col, idx) => (
                      <TableHead key={idx} className="text-xs font-medium text-ink-3">
                        {col}
                      </TableHead>
                    ))}
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {rows.slice(1, 30).map((r, rIdx) => (
                    <TableRow key={rIdx}>
                      {r.map((cell, cIdx) => (
                        <TableCell key={cIdx}>{cell}</TableCell>
                      ))}
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </div>
          ) : (
            <pre className="max-h-96 overflow-auto rounded-lg border border-hairline bg-board p-3.5 font-mono text-xs text-ink whitespace-pre-wrap">
              {content?.content || "Preview unavailable. Download the file to open it locally."}
            </pre>
          )}
        </div>
      )}
      footer={(s) => (
        <div className="flex items-center justify-between gap-2">
          <a
            href={`${api}?path=${encodeURIComponent(file.path)}&download=1`}
            download={file.name}
            className="inline-flex h-8 items-center gap-1.5 rounded-lg border border-input bg-surface px-3 text-sm font-medium text-ink hover:bg-board"
          >
            <Download className="size-3.5 text-icon" strokeWidth={1.5} aria-hidden="true" />
            Download file
          </a>
          <Button variant="outline" size="sm" onClick={() => void load()}>
            Refresh
          </Button>
          <s.Close />
        </div>
      )}
    />
  );
}
