// workday.mjs: one simulated first week at a 25-person furniture dealer (Oakline Interiors, made up), driven
// through the shipped UI against the shipped binary and a scripted model (fixtures/workday-model.mjs).
// The owner sets the box up, sets the team up, hands out an AI key; an account exec asks for a quote, approves
// it on the phone, asks IT for help; the owner solves it and sees an installer out. Screenshots: .out/workday.
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { CHROME, E2E, OUT, ROOT, ZERO_GPU_ARGS, report } from "./fixture.mjs";
import { MEASURE } from "./measure.mjs";

const BIN = path.join(process.env.CARGO_TARGET_DIR || path.join(ROOT, "target"), "debug/ergon");
const RUN = path.join(OUT, "run-workday");
const SHOTS = path.join(OUT, "workday");
fs.rmSync(RUN, { recursive: true, force: true });
fs.mkdirSync(path.join(RUN, "home"), { recursive: true });
fs.mkdirSync(SHOTS, { recursive: true });

const freePort = () =>
  new Promise((res, rej) => {
    const s = net.createServer().once("error", rej).listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });
const [port, modelPort] = [await freePort(), await freePort()];
const BASE = `http://127.0.0.1:${port}/`;
const env = { PATH: "/usr/bin:/bin", HOME: path.join(RUN, "home"), TMPDIR: RUN, TZ: "UTC", LANG: "C.UTF-8" };
const spawnLogged = (name, cmd, args, extra = {}) =>
  spawn(cmd, args, { cwd: ROOT, detached: true, stdio: ["ignore", fs.openSync(path.join(RUN, `${name}.log`), "w"), fs.openSync(path.join(RUN, `${name}.log`), "a")], env: { ...env, ...extra } });
const model = spawnLogged("model", process.execPath, [path.join(E2E, "fixtures/workday-model.mjs"), String(modelPort)]);
// A company box: reachable on its public address, no admin from the environment, so the owner creates it on the first page.
const server = spawnLogged("app", BIN, ["--no-open", "--host", "127.0.0.1", "--port", String(port)], {
  ERGON_DATA_DIR: path.join(RUN, "data"),
  ERGON_PUBLIC_URL: BASE.slice(0, -1),
  ERGON_DISABLE_HOST_APP_SCAN: "1",
  ERGON_UPDATE_MODE: "off",
  ERGON_BACKUP_TICK_MS: "500",
  ERGON_MODEL_BASE_URL: `http://127.0.0.1:${modelPort}`,
  ERGON_MODEL_ID: "hy4-flash",
});
const stop = () => {
  for (const c of [server, model]) try { process.kill(-c.pid, "SIGTERM"); } catch {}
};
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => (stop(), process.exit(130)));

const checks = [];
const errs = [];
const ok = (name, pass, detail = "") => {
  checks.push({ name, pass: !!pass, detail });
  console.log((pass ? "PASS " : "FAIL ") + name + (detail ? "  " + detail : ""));
};
const step = async (name, fn) => {
  try {
    const r = await fn();
    if (r === true || r === undefined) ok(name, true);
    else ok(name, !!r.pass, r.detail || "");
  } catch (e) {
    ok(name, false, "threw: " + String(e && e.message ? e.message : e).split("\n")[0]);
    for (const [i, pg] of [...live].entries()) await pg.screenshot({ path: `${SHOTS}/FAILED-${checks.length}-${i}.png` }).catch(() => {});
  }
};
const live = new Set(); // open pages, screenshotted when a step fails
// Words a furniture company should never have to read on the manager's screens.
const JARGON = /Hub live|Enroll PC|nodes? paired|fleet|mint a|Ticket Solver|triage queue|Agent-filed|Admin Hub|swarm/i;

let browser;
try {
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
  const shot = (p, name) => p.screenshot({ path: `${SHOTS}/${name}.png` });
  const signIn = async (p, user, pass) => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-user", { timeout: 15000 });
    await p.fill("#auth-user", user);
    await p.fill("#auth-pass", pass);
    await p.getByRole("button", { name: "Sign in", exact: true }).click();
  };
  const nav = (p, name) => p.locator('nav[aria-label="Management operations"] button').filter({ hasText: name }).first().click();
  const words = (p) => p.locator("main").innerText();

  // ---- Day one, the owner at the office computer ----
  const { ctx: octx, p } = await open();
  await step("the owner opens the new box and creates the administrator on the first page", async () => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-display", { timeout: 15000 });
    await shot(p, "01-first-page");
    await p.fill("#auth-display", "Dana Whitfield");
    await p.fill("#auth-user", "dana");
    await p.fill("#auth-pass", "Oakline-Owner-2026!");
    await p.getByRole("button", { name: "Create workspace" }).click();
    await p.waitForSelector("#manage-app-view", { timeout: 15000 });
    const h1 = await p.locator("h1").allInnerTexts();
    return { pass: h1.includes("Your company today"), detail: h1.join("|") };
  });
  await step("the company page speaks plainly and backups are already running", async () => {
    await p.waitForTimeout(1500);
    await p.getByRole("button", { name: "Check now" }).click();
    await p.waitForTimeout(1200);
    await shot(p, "02-company-day-one");
    const t = await p.locator("#manage-app-view").innerText();
    const top = await p.locator("header").first().innerText();
    return { pass: !JARGON.test(t + top) && /Backups[\s\S]{0,40}All good/.test(t), detail: (t + top).match(JARGON)?.[0] || t.match(/Backups[\s\S]{0,60}/)?.[0] };
  });

  let sheet = [];
  await step("People: the owner sets up two account execs, then a project manager and two installers, and one sheet holds all their sign-ins", async () => {
    await nav(p, "People");
    await p.getByTestId("people-panel").waitFor({ timeout: 8000 });
    const setUp = async (lines, role) => {
      await p.fill("#people-lines", lines);
      await p.getByTestId("people-panel").locator("select").last().selectOption({ label: role });
      await p.getByRole("button", { name: /^Review/ }).click();
      await p.getByTestId("people-pending").waitFor({ timeout: 15000 });
      await p.getByRole("button", { name: "Yes, do it" }).click();
      await p.getByTestId("people-pending").waitFor({ state: "detached", timeout: 30000 });
    };
    await setUp("Marcus Bell, marcus@oakline.example\nPriya Shah, priya@oakline.example", "Account executive");
    await setUp("Lena Ortiz, lena@oakline.example", "Project manager");
    await setUp("Sam Okafor, sam@oakline.example\nRico Vance, rico@oakline.example", "Installer");
    await p.getByTestId("people-created").waitFor({ timeout: 15000 });
    sheet = await p.getByTestId("people-created").locator("tbody tr").evaluateAll((rows) => rows.map((r) => [...r.querySelectorAll("td")].map((c) => c.innerText.trim())));
    await shot(p, "03-people-set-up");
    const where = (await p.getByTestId("people-created").innerText()).includes(BASE.slice(0, -1));
    const t = await words(p);
    return { pass: sheet.length === 5 && where && !JARGON.test(t), detail: `sheet=${sheet.map((r) => r[1]).join(",")} where=${where}` };
  });
  await step("People: the owner gives Marcus his AI key and it tests fine", async () => {
    const row = p.getByTestId("people-panel").locator("li").filter({ hasText: "Marcus Bell" });
    await row.getByRole("button", { name: "AI key" }).click();
    await row.getByLabel("AI key for Marcus Bell").fill("sk-oakline-marcus-0001");
    await row.getByRole("button", { name: "Save and test" }).click();
    await row.getByText(/AI key …0001 works/).waitFor({ timeout: 15000 });
    await p.reload();
    await nav(p, "People");
    await p.getByTestId("people-panel").getByText(/AI key …0001 works/).waitFor({ timeout: 8000 });
    return true;
  });
  await step("the owner can step over to their own desk and back to the company", async () => {
    await p.getByRole("button", { name: "My desk" }).click();
    await p.waitForSelector("#today-view h1", { timeout: 10000 });
    const h1 = await p.locator("#today-view h1").innerText();
    await p.getByRole("button", { name: "Manage", exact: true }).click();
    await p.waitForSelector("#manage-app-view", { timeout: 10000 });
    return { pass: /Dana Whitfield/.test(h1), detail: h1 };
  });

  // ---- Marcus, an account exec, at his desk ----
  const marcus = sheet.find((r) => r[1] === "marcus@oakline.example") || ["", "marcus@oakline.example", ""];
  const { ctx: mctx, p: m } = await open();
  await step("Marcus signs in with the sheet and asks his agent for a quote; it waits for his yes", async () => {
    await signIn(m, marcus[1], marcus[2]);
    await m.waitForSelector("#today-view h1", { timeout: 15000 });
    await m.getByLabel(/^Ask /).fill("Put together the quote for Harbor Dental, 12 task chairs");
    await m.getByRole("button", { name: "Send", exact: true }).click();
    await m.waitForSelector("#chat-spine-view", { timeout: 10000 });
    await m.getByText(/left it for your yes/).waitFor({ timeout: 30000 });
    await shot(m, "04-marcus-asks-for-a-quote");
    return true;
  });
  await mctx.close();

  // ---- Marcus on his phone at a job site, dark mode ----
  const { ctx: pctx, p: phone } = await open({ phone: true, dark: true });
  await step("on his phone Marcus sees the quote waiting and approves it with one tap", async () => {
    await signIn(phone, marcus[1], marcus[2]);
    await phone.waitForSelector("#today-view h1", { timeout: 15000 });
    await phone.getByText(/Harbor Dental/).first().waitFor({ timeout: 15000 });
    await shot(phone, "05-phone-approval-waiting");
    await phone.getByRole("button", { name: "Yes", exact: true }).first().click();
    await phone.getByText("You're all caught up").waitFor({ timeout: 15000 });
    await shot(phone, "06-phone-approved");
    return true;
  });
  await step("from his phone Marcus asks IT for help and the form is clean afterwards", async () => {
    await phone.getByRole("button", { name: /menu|navigation/i }).first().click();
    await phone.getByText("Need help", { exact: true }).first().click();
    await phone.fill("#help-summary", "Outlook keeps asking for my password");
    await phone.getByRole("button", { name: "Send request" }).click();
    await phone.getByText("Your requests").waitFor({ timeout: 15000 });
    await phone.waitForTimeout(400);
    const err = await phone.locator("#help-summary-error").isVisible();
    await shot(phone, "07-phone-help-sent");
    return { pass: !err, detail: `error shown=${err}` };
  });

  // ---- The owner answers the help request and sees an installer out ----
  await step("the owner sees Marcus's request in plain words and marks it solved with a note", async () => {
    await nav(p, "Help requests");
    await p.getByText("Outlook keeps asking for my password").first().click();
    await p.getByLabel("Note for the person who asked").fill("Reset your Outlook password from the email I sent. It works now.");
    await p.getByRole("button", { name: "Mark solved" }).click();
    await p.getByText(/^Solved: Reset your Outlook password/).waitFor({ timeout: 15000 });
    await shot(p, "08-help-solved");
    const t = await words(p);
    return { pass: !JARGON.test(t), detail: t.match(JARGON)?.[0] };
  });
  await step("Marcus sees it solved, with the owner's note", async () => {
    await phone.reload();
    await phone.waitForSelector("#today-view h1", { timeout: 15000 });
    await phone.getByRole("button", { name: /menu|navigation/i }).first().click();
    await phone.getByText("Need help", { exact: true }).first().click();
    await phone.getByText("Reset your Outlook password from the email I sent. It works now.").waitFor({ timeout: 10000 });
    await shot(phone, "09-phone-help-answered");
    return { pass: (await phone.getByText("Solved", { exact: true }).count()) >= 1 };
  });
  await pctx.close();

  await step("Rico leaves: the owner hands his work to Lena after one checklist, and Rico can no longer sign in", async () => {
    await nav(p, "People");
    const row = p.getByTestId("people-panel").locator("li").filter({ hasText: "Rico Vance" });
    await row.getByRole("button", { name: "Leaving" }).click();
    await row.locator("select").selectOption({ label: "Lena Ortiz" });
    await row.getByRole("button", { name: "Review" }).click();
    await p.getByTestId("people-pending").waitFor({ timeout: 15000 });
    await shot(p, "10-leaver-checklist");
    await p.getByRole("button", { name: "Yes, do it" }).click();
    await row.getByRole("button", { name: "Bring back" }).waitFor({ timeout: 15000 });
    await shot(p, "11-leaver-done");
    const rico = sheet.find((r) => r[1] === "rico@oakline.example");
    const before = errs.length;
    const status = await p.evaluate(([u, pw]) => fetch("/api/auth/login", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ username: u, password: pw }) }).then((x) => x.status), [rico[1], rico[2]]);
    errs.length = before; // the refused login is the point of the check, not an error
    return { pass: status === 401 || status === 403, detail: `rico login status ${status}` };
  });
  await step("the company and People pages in dark mode on a phone show the team, not computers, with nothing clipped or too small to tap", async () => {
    const { ctx, p: op } = await open({ phone: true, dark: true });
    await signIn(op, "dana", "Oakline-Owner-2026!");
    await op.waitForSelector("#manage-app-view", { timeout: 15000 });
    await op.waitForTimeout(800);
    await shot(op, "12-owner-phone-dark");
    const t = await op.locator("#manage-app-view").innerText();
    await op.getByRole("button", { name: "See everyone" }).click();
    await op.getByTestId("people-panel").waitFor({ timeout: 8000 });
    await op.waitForTimeout(500);
    const m = await op.evaluate(MEASURE);
    await shot(op, "13-owner-phone-people");
    await ctx.close();
    const tidy = m.docOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.textClipped === 0;
    return { pass: /Marcus Bell/.test(t) && !/computers/i.test(t) && tidy, detail: `overflow ${m.docOverflow} small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} ${m.lowSample.join("|")} clipped ${m.textClipped}` };
  });
  await step("the owner shares the estimating app and Marcus opens it inside his Library page, where it works", async () => {
    // A real web app on its own address, the way the office desk or the warehouse board run.
    const http = await import("node:http");
    const app = http.createServer((req, res) => {
      if (req.url !== "/") return res.writeHead(204).end();
      res.writeHead(200, { "Content-Type": "text/html" }).end('<!doctype html><title>Estimator</title><h1>Furniture estimator</h1><button id="go" onclick="document.getElementById(\'out\').textContent=\'Quote ready: $1,240.00\'">Get a quote</button><p id="out"></p>');
    });
    const appPort = await new Promise((r) => app.listen(0, "127.0.0.1", () => r(app.address().port)));
    try {
      const pub = await octx.request.post(BASE + "api/library/apps", { data: { name: "Furniture estimator", description: "Prices a quote from a request.", url: `http://127.0.0.1:${appPort}/`, auto_install: true } });
      const { ctx, p: mm } = await open();
      await signIn(mm, marcus[1], marcus[2]);
      await mm.waitForSelector("#today-view h1", { timeout: 15000 });
      await mm.getByRole("button", { name: /menu|navigation/i }).first().click().catch(() => {});
      await mm.getByRole("button", { name: "Library", exact: true }).first().click();
      await mm.getByRole("button", { name: "Open", exact: true }).first().click();
      const frame = mm.frameLocator('iframe[title="Furniture estimator"]');
      await frame.getByRole("heading", { name: "Furniture estimator" }).waitFor({ timeout: 10000 });
      await frame.getByRole("button", { name: "Get a quote" }).click();
      await frame.getByText("Quote ready: $1,240.00").waitFor({ timeout: 5000 });
      await shot(mm, "11-app-in-library");
      await ctx.close();
      return { pass: pub.ok(), detail: `publish ${pub.status()}` };
    } finally {
      app.close();
    }
  });
  await octx.close();
  await step("no page errors and no unexpected 4xx/5xx during the whole day", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
} finally {
  if (browser) await browser.close();
  stop();
}
report("workday", checks);
