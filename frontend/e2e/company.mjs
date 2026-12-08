// company.mjs: a fresh company box (the shipped binary, no admin from the environment) plus the scripted
// model, and the small step/screenshot helpers the day-in-the-life journeys share.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { CHROME, E2E, OUT, ROOT, ZERO_GPU_ARGS } from "./fixture.mjs";

const BIN = path.join(process.env.CARGO_TARGET_DIR || path.join(ROOT, "target"), "debug/ergon");
const freePort = () =>
  new Promise((res, rej) => {
    const s = net.createServer().once("error", rej).listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });

export async function company(name, modelScript = "workday-model.mjs", serverEnv = {}) {
  const RUN = path.join(OUT, `run-${name}`);
  const SHOTS = path.join(OUT, name);
  for (const d of [RUN, SHOTS]) fs.rmSync(d, { recursive: true, force: true });
  fs.mkdirSync(path.join(RUN, "home"), { recursive: true });
  fs.mkdirSync(SHOTS, { recursive: true });
  const [port, modelPort] = [await freePort(), await freePort()];
  const BASE = `http://127.0.0.1:${port}/`;
  const env = { PATH: "/usr/bin:/bin", HOME: path.join(RUN, "home"), TMPDIR: RUN, TZ: "UTC", LANG: "C.UTF-8" };
  const spawnLogged = (n, cmd, args, extra = {}) =>
    spawn(cmd, args, { cwd: ROOT, detached: true, stdio: ["ignore", fs.openSync(path.join(RUN, `${n}.log`), "w"), fs.openSync(path.join(RUN, `${n}.log`), "a")], env: { ...env, ...extra } });
  // E2E_MODEL_KEY_FILE points the box at the real AI (DeepSeek V4.1 Flash on OpenCode Go) instead of the scripted model.
  const real = process.env.E2E_MODEL_KEY_FILE;
  const model = real ? null : spawnLogged("model", process.execPath, [path.join(E2E, "fixtures", modelScript), String(modelPort)]);
  // Reachable on its public address, no admin from the environment: the owner creates it on the first page.
  const server = spawnLogged("app", BIN, ["--no-open", "--host", "127.0.0.1", "--port", String(port)], {
    ERGON_DATA_DIR: path.join(RUN, "data"),
    ERGON_PUBLIC_URL: BASE.slice(0, -1),
    ERGON_DISABLE_HOST_APP_SCAN: "1",
    ERGON_UPDATE_MODE: "off",
    ERGON_BACKUP_TICK_MS: "500",
    ERGON_MODEL_BASE_URL: real ? process.env.E2E_MODEL_BASE_URL || "https://opencode.ai/inference/go/openai/v1" : `http://127.0.0.1:${modelPort}`,
    ERGON_MODEL_ID: real ? process.env.E2E_MODEL_ID || "deepseek-v4.1-flash" : "hy4-flash",
    ...serverEnv,
    ...(real ? { ERGON_MODEL_API_KEY: fs.readFileSync(real, "utf8").trim() } : {}),
  });
  let browser;
  const stop = async () => {
    if (browser) await browser.close().catch(() => {});
    for (const c of [server, model].filter(Boolean)) try { process.kill(-c.pid, "SIGTERM"); } catch {}
  };
  for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => (stop(), process.exit(130)));

  const checks = [];
  const errs = [];
  const live = new Set(); // open pages, screenshotted when a step fails
  const ok = (n, pass, detail = "") => {
    checks.push({ name: n, pass: !!pass, detail });
    console.log((pass ? "PASS " : "FAIL ") + n + (detail ? "  " + detail : ""));
  };
  const step = async (n, fn) => {
    try {
      const r = await fn();
      if (r === true || r === undefined) ok(n, true);
      else ok(n, !!r.pass, r.detail || "");
    } catch (e) {
      ok(n, false, "threw: " + String(e && e.message ? e.message : e).split("\n").slice(0, 12).join(" | "));
      for (const [i, pg] of [...live].entries()) await pg.screenshot({ path: `${SHOTS}/FAILED-${checks.length}-${i}.png` }).catch(() => {});
    }
  };

  for (let i = 0; i < 60 && !(await fetch(BASE + "api/health").then((r) => r.ok, () => false)); i++) await new Promise((r) => setTimeout(r, 300));
  browser = await chromium.launch({ headless: true, executablePath: CHROME, args: ZERO_GPU_ARGS });
  const open = async ({ phone = false, dark = false } = {}) => {
    const ctx = await browser.newContext({ viewport: phone ? { width: 390, height: 844 } : { width: 1440, height: 900 }, isMobile: phone, hasTouch: phone, colorScheme: dark ? "dark" : "light" });
    await ctx.addInitScript((t) => { try { localStorage.setItem("ergon-theme", t); } catch {} }, dark ? "dark" : "light");
    const p = await ctx.newPage();
    live.add(p);
    p.on("close", () => live.delete(p));
    p.on("pageerror", (e) => errs.push("pageerror " + e.message));
    // A 401 from /api/* before sign-in is the sign-in gate working.
    p.on("response", (r) => { if (r.status() >= 400 && !(r.status() === 401 && r.url().includes("/api/"))) errs.push(`HTTP ${r.status()} ${r.url()}`); });
    return { ctx, p };
  };
  const shot = (p, n) => p.screenshot({ path: `${SHOTS}/${n}.png` });
  const signIn = async (p, user, pass) => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-user", { timeout: 15000 });
    await p.fill("#auth-user", user);
    await p.fill("#auth-pass", pass);
    await p.getByRole("button", { name: "Sign in", exact: true }).click();
  };
  return { BASE, stop, checks, errs, step, open, shot, signIn, modelPort, dataDir: path.join(RUN, "data") };
}

// Words a furniture company should never have to read on the manager's screens.
export const JARGON = /Hub live|Enroll PC|nodes? paired|fleet|mint a|Ticket Solver|triage queue|Agent-filed|Admin Hub|swarm/i;
