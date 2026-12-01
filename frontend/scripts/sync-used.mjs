// sync-used.mjs: copies the UI library parts this app imports into frontend/vendor/ui,
// follows both @/ and relative imports of every copied part, and writes vendor/ui/MANIFEST.md.
// Run after adding or removing a part import: npm run sync-used
import fs from "node:fs";
import path from "node:path";
const root = path.resolve(import.meta.dirname, "..");
const used = path.resolve(root, "vendor/ui");
const UI_STARTER = process.env.UI_STARTER_SRC || "";
const exts = ["", ".tsx", ".ts", "/index.tsx", "/index.ts"];
const LIB = [
  [/components\/ui\/(texture-button|expandable)/, "Cult UI (cult-ui.com)", "MIT"],
  [/components\/kibo-ui\//, "Kibo UI (kibo-ui.com)", "MIT"],
  [/components\/(SparkChart|Tracker|ProgressCircle|BarList|CategoryBar|Tooltip)\/|utils\/cx/, "Tremor Raw (tremor.so)", "Apache-2.0"],
  [/components\/ui\/(morphing-dialog|animated-background|animated-group|sliding-number|text-morph|text-shimmer|border-trail|spotlight|magnetic|in-view|scroll-progress|transition-panel|dock|dynamic-island)/, "Motion Primitives (motion-primitives.com)", "MIT"],
  [/components\/ui\/(button|spinner|input-group|input|textarea|kbd|tabs|segmented-control|badge|avatar|table|tooltip)/, "COSS UI (coss.com/ui)", "MIT"],
  [/components\/ui\//, "shadcn/ui on Radix UI primitives", "MIT"],
  [/(lib|motion|hooks)/, "UI presets (shared starter)", "MIT"],
];
const lib = (rel) => LIB.find(([re]) => re.test(rel)) || [null, "Shared UI starter", "MIT"];
const find = (base, id) => { for (const e of exts) { const p = path.join(base, id + e); if (fs.existsSync(p) && fs.statSync(p).isFile()) return p; } return null; };
const seen = new Map();
const queue = [];
const walkSrc = (d) => fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walkSrc(path.join(d, e.name)) : /\.(tsx?|css)$/.test(e.name) ? [path.join(d, e.name)] : []));
const importsOf = (file) => [...fs.readFileSync(file, "utf8").matchAll(/(?:from|import)\s+["']([^"']+)["']/g)].map((m) => m[1]);

for (const f of walkSrc(path.join(root, "src"))) {
  for (const spec of importsOf(f)) {
    if (spec.startsWith("@/") && !find(path.join(root, "src"), spec.slice(2))) queue.push([spec.slice(2), path.relative(root, f)]);
  }
}
if (!UI_STARTER) {
  console.error("Set UI_STARTER_SRC to the local UI component starter src directory.");
  process.exit(1);
}
while (queue.length) {
  const [id, by] = queue.shift();
  const src = find(UI_STARTER, id);
  if (!src) { console.error(`NOT FOUND in UI_STARTER_SRC: @/${id} (imported by ${by})`); process.exitCode = 1; continue; }
  const rel = path.relative(UI_STARTER, src);
  if (seen.has(rel)) { seen.get(rel).add(by); continue; }
  seen.set(rel, new Set([by]));
  const dest = path.join(used, rel);
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  const local = fs.existsSync(path.join(used, "LOCAL-EDITS.md")) ? fs.readFileSync(path.join(used, "LOCAL-EDITS.md"), "utf8") : "";
  if (!(fs.existsSync(dest) && local.includes("`" + rel + "`"))) fs.copyFileSync(src, dest);
  for (const sub of importsOf(fs.existsSync(dest) ? dest : src)) {
    if (sub.startsWith("@/")) queue.push([sub.slice(2), "frontend/vendor/ui/" + rel]);
    else if (sub.startsWith(".")) {
      const resolved = find(path.dirname(src), sub);
      if (resolved && resolved.startsWith(UI_STARTER)) queue.push([path.relative(UI_STARTER, resolved).replace(/\.(tsx?)$/, ""), "frontend/vendor/ui/" + rel]);
    }
  }
}
const have = (d) => (fs.existsSync(d) ? walkSrc(d) : []);
for (const f of have(used)) { const rel = path.relative(used, f); if (!seen.has(rel)) { fs.rmSync(f); console.log("removed unused part", rel); } }
const rows = [...seen.keys()].sort().map((rel) => { const [, l, lic] = lib(rel); return `| \`${rel}\` | ${l} | ${lic} | ${[...seen.get(rel)].sort().join(", ")} |`; });
fs.mkdirSync(used, { recursive: true });
fs.writeFileSync(path.join(used, "MANIFEST.md"), `# frontend/vendor/ui: UI primitives used by this app

Synced from a configured component starter and tailored for Ergon (local edits recorded in \`frontend/vendor/ui/LOCAL-EDITS.md\`). Only parts imported by \`frontend/src/\` are stored here.

| Part | Library | Licence | Imported by |
| --- | --- | --- | --- |
${rows.join("\n")}
`);
console.log(`frontend/vendor/ui: ${seen.size} parts`);
