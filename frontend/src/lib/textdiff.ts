/** What stayed, what is new and what went, between two versions of the same words. */
export type Mark = "same" | "add" | "del";
export type Part = { mark: Mark; text: string };

const part = (mark: Mark) => (text: string): Part => ({ mark, text });
const [same, add, del] = [part("same"), part("add"), part("del")];
// shortcut: a table of lengths, so a difference between two very long runs (over 4 million pairs) shows as all removed then all added; upgrade to Myers if that ever shows.
const MAX_PAIRS = 4_000_000;

/** Longest common subsequence of two lists, between the part they share at the start and at the end. */
export function diffSeq(a: string[], b: string[]): Part[] {
  let s = 0;
  while (s < a.length && s < b.length && a[s] === b[s]) s++;
  let ea = a.length, eb = b.length;
  while (ea > s && eb > s && a[ea - 1] === b[eb - 1]) { ea--; eb--; }
  const [x, y] = [a.slice(s, ea), b.slice(s, eb)];
  const mid = ((): Part[] => {
    const [n, m] = [x.length, y.length];
    if (!n) return y.map(add);
    if (!m) return x.map(del);
    if (n * m > MAX_PAIRS) return [...x.map(del), ...y.map(add)];
    const w = m + 1;
    const t = new Uint32Array((n + 1) * w);
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) t[i * w + j] = x[i] === y[j] ? t[(i + 1) * w + j + 1] + 1 : Math.max(t[(i + 1) * w + j], t[i * w + j + 1]);
    const out: Part[] = [];
    let i = 0, j = 0;
    while (i < n && j < m) {
      if (x[i] === y[j]) { out.push(same(x[i])); i++; j++; }
      else if (t[(i + 1) * w + j] >= t[i * w + j + 1]) out.push(del(x[i++]));
      else out.push(add(y[j++]));
    }
    while (i < n) out.push(del(x[i++]));
    while (j < m) out.push(add(y[j++]));
    return out;
  })();
  return [...a.slice(0, s).map(same), ...mid, ...a.slice(ea).map(same)];
}

/** Line by line. */
export const diffLines = (before: string, after: string): Part[] => diffSeq(before.split("\n"), after.split("\n"));

/** Word by word (spaces stay with the words), neighbours of one mark joined: what a person reads as one edit. */
export function diffWords(before: string, after: string): Part[] {
  const out: Part[] = [];
  for (const p of diffSeq(before.split(/(\s+)/), after.split(/(\s+)/))) {
    const last = out[out.length - 1];
    if (last?.mark === p.mark) last.text += p.text;
    else out.push({ ...p });
  }
  return out;
}

/** A run of removed lines followed by as many added lines is one edit of each line; anything else stays removed and added. */
export type Edit = { mark: "same" | "add" | "del"; text: string } | { mark: "edit"; before: string; after: string };
export function pairEdits(parts: Part[]): Edit[] {
  const out: Edit[] = [];
  for (let i = 0; i < parts.length; ) {
    if (parts[i].mark !== "del") { out.push(parts[i++]); continue; }
    let j = i;
    while (j < parts.length && parts[j].mark === "del") j++;
    let k = j;
    while (k < parts.length && parts[k].mark === "add") k++;
    const [dels, adds] = [parts.slice(i, j), parts.slice(j, k)];
    if (dels.length === adds.length) dels.forEach((d, n) => out.push({ mark: "edit", before: d.text, after: adds[n].text }));
    else out.push(...dels, ...adds);
    i = k;
  }
  return out;
}
