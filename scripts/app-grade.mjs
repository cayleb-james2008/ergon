// Grades a company app in the real Ergon window, the way a person meets it:
//   node scripts/app-grade.mjs <base-url> <username> <password> "<app name>" <data-dir> <out-dir>
// It signs in, opens the app from the Library (a locked frame, with its tables and who is using it handed in by the window
// around it), at desk and phone size in light and dark, and checks what a person would see. On the desk it also empties the
// app's tables to see the empty state, then presses the app's own controls and checks that something really saved.
// Exit 1 when any check fails. Screenshots and grade.json go to <out-dir>. Needs frontend/node_modules (npm ci) and a Chromium
// (E2E_CHROME, else the one Playwright installed).
import { createRequire } from "node:module";
import { readFileSync, readdirSync, writeFileSync, mkdirSync, existsSync, copyFileSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
const { chromium } = createRequire(new URL("../frontend/", import.meta.url))("playwright-core");
const [base, user, pass, name, data, out] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const chrome = process.env.E2E_CHROME || path.join(homedir(), ".cache/ms-playwright/chromium-1234/chrome-linux64/chrome");
const T = 60000; // a busy machine is slow, not broken

// Where the app keeps its tables on the box (found by name), so the grade can empty them and see what saved.
const apps = path.join(data, "company/apps");
const slug = readdirSync(apps).find((s) => existsSync(path.join(apps, s, "meta.json")) && JSON.parse(readFileSync(path.join(apps, s, "meta.json"), "utf8")).name === name);
if (!slug) { console.log(`FAIL no app called ${name} on this box`); process.exit(1); }
const tdir = path.join(apps, slug, "tables");
const tables = () => (existsSync(tdir) ? readdirSync(tdir).filter((f) => f.endsWith(".json")) : []);
const revs = () => tables().map((f) => JSON.parse(readFileSync(path.join(tdir, f), "utf8")).rev).reduce((a, b) => a + b, 0);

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
    squeezed: textEls.filter((e) => !["OPTION", "BUTTON", "TH", "TD"].includes(e.tagName) && !e.classList.contains("chip") && (() => { const n = e.nextElementSibling; if (!n || !vis(n) || !n.textContent.trim()) return false; const a = e.getBoundingClientRect(), b = n.getBoundingClientRect(); return Math.abs(a.top - b.top) < 8 && b.left - a.right < 4 && b.left >= a.left; })()).map((e) => e.textContent.trim().slice(0, 24)),
    tall: document.documentElement.scrollHeight, blank: document.getElementById("app")?.children.length === 0, text: document.body.innerText.trim().length,
    empty: !!document.querySelector(".empty"), junk: /\[object Object\]|\bundefined\b|\bNaN\b|\bnull\b/.test(document.body.innerText),
  };
};

const browser = await chromium.launch({ headless: true, executablePath: chrome, args: ["--no-sandbox", "--disable-dev-shm-usage", "--disable-gpu"] });
const results = [];
const ck = (view, n, ok, note = "") => results.push({ view, name: n, ok: !!ok, note });

/** Signs in and opens the app from the Library, the way a person does. Returns the page and the app's frame. */
async function openIt(ctx, label) {
  const p = await ctx.newPage();
  p.setDefaultTimeout(T);
  const errs = [];
  p.on("console", (m) => m.type() === "error" && !/Failed to load resource/.test(m.text()) && errs.push(m.text()));
  p.on("pageerror", (e) => errs.push(String(e)));
  await p.goto(base);
  await p.waitForSelector("#auth-user");
  await p.fill("#auth-user", user);
  await p.fill("#auth-pass", pass);
  await p.getByRole("button", { name: "Sign in", exact: true }).click();
  await p.waitForSelector("#today-view h1");
  await p.getByRole("button", { name: /menu|navigation/i }).first().click().catch(() => {});
  await p.getByRole("button", { name: "Library", exact: true }).first().click();
  await p.getByRole("listitem").filter({ hasText: name }).getByRole("button", { name: "Open", exact: true }).click();
  const handle = await p.locator(`iframe[title="${name}"]`).elementHandle();
  const frame = await handle.contentFrame();
  await frame.waitForSelector("h1", { timeout: T });
  await p.waitForTimeout(900);
  return { p, frame, errs, label };
}

for (const [w, h, label] of [[1440, 900, "desk"], [390, 844, "phone"]]) for (const scheme of ["light", "dark"]) {
  const view = `${label}-${scheme}`;
  const ctx = await browser.newContext({ viewport: { width: w, height: h }, isMobile: label === "phone", hasTouch: label === "phone", colorScheme: scheme });
  await ctx.addInitScript((t) => { try { localStorage.setItem("ergon-theme", t); } catch {} }, scheme);
  const { p, frame, errs } = await openIt(ctx, view);
  const m = await frame.evaluate(measure);
  ck(view, "no errors", !errs.length, errs.join("; ").slice(0, 160));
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
  ck(view, "no [object Object], undefined or NaN on screen", !m.junk);
  await p.setViewportSize({ width: w, height: Math.min(Math.max(h, m.tall + 160), 3200) });
  await p.waitForTimeout(300);
  await p.screenshot({ path: `${out}/${view}.png` });
  if (view === "desk-light") {
    // Nothing kept yet: the page must say what will appear, never show a blank.
    const kept = tables().map((f) => [f, readFileSync(path.join(tdir, f))]);
    for (const [f] of kept) writeFileSync(path.join(tdir, f), JSON.stringify({ rev: 1e6, rows: [] }));
    await p.reload();
    await p.getByRole("button", { name: "Library", exact: true }).first().click().catch(() => {});
    await p.getByRole("listitem").filter({ hasText: name }).getByRole("button", { name: "Open", exact: true }).click();
    const fe = await p.locator(`iframe[title="${name}"]`).elementHandle().then((x) => x.contentFrame());
    await fe.waitForSelector("h1", { timeout: T });
    await p.waitForTimeout(900);
    const e = await fe.evaluate(measure);
    ck(view, "empty tables still read", e.text > 40 && e.empty && !e.junk, `${e.text} chars, empty state ${e.empty}`);
    await p.screenshot({ path: `${out}/empty.png` });
    for (const [f, b] of kept) writeFileSync(path.join(tdir, f), b);
    // A person's edits really save: change a dropdown, fill a form, press the app's own buttons, and see that something was kept.
    await p.reload();
    await p.getByRole("button", { name: "Library", exact: true }).first().click().catch(() => {});
    await p.getByRole("listitem").filter({ hasText: name }).getByRole("button", { name: "Open", exact: true }).click();
    const fa = await p.locator(`iframe[title="${name}"]`).elementHandle().then((x) => x.contentFrame());
    await fa.waitForSelector("h1", { timeout: T });
    await p.waitForTimeout(900);
    const before = revs(), saved = () => revs() > before;
    const ae = [];
    p.on("pageerror", (x) => ae.push(String(x)));
    for (const s of await fa.locator("select").all()) {
      if (saved()) break;
      const o = await s.locator("option").evaluateAll((x) => x.map((y) => y.value)), cur = await s.inputValue(), other = o.find((v) => v !== cur);
      if (other) { await s.selectOption(other).catch(() => {}); await p.waitForTimeout(800); }
    }
    for (const f of await fa.locator("form").all()) { // every form is sent, even when a dropdown already saved something: a form may tell someone
      for (const i of await f.locator("input:not([type=hidden]):not([type=checkbox]):not([type=radio]),textarea").all()) { const t = (await i.getAttribute("type")) || "text"; await i.fill(t === "date" ? "2026-12-20" : t === "number" ? "3" : t === "time" ? "09:30" : t === "email" ? "pat@company.example" : "Proof entry").catch(() => {}); }
      for (const s of await f.locator("select").all()) { const o = await s.locator("option").evaluateAll((x) => x.map((y) => y.value).filter(Boolean)); if (o.length) await s.selectOption(o[o.length - 1]).catch(() => {}); }
      for (const c of await f.locator("input[type=checkbox]:visible").all()) await c.check().catch(() => {});
      await f.locator("[type=submit],button:not([type=button])").first().click().catch(() => {});
      await p.waitForTimeout(900);
    }
    for (const c of await fa.locator("input[type=checkbox]:visible").all()) await c.check().catch(() => {}); // a checklist is ticked through, then signed
    await p.waitForTimeout(400);
    for (const b of await fa.locator("button:visible").all()) { // never ones that remove or clear
      if (saved()) break;
      const label2 = ((await b.innerText().catch(() => "")) + (await b.getAttribute("aria-label").catch(() => ""))).toLowerCase();
      if (/remove|delete|clear|trash|reset/.test(label2) || (await b.getAttribute("type")) === "submit") continue;
      await b.click({ timeout: 3000 }).catch(() => {});
      await p.waitForTimeout(600);
    }
    const after = await fa.evaluate(measure);
    ck(view, "an edit is kept in the app's tables", saved() && !ae.length, ae.join(";") || `tables moved from revision ${before} to ${revs()}`);
    ck(view, "no [object Object], undefined or NaN after editing", !after.junk);
    await p.screenshot({ path: `${out}/after-edit.png` });
  }
  await ctx.close();
}
await browser.close();
const bad = results.filter((r) => !r.ok);
writeFileSync(`${out}/grade.json`, JSON.stringify({ passed: results.length - bad.length, total: results.length, failed: bad }, null, 1));
console.log(`${results.length - bad.length}/${results.length} checks passed`);
for (const b of bad) console.log(`FAIL [${b.view}] ${b.name} ${b.note}`);
process.exit(bad.length ? 1 : 0);
