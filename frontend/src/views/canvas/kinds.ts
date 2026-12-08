/** What kind of work a file is, so the middle of a space can treat it the way people expect. */
export type Kind = "doc" | "sheet" | "code" | "picture" | "other";

const ext = (path: string) => path.split(".").pop()?.toLowerCase() ?? "";
const CODE = new Set(["json", "js", "mjs", "ts", "tsx", "jsx", "py", "rs", "go", "java", "c", "h", "cpp", "cs", "rb", "php", "sh", "ps1", "bat", "sql", "yaml", "yml", "toml", "ini", "xml", "html", "htm", "css", "log", "conf"]);
const PICTURE = new Set(["png", "jpg", "jpeg", "gif", "webp", "svg"]);

export const kindOf = (path: string): Kind => {
  const e = ext(path);
  if (e === "csv" || e === "tsv" || e === "xlsx") return "sheet";
  if (e === "docx") return "doc"; // the server turns Word and Excel files into words (`words=1`)
  if (CODE.has(e)) return "code";
  if (PICTURE.has(e)) return "picture";
  if (/^(dwg|pdf|zip|xls|doc|pptx?|mp[34]|mov|exe|bin|dll)$/.test(e)) return "other";
  return "doc"; // .md, .txt and anything without a known kind that turns out to be plain words
};

/** Words are fetched and shown for these (zipped Word and Excel files are bigger than the words in them); pictures are shown by the browser; the rest is a card. */
export const showable = (path: string, size: number) => {
  const k = kindOf(path);
  return k === "picture" || (k !== "other" && size <= (/\.(docx|xlsx)$/i.test(path) ? 5_000_000 : 200_000));
};

/** Comma (or tab) separated rows, quotes and all. */
export function parseTable(text: string, path: string): string[][] {
  const sep = ext(path) === "tsv" ? "\t" : ",";
  const rows: string[][] = [];
  let row: string[] = [], cell = "", quoted = false;
  const end = () => { row.push(cell); cell = ""; };
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') { cell += '"'; i++; }
      else if (c === '"') quoted = false;
      else cell += c;
    } else if (c === '"') quoted = true;
    else if (c === sep) end();
    else if (c === "\n" || c === "\r") {
      if (c === "\r" && text[i + 1] === "\n") i++;
      end(); rows.push(row); row = [];
    } else cell += c;
  }
  if (cell || row.length) { end(); rows.push(row); }
  return rows;
}

/** The headings of a document, in order, for the outline. */
export const headingsOf = (text: string) =>
  text.split("\n").map((l, line) => ({ line, m: l.match(/^(#{1,3})\s+(.+?)\s*#*\s*$/) })).filter((h) => h.m).map((h) => ({ line: h.line, level: h.m![1].length, title: h.m![2] }));

export const kb = (n: number) => (n < 1024 ? `${n} B` : n < 1048576 ? `${Math.round(n / 1024)} KB` : `${(n / 1048576).toFixed(1)} MB`);
