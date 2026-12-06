// office.mjs: what the lab's people do at their real screens. Runs inside the lab's network (lab.py in RUN node ...).
// A Windows PC's Ergon windows are driven through their own WebView, so it is the installed app that is used, not a copy.
import { createRequire } from "node:module";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const { chromium } = createRequire(path.join(HERE, "../../frontend/package.json"))("playwright-core");
export const RUN = process.env.LAB_RUN;
export const company = JSON.parse(fs.readFileSync(path.join(RUN, "company.json"), "utf8"));
export const BASE = `https://ergon.${company.base}`;
export const CONTROL = "http://10.0.2.2:8899";
export const SHOTS = path.join(RUN, "shots");
fs.mkdirSync(SHOTS, { recursive: true });
export const CHROME = process.env.E2E_CHROME || path.join(os.homedir(), ".cache/ms-playwright/chromium-1234/chrome-linux64/chrome");
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export const control = async (p, body) => {
  const r = await fetch(CONTROL + p, body === undefined ? {} : { method: "POST", body: typeof body === "string" ? body : JSON.stringify(body) });
  if (!r.ok) throw new Error(`control ${p}: ${r.status} ${(await r.text()).slice(0, 200)}`);
  const t = await r.text();
  try { return JSON.parse(t); } catch { return t; }
};
/** Runs PowerShell on PC n. */
export const pc = (n, script, secs = 120) => control(`/run?ip=192.168.50.${10 + n}&timeout=${secs}`, script);

/** The open window of the installed app (or of setup) on PC n. */
export async function windowOn(n, app = "ergon", secs = 60) {
  const url = `http://192.168.50.${10 + n}:${app === "setup" ? 9333 : 9334}`;
  for (const end = Date.now() + secs * 1000; ; await sleep(700)) {
    try {
      const b = await chromium.connectOverCDP(url, { timeout: 8000 });
      const p = b.contexts()[0]?.pages()[0];
      if (p) return p;
      await b.close();
    } catch (e) {
      if (Date.now() > end) throw new Error(`no ${app} window on PC ${n}: ${String(e.message).split("\n")[0]}`);
    }
  }
}

/** The person double-clicks Ergon-Setup.exe, pastes the code and presses Install, then Open Ergon. */
export async function installOn(n, code) {
  await pc(n, `$ProgressPreference='SilentlyContinue'
Invoke-WebRequest -UseBasicParsing ${CONTROL}/apps/Ergon-Setup.exe -OutFile "$env:USERPROFILE\\Downloads\\Ergon-Setup.exe"
if (-not (Get-Process Ergon-Setup -ErrorAction SilentlyContinue)) { Start-Process "$env:USERPROFILE\\Downloads\\Ergon-Setup.exe" }`);
  const p = await windowOn(n, "setup");
  await p.locator("#pairCode").fill(code);
  const t = Date.now();
  await p.locator("#installBtn").click();
  await p.waitForFunction(() => !document.getElementById("launchBtn").classList.contains("hidden") || document.getElementById("banner").classList.contains("err"), null, { timeout: 600000 });
  await p.screenshot({ path: path.join(SHOTS, `pc${n}-setup-done.png`) });
  const said = await p.locator(".shell").innerText();
  if (!(await p.locator("#launchBtn").isVisible())) throw new Error(`setup on PC ${n}: ${said}`);
  const secs = Math.round((Date.now() - t) / 1000);
  await p.locator("#launchBtn").click();
  return { secs, said };
}
