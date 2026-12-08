// accounts.mjs: the real per-person sign-in flow on a real server with accounts, as an owner would use it on day one.
// Admin signs in, adds three people from Settings, sets a personal model key, runs a backup; one of the new people
// signs in and sees only their own workspace. Everything here is the shipped UI against the shipped binary.
import { signIns } from "./sheet.mjs";
import { chromium } from "playwright-core";
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { CHROME, OUT, ROOT, ZERO_GPU_ARGS, report } from "./fixture.mjs";
import { MEASURE } from "./measure.mjs";

const BIN = path.join(process.env.CARGO_TARGET_DIR || path.join(ROOT, "target"), "debug/ergon");
const RUN = path.join(OUT, "run-accounts");
const SHOTS = path.join(OUT, "accounts");
fs.rmSync(RUN, { recursive: true, force: true });
fs.mkdirSync(path.join(RUN, "home"), { recursive: true });
fs.mkdirSync(SHOTS, { recursive: true });

const port = await new Promise((res, rej) => {
  const s = net.createServer().once("error", rej).listen(0, "127.0.0.1", () => {
    const { port } = s.address();
    s.close(() => res(port));
  });
});
const BASE = `http://127.0.0.1:${port}/`;
const ADMIN_PASS = "Owner-pass-long-1!";
const log = fs.openSync(path.join(RUN, "app.log"), "w");
const server = spawn(BIN, ["--no-open", "--host", "127.0.0.1", "--port", String(port)], {
  cwd: ROOT,
  detached: true,
  stdio: ["ignore", log, log],
  env: {
    PATH: "/usr/bin:/bin",
    HOME: path.join(RUN, "home"),
    TMPDIR: RUN,
    TZ: "UTC",
    LANG: "C.UTF-8",
    ERGON_DATA_DIR: path.join(RUN, "data"),
    ERGON_ADMIN_USER: "owner",
    ERGON_ADMIN_PASSWORD: ADMIN_PASS,
    ERGON_ADMIN_NAME: "Olivia Owner",
    ERGON_AUTH_REQUIRED: "1",
    ...(process.env.E2E_MANAGER_MODE === "1" ? { ERGON_MODE: "manager" } : {}),
    ERGON_DISABLE_HOST_APP_SCAN: "1",
    ERGON_UPDATE_MODE: "off",
    ERGON_MODEL_BASE_URL: "http://127.0.0.1:9",
    ERGON_MODEL_API_KEY: "stub",
  },
});
const stop = () => {
  try {
    process.kill(-server.pid, "SIGTERM");
  } catch {}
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
  }
};

let browser;
try {
  for (let i = 0; i < 60; i++) {
    if (await fetch(BASE + "api/health").then((r) => r.ok, () => false)) break;
    await new Promise((r) => setTimeout(r, 300));
  }
  browser = await chromium.launch({ headless: true, executablePath: CHROME, args: ZERO_GPU_ARGS });
  const open = async (theme = "light") => {
    const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: theme });
    await ctx.addInitScript((t) => {
      try {
        localStorage.setItem("ergon-theme", t);
      } catch {}
    }, theme);
    const p = await ctx.newPage();
    p.on("pageerror", (e) => errs.push("pageerror " + e.message));
    p.on("response", (r) => {
      // A 401 from /api/* before anyone has signed in is the sign-in gate working.
      if (r.status() >= 400 && !(r.status() === 401 && r.url().includes("/api/"))) errs.push(`HTTP ${r.status()} ${r.url()}`);
    });
    return { ctx, p };
  };
  const signIn = async (p, user, pass) => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-user", { timeout: 15000 });
    await p.fill("#auth-user", user);
    await p.fill("#auth-pass", pass);
    await p.getByRole("button", { name: "Sign in", exact: true }).click();
  };
  const openSettings = async (p) => {
    await p.locator('[data-thing="settings"]').first().click();
    await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
    await p.waitForTimeout(700);
    const more = p.getByTestId("advanced-settings").getByRole("button", { name: /More settings/ });
    await more.click();
    await p.waitForSelector('[data-testid="advanced-settings"] [role="button"][aria-expanded="true"]', { timeout: 4000 });
  };

  const { ctx: actx, p } = await open();
  await step("a visitor with no account sees the sign-in page, not the workspace", async () => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-user", { timeout: 15000 });
    const h1 = await p.locator("h1").first().innerText();
    const composer = await p.locator("#composer-input").count();
    return { pass: /Sign in to Ergon/.test(h1) && composer === 0, detail: `h1="${h1}" composer=${composer}` };
  });
  await step("a wrong password is refused with a plain message", async () => {
    await p.fill("#auth-user", "owner");
    await p.fill("#auth-pass", "not-the-password");
    await p.getByRole("button", { name: "Sign in", exact: true }).click();
    await p.waitForSelector('[role="alert"]', { timeout: 8000 });
    const t = await p.locator('[role="alert"]').first().innerText();
    return { pass: t.trim().length > 5 && !/\{|stack|panic/i.test(t), detail: t.slice(0, 80) };
  });
  await step("the administrator signs in to the Command Center and is greeted by name", async () => {
    await p.fill("#auth-pass", ADMIN_PASS);
    await p.getByRole("button", { name: "Sign in", exact: true }).click();
    await p.waitForSelector("#manage-app-view, #today-view", { timeout: 15000 }).catch(async (e) => {
      await p.screenshot({ path: `${SHOTS}/admin-after-sign-in-FAILED.png` });
      const body = (await p.locator("body").innerText()).replace(/\s+/g, " ").slice(0, 300);
      throw new Error(`no workspace after sign-in; url=${p.url()} page="${body}"`);
    });
    await p.waitForTimeout(800);
    const heads = await p.evaluate(() => [...document.querySelectorAll("h1,[role=status]")].map((e) => e.innerText.trim()));
    // A new company has adopted nothing, so the weekly section must not claim Ergon got better.
    const week = await p.getByTestId("improve-panel").getAttribute("aria-label", { timeout: 15000 });
    await p.screenshot({ path: `${SHOTS}/admin-first-screen.png` });
    return { pass: heads.includes("Your company today") && heads.some((h) => /^Hi Olivia Owner/.test(h)) && week === "Ergon this week", detail: JSON.stringify([...heads, week]) };
  });

  let sheet = [];
  await step("People: the administrator sets three people up, approves the checklist and gets a one-time sign-in link for each", async () => {
    await p.getByRole("button", { name: "People", exact: true }).first().click();
    await p.getByTestId("people-panel").waitFor({ timeout: 8000 });
    await p.fill("#people-lines", "Janis Stewart, janis@example.com\nSasha Petrova, sasha@example.com\nJoe Alvarez, joe@example.com");
    await p.getByRole("button", { name: /Review 3 people/ }).click();
    await p.getByTestId("people-pending").waitFor({ timeout: 15000 });
    await p.getByRole("button", { name: "Yes, do it" }).click();
    await p.getByTestId("people-created").waitFor({ timeout: 30000 });
    sheet = await signIns(p);
    const usernames = sheet.map((r) => r[1]).join(",");
    const linked = (await p.getByTestId("people-created").getByRole("button", { name: /^Copy the link for/ }).count()) === sheet.length;
    const where = (await p.getByTestId("people-created").innerText()).includes(new URL(BASE).origin);
    const listed = await p.getByTestId("people-panel").locator("li").count();
    return { pass: sheet.length === 3 && usernames === "janis@example.com,sasha@example.com,joe@example.com" && linked && where && listed >= 4, detail: `${usernames} where=${where} listed=${listed}` };
  });
  await step("Settings → Backups: daily backups are already on, and Back up now produces a downloadable copy", async () => {
    await openSettings(p);
    await p.getByTestId("backups-panel").scrollIntoViewIfNeeded();
    await p.getByRole("button", { name: "Back up now" }).click();
    await p.getByTestId("backups-panel").locator("a[download]").first().waitFor({ timeout: 20000 });
    await p.getByRole("button", { name: "Turn daily backups off" }).waitFor({ timeout: 8000 });
    const href = await p.getByTestId("backups-panel").locator("a[download]").first().getAttribute("href");
    return { pass: /\/api\/backups\/download\?name=/.test(href || ""), detail: href };
  });
  await step("Settings → Backups: Restore shows the checklist first, Not now changes nothing, Yes puts the backup back and the people stay", async () => {
    const panel = p.getByTestId("backups-panel");
    await panel.scrollIntoViewIfNeeded();
    const restore = () => panel.getByRole("button", { name: /^Restore ergon-backup-/ }).first();
    await restore().click();
    await p.getByTestId("backups-restore").waitFor({ timeout: 15000 });
    const asked = await p.getByTestId("backups-restore").innerText();
    await panel.screenshot({ path: `${SHOTS}/backups-restore.png` });
    await p.getByRole("button", { name: "Not now" }).click();
    await p.getByTestId("backups-restore").waitFor({ state: "detached", timeout: 8000 });
    await restore().click();
    await p.getByTestId("backups-restore").waitFor({ timeout: 15000 });
    await p.getByRole("button", { name: "Yes, restore it" }).click();
    await p.getByText(/^Restored\. Everything is back/).waitFor({ timeout: 60000 });
    await p.getByTestId("backups-restore").waitFor({ state: "detached", timeout: 8000 });
    const users = await p.evaluate(async () => (await (await fetch("/api/auth/users")).json()).users.map((u) => u.username));
    const safety = await panel.getByRole("button", { name: /^Restore pre-restore-/ }).count();
    return { pass: /Restore the backup from/.test(asked) && users.includes("janis@example.com") && users.length >= 4 && safety === 1, detail: `asked="${asked.split("\n")[0]}" users=${users.length} safety=${safety}` };
  });
  await step("Settings with the admin panels has no layout, contrast or target-size problems", async () => {
    await p.getByTestId("backups-panel").scrollIntoViewIfNeeded();
    const m = await p.evaluate(MEASURE);
    await p.screenshot({ path: `${SHOTS}/admin-settings.png` });
    const pass = m.docOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.textClipped === 0;
    return { pass, detail: `small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} ${m.lowSample.join("|")} unnamed ${m.unnamed.length} clipped ${m.textClipped}` };
  });
  await step("an enrollment code is created for the selected employee", async () => {
    await p.goto(BASE + "manage");
    await p.waitForSelector("#manage-app-view", { timeout: 15000 });
    await p.getByRole("button", { name: "Advanced", exact: true }).first().click();
    await p.getByRole("button", { name: "Computers", exact: true }).first().click();
    await p.getByRole("button", { name: /Add a computer/ }).first().click();
    const select = p.getByLabel("Employee account");
    await select.locator('option').filter({ hasText: "Janis Stewart" }).waitFor({ state: "attached" });
    await select.selectOption({ label: "Janis Stewart (janis@example.com)" });
    const users = await p.evaluate(async () => (await (await fetch('/api/auth/users')).json()).users);
    const expected = users.find((u) => u.username === "janis@example.com").person_id;
    const posted = p.waitForRequest((r) => r.url().endsWith('/api/management/installer/token') && r.method() === 'POST');
    await p.getByRole("button", { name: "Create pairing code" }).click();
    const request = await posted;
    await p.getByTestId("pairing-code").waitFor();
    const payload = request.postDataJSON();
    return { pass: payload.owner_person_id === expected, detail: `selected account matches=${payload.owner_person_id === expected}` };
  });
  await actx.close();

  const emp = sheet[0] || ["", "janis@example.com", ""];
  const { ctx: ectx, p: ep } = await open();
  await step("a new employee signs in with a password and sees only their own workspace", async () => {
    await signIn(ep, emp[1], emp[2]);
    await ep.waitForSelector("#today-view h1", { timeout: 15000 });
    await ep.waitForTimeout(800);
    const h1 = await ep.locator("#today-view h1").first().innerText();
    await openSettings(ep);
    const people = await ep.getByTestId("people-panel").count();
    const backups = await ep.getByTestId("backups-panel").count();
    const key = await ep.getByTestId("model-key-panel").count();
    await ep.screenshot({ path: `${SHOTS}/employee-settings.png` });
    return {
      pass: /^Good (morning|afternoon|evening), Janis$/.test(h1) && people === 0 && backups === 0 && key === 1,
      detail: `h1="${h1}" people=${people} backups=${backups} key=${key}`,
    };
  });
  await step("the employee changes the handed-out password, and the new one signs in while the old one does not", async () => {
    const NEW = "My-own-new-pass-77";
    const before = errs.length;
    await ep.getByTestId("password-panel").scrollIntoViewIfNeeded();
    await ep.fill("#pw-current", emp[2]);
    await ep.fill("#pw-new", NEW);
    await ep.fill("#pw-again", NEW);
    // Wait for the server's answer: hashing can take longer than any fixed sleep on a slow runner.
    const changed = ep.waitForResponse((x) => x.url().endsWith("/api/auth/password") && x.request().method() === "POST");
    await ep.getByRole("button", { name: "Change password" }).click();
    await changed;
    const r = await ep.evaluate(async ([u, oldp, newp]) => {
      const post = (pw) => fetch("/api/auth/login", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ username: u, password: pw }) }).then((x) => x.status);
      return [await post(oldp), await post(newp)];
    }, [emp[1], emp[2], NEW]);
    errs.length = before; // the deliberate failed login above is the point of the check
    return { pass: r[0] === 401 && r[1] === 200, detail: JSON.stringify(r) };
  });
  await step("an employee is refused the account list and the backups by the server itself", async () => {
    const before = errs.length;
    const r = await ep.evaluate(async () => {
      const a = await fetch("/api/auth/users");
      const b = await fetch("/api/backups");
      return [a.status, b.status];
    });
    errs.length = before; // these two 403s are the point of the check, not errors
    return { pass: r[0] === 403 && r[1] === 403, detail: JSON.stringify(r) };
  });
  await ectx.close();

  await step("no page errors and no unexpected 4xx/5xx during the whole flow", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
} finally {
  if (browser) await browser.close();
  stop();
}
report("accounts", checks);
