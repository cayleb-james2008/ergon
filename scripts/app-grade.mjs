// Grades a company app page against the house bar, in a real browser: node scripts/app-grade.mjs <page.html> <seed.json> <out-dir>
// Serves the page the way Ergon does (house.css, kit.js, one data document), opens it light and dark at desk and phone size,
// and checks what a person would see. Exit 1 when any check fails. Screenshots go to <out-dir>.
import { createRequire } from "node:module";
import { readFileSync, mkdirSync, writeFileSync } from "node:fs";
import http from "node:http";
const { chromium } = createRequire("/opt/node-tools/node_modules/")("playwright");
const [page, seedFile, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const root = new URL("../src/appkit/", import.meta.url);
const html = readFileSync(page, "utf8"), css = readFileSync(new URL("house.css", root)), js = readFileSync(new URL("kit.js", root));
let doc = { revision: 1, data: JSON.parse(readFileSync(seedFile, "utf8")) };
const seed0 = JSON.stringify(doc.data);
const srv = http.createServer((q, r) => {
  const p = q.url.split("?")[0], send = (t, b) => { r.writeHead(200, { "content-type": t }); r.end(b); };
  if (p.endsWith("house.css")) return send("text/css", css);
  if (p.endsWith("kit.js")) return send("application/javascript", js);
  if (p.endsWith("/data") && q.method === "GET") return send("application/json", JSON.stringify(doc));
  if (p.endsWith("/data")) { let b = ""; q.on("data", (c) => (b += c)); return q.on("end", () => { const j = JSON.parse(b); if (j.expected_revision !== doc.revision) { r.writeHead(409); return r.end("{}"); } doc = { revision: doc.revision + 1, data: j.data }; send("application/json", JSON.stringify({ revision: doc.revision })); }); }
  r.writeHead(200, { "content-type": "text/html", "content-security-policy": "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'" }); r.end(html);
}).listen(0);
const url = `http://127.0.0.1:${srv.address().port}/api/company/apps/app/`;
const browser = await chromium.launch({ args: ["--no-sandbox", "--disable-dev-shm-usage", "--disable-gpu"] });
const T = 60000; // a busy machine is slow, not broken
const results = [];
const ck = (view, name, ok, note = "") => results.push({ view, name, ok: !!ok, note });
const measure = () => {
  const lum = (c) => { const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const rgb = (s) => (s.match(/[\d.]+/g) || [0, 0, 0, 1]).map(Number);
  const bgOf = (e) => { for (; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c[3] === undefined || c[3] > 0.5) return c; } return [255, 255, 255]; };
  const vis = (e) => { const r = e.getBoundingClientRect(), s = getComputedStyle(e); return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && s.display !== "none"; };
  const textEls = [...document.body.querySelectorAll("*")].filter((e) => vis(e) && [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim()));
  const low = [], small = [];
  for (const e of textEls) {
    const s = getComputedStyle(e), fg = rgb(s.color), bg = bgOf(e), a = lum(fg), b = lum(bg), cr = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    if (parseFloat(s.fontSize) < 12) small.push(e.textContent.trim().slice(0, 30));
    if (cr < 4.5 && !e.closest("[disabled]")) low.push(`${e.textContent.trim().slice(0, 24)} ${cr.toFixed(1)}`);
  }
  const h1 = document.querySelector("h1"), h1s = h1 && getComputedStyle(h1);
  const h2s = [...document.querySelectorAll("h2")].filter(vis);
  const ctl = [...document.querySelectorAll("button,input:not([type=hidden]),select,textarea,a[href]")].filter(vis);
  return {
    small, low: low.slice(0, 4), overflow: document.documentElement.scrollWidth > innerWidth + 1,
    body: parseFloat(getComputedStyle(document.body).fontSize), h1: h1s ? parseFloat(h1s.fontSize) : 0, h1w: h1s ? +h1s.fontWeight : 0,
    h2Plain: h2s.filter((h) => !h.querySelector("svg")).length, h2Grey: h2s.filter((h) => { const c = rgb(getComputedStyle(h).color), i = rgb(getComputedStyle(document.body).color); return c.join() !== i.join(); }).length, h2: h2s.length,
    unnamed: ctl.filter((e) => !(e.getAttribute("aria-label") || e.innerText?.trim() || e.labels?.length || e.getAttribute("placeholder") || e.title)).length,
    tiny: ctl.filter((e) => { const r = e.getBoundingClientRect(); return r.height < 32 && e.type !== "checkbox" && e.type !== "radio"; }).length,
    mono: [...document.body.querySelectorAll("*")].filter((e) => vis(e) && /mono|courier/i.test(getComputedStyle(e).fontFamily) && e.tagName !== "CODE").length,
    squeezed: textEls.filter((e) => !["OPTION", "BUTTON"].includes(e.tagName) && !e.classList.contains("chip") && (() => { const n = e.nextElementSibling; if (!n || !vis(n) || !n.textContent.trim()) return false; const a = e.getBoundingClientRect(), b = n.getBoundingClientRect(); return Math.abs(a.top - b.top) < 8 && b.left - a.right < 4 && b.left >= a.left; })()).map((e) => e.textContent.trim().slice(0, 24)),
    tall: document.documentElement.scrollHeight, blank: document.getElementById("app")?.children.length === 0, text: document.body.innerText.trim().length,
  };
};
for (const [w, h, label] of [[1440, 900, "desk"], [390, 844, "phone"]]) for (const scheme of ["light", "dark"]) {
  const view = `${label}-${scheme}`, ctx = await browser.newContext({ viewport: { width: w, height: h }, colorScheme: scheme }), p = await ctx.newPage();
  p.setDefaultTimeout(T); ctx.setDefaultTimeout(T);
  const errs = []; p.on("console", (m) => m.type() === "error" && errs.push(m.text())); p.on("pageerror", (e) => errs.push(String(e))); p.on("requestfailed", (r) => errs.push("failed " + r.url()));
  doc = { revision: 1, data: JSON.parse(seed0) };
  await p.goto(url, { waitUntil: "domcontentloaded" }).catch(() => p.goto(url, { waitUntil: "domcontentloaded" })); await p.waitForTimeout(900);
  const m = await p.evaluate(measure);
  ck(view, "no errors", !errs.length, errs.join("; ").slice(0, 120));
  ck(view, "first screen has content", !m.blank && m.text > 80, `${m.text} chars`);
  ck(view, "text 12px+", !m.small.length, m.small.join(", "));
  ck(view, "body 15px, h1 24-28 medium", m.body === 15 && m.h1 >= 24 && m.h1 <= 28 && m.h1w === 500, `body ${m.body} h1 ${m.h1}/${m.h1w}`);
  ck(view, "headings: icon + full ink", m.h2Plain === 0 && m.h2Grey === 0, `${m.h2Plain} no icon, ${m.h2Grey} grey of ${m.h2}`);
  ck(view, "contrast 4.5+", !m.low.length, m.low.join(", "));
  ck(view, "controls named", m.unnamed === 0, `${m.unnamed}`);
  ck(view, "no sideways scroll", !m.overflow);
  ck(view, "tap targets 32px+", m.tiny === 0, `${m.tiny} small`);
  ck(view, "text never runs together", !m.squeezed.length, m.squeezed.slice(0, 3).join(", "));
  ck(view, "phone page under 4 screens", label !== "phone" || m.tall <= 4200, `${m.tall}px`);
  ck(view, "no stray mono", m.mono === 0, `${m.mono}`);
  await p.screenshot({ path: `${out}/${view}.png`, fullPage: true });
  if (view === "desk-light") { // empty data: the page must say what will appear, never show a blank
    const e = await ctx.newPage(); e.setDefaultTimeout(T); doc = { revision: 1, data: Object.fromEntries(Object.entries(JSON.parse(seed0)).map(([k, v]) => [k, Array.isArray(v) ? [] : v])) };
    const ee = []; e.on("pageerror", (x) => ee.push(String(x))); await e.goto(url, { waitUntil: "domcontentloaded" }); await e.waitForTimeout(700);
    const t = await e.evaluate(() => ({ n: document.body.innerText.trim().length, empty: !!document.querySelector(".empty") }));
    ck(view, "empty data still reads", !ee.length && t.n > 40 && t.empty, ee.join(";") || `${t.n} chars, empty state ${t.empty}`);
    await e.screenshot({ path: `${out}/empty.png`, fullPage: true });
    // A person's edits really save: change a dropdown or add something, and the shared data moves on without errors or junk text.
    doc = { revision: 1, data: JSON.parse(seed0) };
    const a = await ctx.newPage(); a.setDefaultTimeout(T); const ae = []; a.on("pageerror", (x) => ae.push(String(x)));
    await a.goto(url, { waitUntil: "domcontentloaded" }); await a.waitForTimeout(800);
    for (const s of await a.locator("select").all()) { const o = await s.locator("option").evaluateAll((x) => x.map((y) => y.value)); const cur = await s.inputValue(); const other = o.find((v) => v !== cur); if (other && doc.revision === 1) { await s.selectOption(other).catch(() => {}); await a.waitForTimeout(700); } }
    for (const f of await a.locator("form").all()) {
      if (doc.revision > 1) break;
      for (const i of await f.locator("input:not([type=hidden]):not([type=checkbox]):not([type=radio]),textarea").all()) { const t = (await i.getAttribute("type")) || "text"; await i.fill(t === "date" ? "2026-12-20" : t === "number" ? "3" : t === "time" ? "09:30" : "Proof entry").catch(() => {}); }
      for (const s of await f.locator("select").all()) { const o = await s.locator("option").evaluateAll((x) => x.map((y) => y.value).filter(Boolean)); if (o.length) await s.selectOption(o[o.length - 1]).catch(() => {}); }
      await f.locator("[type=submit],button:not([type=button])").first().click().catch(() => {}); await a.waitForTimeout(800);
    }
    // Still nothing saved: press the page's own buttons (never ones that remove or clear) and see whether any of them saves.
    for (const b of await a.locator("button:visible").all()) {
      if (doc.revision > 1) break;
      const label = ((await b.innerText().catch(() => "")) + (await b.getAttribute("aria-label").catch(() => ""))).toLowerCase();
      if (/remove|delete|clear|trash|reset/.test(label) || await b.getAttribute("type") === "submit") continue;
      await b.click({ timeout: 3000 }).catch(() => {}); await a.waitForTimeout(500);
    }
    const junk = await a.evaluate(() => /\[object Object\]|\bundefined\b|\bNaN\b|\bnull\b/.test(document.body.innerText));
    ck(view, "an edit saves", doc.revision > 1 && !ae.length, ae.join(";") || `revision ${doc.revision}`);
    ck(view, "no [object Object], undefined or NaN on screen", !junk);
    await a.close();
    // Two people editing: a save must survive a conflicting save from someone else.
    doc = { revision: 1, data: JSON.parse(seed0) };
    await e.goto(url, { waitUntil: "domcontentloaded" }); await e.waitForTimeout(500); doc = { revision: 2, data: doc.data };
    const ok = await e.evaluate(async () => { try { await Ergon.save((d) => { d.__probe = 1; }); return true; } catch { return false; } });
    ck(view, "concurrent save", ok && doc.data.__probe === 1);
    await e.close();
  }
  await ctx.close();
}
await browser.close(); srv.close();
const bad = results.filter((r) => !r.ok);
writeFileSync(`${out}/grade.json`, JSON.stringify({ passed: results.length - bad.length, total: results.length, failed: bad }, null, 1));
console.log(`${results.length - bad.length}/${results.length} checks passed`);
for (const b of bad) console.log(`FAIL [${b.view}] ${b.name} ${b.note}`);
process.exit(bad.length ? 1 : 0);
