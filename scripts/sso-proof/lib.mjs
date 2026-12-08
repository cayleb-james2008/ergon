// Shared by driver.mjs (scripted setup) and chat.mjs (set up by asking the real AI): a real Ergon binary, a
// real Keycloak (from run.sh), a real browser, and the one-time code a person's authenticator app would show.
import { createRequire } from "node:module";
import { spawn } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

const require = createRequire(import.meta.url);
export const { chromium } = (() => {
  for (const m of ["playwright", "playwright-core"]) {
    try {
      return require(m);
    } catch {}
  }
  throw new Error("playwright not found: set NODE_PATH to the folder that has it");
})();

export const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), "../..");
export const KC = process.env.KC_URL || "http://127.0.0.1:8081";
export const BIN = process.env.ERGON_BIN || path.join(ROOT, "target/debug/ergon");
export const OUT = process.env.OUT || path.join(ROOT, "evidence/company-sign-in");
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(OUT, { recursive: true });

// Keycloak stores a one-time-code secret as plain text and uses its bytes as the key.
const OTP_SECRET = "JBSWY3DPEHPK3PXP";
const stepNow = () => Math.floor(Date.now() / 30000);
const codeAt = (step) => {
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(step));
  const h = crypto.createHmac("sha1", Buffer.from(OTP_SECRET)).update(counter).digest();
  const o = h[19] & 15;
  return String((((h[o] & 0x7f) << 24) | (h[o + 1] << 16) | (h[o + 2] << 8) | h[o + 3]) % 1000000).padStart(6, "0");
};
export const totp = (steps = 0) => codeAt(stepNow() + steps);

// Keycloak refuses a code it already accepted for that person, so each sign-in takes that person's next unused
// 30 s step (it accepts the step before, this one and the next; wait when the next unused one is further ahead).
// The last step used lives in a temp file because driver.mjs and chat.mjs are separate runs.
const USED = path.join(os.tmpdir(), "ergon-sso-proof-otp.json");
export async function nextCode(user) {
  const used = fs.existsSync(USED) ? JSON.parse(fs.readFileSync(USED, "utf8")) : {};
  const step = Math.max(stepNow(), (used[user] ?? -1) + 1);
  while (step > stepNow() + 1) await sleep(1000);
  fs.writeFileSync(USED, JSON.stringify({ ...used, [user]: step }));
  return codeAt(step);
}

export const checks = [];
export const ok = (name, pass, detail = "") => {
  checks.push({ name, pass: Boolean(pass), detail: String(detail) });
  console.log(`${pass ? "PASS" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`);
};

/** A fresh Ergon on a free port. `env` adds to a clean environment (the real model's address and key, for one). */
export async function startErgon(env = {}) {
  const port = await new Promise((res) => {
    const s = net.createServer().listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });
  const run = fs.mkdtempSync(path.join(os.tmpdir(), "ergon-sso-proof-"));
  fs.mkdirSync(path.join(run, "home"));
  const logFile = path.join(run, "app.log");
  const log = fs.openSync(logFile, "w");
  const server = spawn(BIN, ["--no-open", "--host", "127.0.0.1", "--port", String(port)], {
    detached: true,
    stdio: ["ignore", log, log],
    env: {
      PATH: "/usr/bin:/bin",
      HOME: path.join(run, "home"),
      TMPDIR: run,
      ERGON_DATA_DIR: path.join(run, "data"),
      ERGON_UPDATE_MODE: "off",
      ERGON_DISABLE_HOST_APP_SCAN: "1",
      ERGON_SSO_RECHECK_SECS: "3",
      ERGON_MODEL_BASE_URL: "http://127.0.0.1:9",
      ERGON_MODEL_API_KEY: "stub",
      ...env,
    },
  });
  const stop = () => {
    try {
      process.kill(-server.pid, "SIGTERM");
    } catch {}
  };
  for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => (stop(), process.exit(130)));
  const base = `http://127.0.0.1:${port}`;
  const api = async (method, p, body, cookie) => {
    const r = await fetch(base + p, { method, headers: { "content-type": "application/json", ...(cookie ? { cookie } : {}) }, body: body ? JSON.stringify(body) : undefined });
    return { status: r.status, body: await r.json().catch(() => ({})), cookie: (r.headers.get("set-cookie") || "").split(";")[0] };
  };
  for (let i = 0; i < 100; i++) {
    if (await api("GET", "/api/health").then((r) => r.status === 200).catch(() => false)) break;
    await sleep(100);
  }
  return { base, api, stop, logFile };
}

// Keycloak's own admin API turns people off, the way a company's IT would.
const kcAdmin = async () => {
  const r = await fetch(`${KC}/realms/master/protocol/openid-connect/token`, { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ grant_type: "password", client_id: "admin-cli", username: "admin", password: "admin" }) });
  return (await r.json()).access_token;
};
export const kc = async (method, p, body) => {
  const r = await fetch(`${KC}/admin/realms/acme${p}`, { method, headers: { authorization: `Bearer ${await kcAdmin()}`, "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined });
  return r.headers.get("content-type")?.includes("json") ? r.json() : null;
};

// CI uses the runner's own Chrome (E2E_CHROME) so the proof needs no package install; locally Playwright's browser is used.
export const launch = () => chromium.launch({ args: ["--disable-gpu"], ...(process.env.E2E_CHROME && { executablePath: process.env.E2E_CHROME }) });
export const shot = (page, name) => page.screenshot({ path: path.join(OUT, `${name}.png`) });
export const me = (page) => page.evaluate(async () => (await fetch("/api/auth/me")).json());

/** One person's whole trip: Ergon's button, the provider's pages (with its one-time code), and back. */
export async function signIn(browser, base, user, pass, { shots = "" } = {}) {
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 760 } });
  const page = await ctx.newPage();
  await page.goto(`${base}/`);
  const button = page.getByRole("button", { name: "Sign in with your company account" });
  await button.waitFor({ timeout: 15000 });
  if (shots) await shot(page, `${shots}-1-ergon-sign-in`);
  await button.click();
  await page.waitForURL(`${KC}/**`, { timeout: 15000 });
  await page.fill("#username", user);
  await page.fill("#password", pass);
  if (shots) await shot(page, `${shots}-2-provider-page`);
  await page.click("#kc-login");
  await page.waitForLoadState("domcontentloaded");
  const askedForCode = (await page.locator("#otp").count()) > 0;
  if (askedForCode) {
    if (shots) await shot(page, `${shots}-3-provider-asks-for-a-code`);
    await page.fill("#otp", await nextCode(user));
    await page.click("#kc-login");
  }
  await page.waitForLoadState("domcontentloaded");
  await sleep(1500);
  return { ctx, page, askedForCode };
}
