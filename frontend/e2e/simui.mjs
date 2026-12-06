// node e2e/simui.mjs targets.json outDir: opens each simulated person's app after weeks of use
// (scripts/simulate.py --ui) on their own device and reports what they would trip over.
// Screenshots and ui-results.json go to outDir.
import { chromium } from "playwright-core";
import fs from "node:fs";
import path from "node:path";
import { CHROME, ZERO_GPU_ARGS } from "./fixture.mjs";
import { JARGON } from "./company.mjs";

const [spec, out] = process.argv.slice(2);
const targets = JSON.parse(fs.readFileSync(spec, "utf8"));
const browser = await chromium.launch({ headless: true, executablePath: CHROME, args: ZERO_GPU_ARGS });
const results = [];
for (const t of targets) {
  const problems = [];
  const bad = (kind, title, detail = "") => problems.push({ kind, title, detail });
  const ctx = await browser.newContext(t.phone ? { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true } : { viewport: { width: 1440, height: 900 } });
  const p = await ctx.newPage();
  const errs = [];
  p.on("pageerror", (e) => errs.push(e.message));
  p.on("response", (r) => { if (r.status() >= 500) errs.push(`HTTP ${r.status()} ${new URL(r.url()).pathname}`); });
  try {
    await p.goto(t.base);
    await p.waitForSelector("#auth-user", { timeout: 15000 });
    await p.fill("#auth-user", t.user);
    await p.fill("#auth-pass", t.pass);
    const t0 = Date.now();
    await p.getByRole("button", { name: "Sign in", exact: true }).click();
    await p.waitForLoadState("networkidle", { timeout: 20000 }).catch(() => {});
    await p.waitForFunction(() => document.body.innerText.includes("Needs your yes"), null, { timeout: 15000 }).catch(() => {});
    const ms = Date.now() - t0;
    if (ms > 4000) bad("slow", "Today takes over 4 s to show after signing in, after weeks of use", `${ms} ms`);
    const text = await p.evaluate(() => document.body.innerText);
    const jargon = text.match(JARGON);
    if (jargon) bad("confusing", "Technical words on an employee's screen", jargon[0]);
    const over = await p.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    if (over > 1) bad("confusing", "The screen scrolls sideways", `${over}px too wide`);
    const pending = await p.evaluate(async () => {
      const r = await fetch("/api/decisions");
      const j = await r.json();
      return (j.decisions || []).filter((d) => (d.status || "pending") === "pending").length;
    });
    if (pending && !/Needs your yes/.test(text)) bad("confusing", "Waiting approvals are not visible on Today", `${pending} waiting`);
    for (const e of errs) bad("broken", "The app shows an error after weeks of use", e);
    await p.screenshot({ path: path.join(out, `ui-${t.company}-${t.user}.png`) });
    results.push({ ...t, pass: undefined, ms, pending, problems });
  } catch (e) {
    bad("broken", "The app does not open for this person", String(e.message || e).split("\n")[0]);
    results.push({ ...t, pass: undefined, problems });
  }
  await ctx.close();
}
await browser.close();
fs.writeFileSync(path.join(out, "ui-results.json"), JSON.stringify(results, null, 1));
console.log(`${results.length} people checked, ${results.reduce((n, r) => n + r.problems.length, 0)} problems`);
