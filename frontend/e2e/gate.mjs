// gate.mjs: Ergon v0.51.0 UI gate for the shipped Chat / Live / Manage architecture.
//
// v0.51.0 reconciliation. The previous gate (v0.10.0-era, 127 checks) asserted a product that commit
// f973ade54 ("Rebuild frontend with house-frontend v2.0") deliberately removed: views/Paper.tsx (the Today
// face, #face-today / #brief-headline), views/Phone.tsx (#phone-*), views/Graph.tsx (svg#graph-svg),
// shell/{ConnectorsPanel,RoutinesPanel,PipelineBuilder,PluginsPanel,SkillsPanel,WorkspaceFiles,FileEditor,
// SettingsPanel,InspectorDrawer,CommandPalette,PersonSelect,Panels,Update,BackupsSection,SecuritySection,
// UsersAuthSection,SessionHubModal,SupportManagementModal,CheckpointCard,QualityBarControl}.tsx,
// chat/{Chat,Entry,LiveRunTimeline}.tsx, affect/*, components/arc/*, components/illos/* and
// components/telemetry/*. None of those features came back, so their checks are gone with them rather than
// re-added. What survived is asserted against the real v0.51 DOM: the composer, chat spine, sidebar, top bar,
// Live View, Settings / Inspector / Identity / Help / Voice sheets, the command menu, and the Management
// console on a real manager server.
//
// Selector hooks restored in the frontend (the gate is the contract): #composer-input (kept alongside
// data-composer-input), data-thing triggers (settings/help/file:*) with accessible names, [data-thing] on
// collapsed sidebar triggers, #chat-spine-view / #live-agent-view / #manage-app-view.
import { BASE, MANAGER_BASE, OUT as E2E_OUT, launch, reset, report, startManager } from "./fixture.mjs";
import { MEASURE } from "./measure.mjs";
import fs from "node:fs";

const OUT = `${E2E_OUT}/gate`;
fs.mkdirSync(OUT, { recursive: true });
const b = await launch();

const errs = [], checks = [];
const ok = (name, pass, detail = "") => {
  checks.push({ name, pass: !!pass, detail });
  console.log((pass ? "PASS " : "FAIL ") + name + (detail ? "  " + detail : ""));
};
// Every check is declared once, so the total is deterministic even when a step throws.
const step = async (name, fn) => {
  try {
    const r = await fn();
    if (r === true || r === undefined) ok(name, true);
    else ok(name, !!r.pass, r.detail || "");
  } catch (e) {
    ok(name, false, "threw: " + String(e && e.message ? e.message : e).split("\n")[0]);
  }
};

async function open(w, h, theme = "light", extra = {}) {
  const { uiMode = null, ...ctxOpts } = extra;
  const ctx = await b.newContext({ viewport: { width: w, height: h }, colorScheme: theme, hasTouch: w < 768, ...ctxOpts });
  await ctx.addInitScript(
    ({ t, m }) => {
      try {
        if (!localStorage.getItem("ergon-theme")) localStorage.setItem("ergon-theme", t);
        if (m) localStorage.setItem("ergon-ui-mode", m);
        else localStorage.removeItem("ergon-ui-mode");
      } catch {}
    },
    { t: theme, m: uiMode }
  );
  const p = await ctx.newPage();
  p.on("pageerror", (e) => errs.push(`${w}-${theme}: pageerror ${e.message}`));
  p.on("console", (m) => {
    if (m.type() === "error") errs.push(`${w}-${theme}: ${m.text().slice(0, 140)} @ ${m.location().url}`);
  });
  p.on("response", (r) => {
    if (r.status() >= 400) errs.push(`${w}-${theme}: HTTP ${r.status()} ${r.url()}`);
  });
  return { ctx, p };
}

const waitChat = (p) => p.waitForSelector("#composer-input", { timeout: 15000 });
const waitLive = (p) => p.waitForSelector("#live-agent-view", { timeout: 15000 });
const waitManage = (p) => p.waitForSelector("#manage-app-view", { timeout: 15000 });
const openSettings = async (p) => {
  if (!(await p.locator('[data-thing="settings"]').first().isVisible().catch(() => false))) {
    await p.getByRole("button", { name: "Open navigation menu" }).first().click();
    await p.waitForTimeout(400);
  }
  await p.locator('[data-thing="settings"]').first().click();
  await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
  await p.waitForTimeout(500);
};
const dialog = (p) => p.locator('[role="dialog"]:not([aria-hidden="true"])').last();

const measureDetail = (m) =>
  `overflow ${m.docOverflow}/${m.innerOverflow} small ${m.smallTargets} ${m.smallSample.join(" | ")} low ${m.lowContrast} ${m.lowSample.join(" | ")} unnamed ${m.unnamed.length} ${m.unnamed.join(" | ")} minFont ${m.minFont} minRatio ${m.minRatio} clipped ${m.textClipped} ${m.clipSample.join(" | ")}`;
const measurePass = (m) =>
  m.docOverflow <= 0 && m.innerOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.minFont >= 12 && m.textClipped === 0;

async function measure(label, url, waitSel, w, h, theme, prep) {
  const { ctx, p } = await open(w, h, theme);
  try {
    await p.goto(url);
    await waitSel(p);
    await p.waitForTimeout(700);
    if (prep) await prep(p);
    await p.waitForTimeout(400);
    const m = await p.evaluate(MEASURE);
    m.innerOverflow = await p.evaluate(() =>
      Math.max(0, ...[...document.querySelectorAll(".overflow-y-auto")].map((e) => e.scrollWidth - e.clientWidth))
    );
    await p.screenshot({ path: `${OUT}/measure-${label}-${theme}.png` });
    return { pass: measurePass(m), detail: measureDetail(m) };
  } finally {
    await ctx.close();
  }
}

// 1. Layout, contrast, target-size, font and text-clipping measurements on the shipped surfaces.
await reset();
for (const theme of ["light", "dark"]) {
  for (const [label, w, h, suffix, sel, prep] of [
    ["chat-1440", 1440, 900, "", waitChat, null],
    ["chat-1280", 1280, 800, "", waitChat, null],
    ["chat-768", 768, 1024, "", waitChat, null],
    ["chat-390", 390, 844, "", waitChat, null],
    ["chat-320", 320, 640, "", waitChat, null],
    ["live-1440", 1440, 900, "?face=live", waitLive, null],
    ["settings-1440", 1440, 900, "", waitChat, openSettings],
  ]) {
    await step(`measure ${label} ${theme}`, () => measure(label, BASE + suffix, sel, w, h, theme, prep));
  }
}

// 2. Chat spine: boot, composer, a real run through the stub model, and the reply actions.
await reset();
{
  const { ctx, p } = await open(1440, 900, "light");
  try {
    await p.goto(BASE);
    await waitChat(p);
    await p.waitForTimeout(900);

    await step("chat boots to the companion greeting with grouped starters and an empty composer", async () => {
      const r = await p.evaluate(() => ({
        h1: (document.querySelector("#chat-spine-view h1") || {}).innerText || "",
        groups: [...document.querySelectorAll("#chat-spine-view span")].map((e) => e.innerText.trim()),
        starters: [...document.querySelectorAll("#chat-spine-view button")].filter((e) => /Turns workspace notes|Audits line-item|Flags risks/.test(e.innerText)).length,
        draft: document.querySelector("#composer-input").value,
        sendDisabled: [...document.querySelectorAll("#chat-spine-view button")].some((e) => /Send task/.test(e.innerText) && e.disabled),
      }));
      // v0.51 first screen: the greeting is the three-question answer ("Your work today, <name>"), the starters follow.
      const pass = /^Your work today, .+/.test(r.h1) && r.groups.includes("Save time") && r.starters >= 3 && r.draft === "" && r.sendDisabled;
      return { pass, detail: `h1="${r.h1}" starters=${r.starters} draft="${r.draft}" sendDisabled=${r.sendDisabled}` };
    });

    await step("sidebar lists tasks and files, and every trigger has an accessible name", async () => {
      const r = await p.evaluate(() => {
        const nav = document.querySelector('nav[aria-label="Primary workspace navigation"]');
        const txt = nav ? nav.innerText : "";
        const named = (sel) => [...document.querySelectorAll(sel)].every((e) => (e.getAttribute("aria-label") || e.innerText || "").trim().length > 0);
        return {
          hasTasks: /Tasks/.test(txt),
          hasFiles: /Files/.test(txt),
          files: document.querySelectorAll('[data-thing^="file:"]').length,
          namedTriggers: named('[data-thing]'),
          namedButtons: named('nav[aria-label="Primary workspace navigation"] button'),
        };
      });
      const pass = r.hasTasks && r.hasFiles && r.files >= 1 && r.namedTriggers && r.namedButtons;
      return { pass, detail: JSON.stringify(r) };
    });

    await step("composer enables Send only with text, sends, and clears", async () => {
      const send = p.getByRole("button", { name: "Send task" });
      const before = await send.isDisabled();
      await p.locator("#composer-input").fill("Summarize the Q1 budget file");
      const after = await send.isDisabled();
      await send.click();
      await p.waitForTimeout(700);
      const draft = await p.locator("#composer-input").inputValue();
      const thread = await p.locator("#chat-spine-view").innerText();
      const pass = before === true && after === false && draft === "" && /Summarize the Q1 budget file/.test(thread);
      return { pass, detail: `disabled before=${before} after=${after} draft="${draft}"` };
    });

    await step("the run streams a tool step, writes a deliverable, and answers in the thread", async () => {
      await p.waitForFunction(
        () => /I wrote the supplier summary/.test(document.querySelector("#chat-spine-view").innerText),
        null,
        { timeout: 20000 }
      );
      const thread = await p.locator("#chat-spine-view").innerText();
      const pass = /Writing Supplier summary/.test(thread) && !/Tool: |write_document/.test(thread);
      return { pass, detail: thread.replace(/\s+/g, " ").slice(0, 160) };
    });

    await step("the finished reply offers Share with team, Run on a schedule, and Publish as interactive page", async () => {
      const names = ["Share with team", "Run on a schedule", "Publish as interactive page"];
      const counts = [];
      for (const n of names) counts.push(await p.getByRole("button", { name: n, exact: true }).count());
      return { pass: counts.every((c) => c >= 1), detail: JSON.stringify(counts) };
    });

    await step("share form refuses an unreviewed workflow, then posts and confirms", async () => {
      await p.getByRole("button", { name: "Share with team", exact: true }).first().click();
      await p.waitForTimeout(400);
      const form = p.locator("#chat-spine-view form").last();
      const submit = form.getByRole("button", { name: "Share with team", exact: true });
      const blocked = await submit.isDisabled();
      await form.locator('input[type="checkbox"]').check();
      const unblocked = !(await submit.isDisabled());
      await submit.click();
      await p.getByText("Shared workflow with your team.").first().waitFor({ state: "visible", timeout: 8000 });
      return { pass: blocked && unblocked, detail: `blocked=${blocked} unblocked=${unblocked}` };
    });

    await step("schedule picker posts a recurring routine and confirms the cadence", async () => {
      await p.getByRole("button", { name: "Run on a schedule", exact: true }).first().click();
      await p.waitForTimeout(400);
      await p.getByRole("button", { name: /Every morning/ }).first().click();
      await p.getByText(/Scheduled: Every morning at 8:30 AM/).first().waitFor({ state: "visible", timeout: 8000 });
      return { pass: true };
    });

    await step("work tracker sends a request and lets the user mark it done", async () => {
      await p.getByRole("button", { name: "Track work" }).first().click();
      await p.waitForTimeout(400);
      await p.getByLabel("What would you like help with?").fill("Review the invoice workbook");
      await p.getByRole("button", { name: "Send and track" }).click();
      await p.getByText("Work added to your tracker.", { exact: false }).first().waitFor({ state: "visible", timeout: 8000 });
      await p.getByRole("button", { name: "Track work" }).first().click();
      await p.getByRole("button", { name: "Mark done" }).first().click();
      await p.getByText("Marked as done.").first().waitFor({ state: "visible", timeout: 8000 });
      await p.getByRole("button", { name: "Close work tracker" }).click();
      return { pass: true };
    });

    await step("file selection uploads the actual bytes and attaches the file", async () => {
      const [chooser] = await Promise.all([
        p.waitForEvent("filechooser"),
        p.getByLabel("Attach files").click(),
      ]);
      await chooser.setFiles({ name: "work-order.txt", mimeType: "text/plain", buffer: Buffer.from("Cabinet hinge repair\n") });
      await p.getByRole("button", { name: "Remove work-order.txt" }).waitFor({ timeout: 8000 });
      const saved = await p.evaluate(async () => (await fetch("/api/files/content?path=work-order.txt&download=1")).text());
      await p.getByRole("button", { name: "Remove work-order.txt" }).click();
      return { pass: saved === "Cabinet hinge repair\n", detail: `bytes=${saved.length}` };
    });

    await step("file preview sheet opens a workspace CSV with rows and a download link", async () => {
      await p.locator('[data-thing="file:Q1 budget.csv"]').first().click();
      await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
      await p.waitForTimeout(700);
      const d = await dialog(p).innerText();
      const link = await dialog(p).getByRole("link", { name: "Download file" }).count();
      const pass = /Q1 budget\.csv/.test(d) && /Design/.test(d) && /4200/.test(d) && link === 1;
      await p.keyboard.press("Escape");
      await p.waitForTimeout(400);
      return { pass, detail: `downloadLinks=${link}` };
    });

    await step("picking a task in the sidebar opens the Live View for that run", async () => {
      await p.locator('nav[aria-label="Primary workspace navigation"] button').filter({ hasText: "Make a Q1 budget spreadsheet" }).first().click();
      await waitLive(p);
      const pass = (await p.locator("#live-agent-view").count()) === 1;
      await p.getByRole("tab", { name: "Chat" }).click();
      await waitChat(p);
      return { pass };
    });

    await step("the thread survives a reload", async () => {
      await p.reload();
      await waitChat(p);
      await p.waitForTimeout(900);
      const thread = await p.locator("#chat-spine-view").innerText();
      return { pass: /I wrote the supplier summary/.test(thread) };
    });
  } finally {
    await ctx.close();
  }
}

// 3. Sheets: Settings-only appearance (#67), experience mode, Inspector, Identity, Help, Voice, command menu.
await reset();
{
  const { ctx, p } = await open(1440, 900, "light");
  try {
    await p.goto(BASE);
    await waitChat(p);
    await p.waitForTimeout(800);

    await step("Light/Dark lives only inside Settings, never on the main chrome (#67)", async () => {
      const exposed = await p.evaluate(() => {
        const named = (n) => [...document.querySelectorAll("button")].filter((e) => (e.getAttribute("aria-label") || e.innerText || "").trim() === n).length;
        return { light: named("Light"), dark: named("Dark"), system: named("System"), appearance: document.querySelectorAll('[aria-label="Appearance"]').length };
      });
      await openSettings(p);
      const inside = await p.evaluate(() => {
        const d = [...document.querySelectorAll('[role="dialog"]')].filter((e) => e.getBoundingClientRect().width > 0).pop();
        const named = (n) => [...d.querySelectorAll("button")].filter((e) => (e.getAttribute("aria-label") || e.innerText || "").trim() === n).length;
        return { light: named("Light"), dark: named("Dark"), system: named("System") };
      });
      const pass = exposed.light + exposed.dark + exposed.system + exposed.appearance === 0 && inside.light === 1 && inside.dark === 1 && inside.system === 1;
      return { pass, detail: `exposed=${JSON.stringify(exposed)} inside=${JSON.stringify(inside)}` };
    });

    await step("Dark theme switches <html data-theme> and survives a reload", async () => {
      await p.getByRole("button", { name: "Dark", exact: true }).first().click();
      await p.waitForTimeout(400);
      const dark = await p.evaluate(() => document.documentElement.dataset.theme);
      await p.keyboard.press("Escape");
      await p.reload();
      await waitChat(p);
      await p.waitForTimeout(600);
      const persisted = await p.evaluate(() => ({ theme: document.documentElement.dataset.theme, stored: localStorage.getItem("ergon-theme") }));
      await openSettings(p);
      await p.getByRole("button", { name: "Light", exact: true }).first().click();
      await p.waitForTimeout(300);
      const back = await p.evaluate(() => document.documentElement.dataset.theme);
      return { pass: dark === "dark" && persisted.theme === "dark" && persisted.stored === "dark" && back === "light", detail: JSON.stringify({ dark, persisted, back }) };
    });

    await step("Advanced mode reveals the Inspector, Split, and the command menu", async () => {
      await p.getByRole("button", { name: /More tools/ }).first().click();
      await p.waitForTimeout(500);
      const mode = await p.evaluate(() => document.documentElement.dataset.uiMode);
      await p.keyboard.press("Escape");
      await p.waitForTimeout(500);
      const inspector = await p.getByRole("button", { name: /Inspector/ }).count();
      const cmdk = await p.getByRole("button", { name: "Open command menu" }).count();
      const split = await p.getByRole("button", { name: /Split/ }).count();
      return { pass: mode === "advanced" && inspector === 1 && cmdk >= 1 && split >= 1, detail: `mode=${mode} inspector=${inspector} cmdk=${cmdk} split=${split}` };
    });

    await step("Inspector opens with Harness, File Diffs, and Receipts tabs and renders real counters", async () => {
      await p.getByRole("button", { name: /Inspector/ }).first().click();
      await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
      await p.waitForTimeout(900);
      const tabs = await dialog(p).getByRole("tab").allInnerTexts();
      const harness = await dialog(p).innerText();
      const pass1 = tabs.join("|") === "Harness Evolution|File Diffs|SHA-256 Receipts" && /Active overlays/.test(harness) && /Reconciles/.test(harness);
      await dialog(p).getByRole("tab", { name: "File Diffs" }).click();
      await p.waitForTimeout(500);
      const diffs = await dialog(p).innerText();
      await dialog(p).getByRole("tab", { name: "SHA-256 Receipts" }).click();
      await p.waitForTimeout(700);
      const receipts = await dialog(p).innerText();
      await p.keyboard.press("Escape");
      await p.waitForTimeout(500);
      const pass = pass1 && (/No modified workspace files yet\.|View diff/.test(diffs)) && (/Completed runs generate SHA-256 receipts here\.|SHA-256/.test(receipts));
      return { pass, detail: `tabs=${tabs.join("|")}` };
    });

    await step("Identity sheet renames the companion and the sidebar and composer follow", async () => {
      await p.getByRole("button", { name: /^Customize / }).first().click();
      await p.waitForSelector("#companion-name", { timeout: 8000 });
      await p.waitForTimeout(400);
      await p.locator("#companion-name").fill("Wren");
      await p.getByRole("button", { name: "Save companion" }).click();
      await p.getByText("Saved Wren.").first().waitFor({ state: "visible", timeout: 8000 });
      await p.keyboard.press("Escape");
      await p.waitForTimeout(600);
      const r = await p.evaluate(() => ({
        sidebar: (document.querySelector('nav[aria-label="Primary workspace navigation"]') || {}).innerText || "",
        composer: (document.querySelector("#composer-input") || {}).getAttribute("aria-label") || "",
      }));
      const pass = /Wren/.test(r.sidebar) && r.composer === "Message Wren";
      return { pass, detail: JSON.stringify(r) };
    });

    await step("Help sheet files an IT ticket and confirms", async () => {
      await p.locator('[data-thing="help"]').first().click();
      await p.waitForSelector("#help-summary", { timeout: 8000 });
      await p.locator("#help-summary").fill("VPN drops when opening the finance drive");
      await p.getByRole("button", { name: "Send request" }).click();
      await p.getByText("Support ticket filed. IT can inspect it from Management.").first().waitFor({ state: "visible", timeout: 8000 });
      await p.keyboard.press("Escape");
      await p.waitForTimeout(400);
      return { pass: true };
    });

    await step("voice drawer opens and closes without a microphone", async () => {
      await p.getByRole("button", { name: /^Call / }).first().click();
      await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
      await p.waitForTimeout(600);
      const open = await dialog(p).count();
      await p.keyboard.press("Escape");
      await p.waitForTimeout(500);
      const closed = await p.locator('[role="dialog"]').count();
      return { pass: open === 1 && closed === 0, detail: `open=${open} closed=${closed}` };
    });

    await step("command menu opens with Cmd/Ctrl+K, filters, reports no match, and navigates", async () => {
      await p.keyboard.press("Control+k");
      await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
      await p.waitForTimeout(500);
      const all = await dialog(p).innerText();
      await dialog(p).getByRole("combobox").fill("Live");
      await p.waitForTimeout(400);
      await dialog(p).getByText("Open Live View").first().click();
      await waitLive(p);
      await p.getByRole("tab", { name: "Chat" }).click();
      await waitChat(p);
      await p.keyboard.press("Control+k");
      await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
      await dialog(p).getByRole("combobox").fill("zzzz-no-such-thing");
      await p.waitForTimeout(500);
      const empty = await dialog(p).innerText();
      await p.keyboard.press("Escape");
      await p.waitForTimeout(400);
      const pass = /Open .* chat/.test(all) && /Settings/.test(all) && /No matching items found\./.test(empty);
      return { pass, detail: `empty="${empty.replace(/\s+/g, " ").slice(0, 60)}"` };
    });

    await step("phone navigation drawer opens, names its triggers, and closes at 390", async () => {
      const m = await open(390, 844, "light");
      try {
        await m.p.goto(BASE);
        await waitChat(m.p);
        await m.p.waitForTimeout(700);
        await m.p.getByRole("button", { name: "Open navigation menu" }).first().click();
        await m.p.waitForTimeout(700);
        const visible = await m.p.locator('[data-thing="settings"]').first().isVisible();
        const titled = await m.p.getByText("Workspace navigation").count();
        await m.p.keyboard.press("Escape");
        await m.p.waitForTimeout(900);
        const gone = !(await m.p.locator('[data-thing="settings"]').first().isVisible().catch(() => false));
        return { pass: visible && titled >= 1 && gone, detail: `settings=${visible} title=${titled} closed=${gone}` };
      } finally {
        await m.ctx.close();
      }
    });
  } finally {
    await ctx.close();
  }
}

// 4. Management console, against a real manager server (an employee install refuses it by design).
await startManager();
{
  const { ctx, p } = await open(1440, 900, "light");
  try {
    await p.goto(MANAGER_BASE);
    await waitManage(p);
    await p.waitForTimeout(1500);

    await step("manager server boots the Control Center with all seven sections", async () => {
      const nav = await p.locator('nav[aria-label="Management operations"]').innerText();
      const want = ["Command Center", "Agent Delegations", "IT Triage", "Fleet & Nodes", "Growth & Pulse", "Readiness & Evals", "Governance & Audit"];
      const missing = want.filter((w) => !nav.includes(w));
      return { pass: missing.length === 0, detail: missing.length ? `missing ${missing.join(", ")}` : nav.replace(/\s+/g, " ").slice(0, 120) };
    });

    await step("Command Center answers the three questions and shows both queues", async () => {
      const r = await p.evaluate(() => ({
        heads: [...document.querySelectorAll("h1,h2,h3")].map((e) => e.innerText.trim()),
      }));
      const want = ["Needs you now", "Agent work since you last looked", "Cost and modeled value", "Recent delegated swarms", "Urgent employee escalations"];
      const missing = want.filter((h) => !r.heads.includes(h));
      return { pass: missing.length === 0 && r.heads.some((h) => /^Your work today, .+/.test(h)), detail: missing.length ? `missing ${missing.join(", ")} in ${JSON.stringify(r.heads)}` : "" };
    });

    await step("Agent Delegations lists company and hub swarms", async () => {
      await p.getByRole("button", { name: "Agent Delegations", exact: true }).first().click();
      await p.waitForTimeout(900);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      return { pass: heads.includes("All company & hub swarms"), detail: heads.join("|") };
    });

    await step("IT Triage renders the ticket queue", async () => {
      await p.locator('nav[aria-label="Management operations"] button').filter({ hasText: "IT Triage" }).first().click();
      await p.waitForTimeout(900);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const tableView = await p.getByRole("button", { name: "Table view" }).count();
      return { pass: heads.includes("Ticket triage queue") && tableView >= 1, detail: `tableView=${tableView}` };
    });

    await step("Fleet & Nodes renders the workstation roster and enrollment", async () => {
      await p.getByRole("button", { name: "Fleet & Nodes", exact: true }).first().click();
      await p.waitForTimeout(900);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const add = await p.getByRole("button", { name: /Add employee workstation/ }).count();
      return { pass: heads.includes("Enrolled employee workstations") && add >= 1, detail: `add=${add}` };
    });

    await step("Growth & Pulse renders pulse, priorities, experiment loops, economics, triggers, and team assistants", async () => {
      await p.getByRole("button", { name: "Growth & Pulse", exact: true }).first().click();
      await p.waitForTimeout(1200);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const want = ["Institutional Pulse", "Economic Leverage Priorities", "Rapid Experiment Loops", "AI Economics & Routing", "Automatic Event Triggers", "Team Assistants Governance"];
      const missing = want.filter((w) => !heads.includes(w));
      return { pass: missing.length === 0, detail: missing.length ? `missing ${missing.join(", ")}` : heads.join("|") };
    });

    await step("Readiness & Evals renders the six-dimension scorecard, champions, and blind benchmarks", async () => {
      await p.getByRole("button", { name: "Readiness & Evals", exact: true }).first().click();
      await p.waitForTimeout(1200);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const want = ["6-Dimension Workspace Readiness", "Team Champions", "Private Blind Benchmarks"];
      const missing = want.filter((w) => !heads.includes(w));
      const champion = await p.getByLabel("Champion name").count();
      const benchmark = await p.getByLabel("Benchmark title").count();
      return { pass: missing.length === 0 && champion === 1 && benchmark === 1, detail: `missing=${missing.join(",")} champion=${champion} benchmark=${benchmark}` };
    });

    await step("Connections lists each app with its honest status, a read-only default and approval on every write", async () => {
      await p.getByRole("button", { name: "Connections", exact: true }).first().click();
      await p.getByTestId("connection-microsoft-365").waitFor({ timeout: 8000 }).catch(() => {});
      const card = (id) => p.getByTestId(`connection-${id}`);
      const m365 = await card("microsoft-365").innerText().catch(() => "");
      const slack = await card("slack").innerText().catch(() => "");
      const readOnly = await card("microsoft-365").getByRole("radio", { name: /Read only/ }).isChecked().catch(() => false);
      const signInOff = await card("microsoft-365").getByRole("button", { name: "Sign in as me" }).isDisabled().catch(() => false);
      const pass = /Built/.test(m365) && /Needs your yes/.test(m365) && /Not yet proven/.test(slack) && /Cannot be connected yet/.test(slack) && readOnly && signInOff;
      return { pass, detail: `m365Built=${/Built/.test(m365)} slack=${/Not yet proven/.test(slack)} readOnlyDefault=${readOnly} signInOffUntilSaved=${signInOff}` };
    });

    await step("Governance & Audit renders the pinned hub key and the isolation boundary", async () => {
      await p.getByRole("button", { name: "Governance & Audit", exact: true }).first().click();
      await p.getByText("Pinned Hub Ed25519").first().waitFor({ timeout: 8000 }).catch(() => {});
      await p.getByText(/4-layer\s+isolation/i).first().waitFor({ timeout: 8000 }).catch(() => {});
      await p.waitForTimeout(400);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const text = await p.locator("body").innerText();
      const pass = heads.includes("Hub security boundary & separation") && /Pinned Hub Ed25519/.test(text) && /4-layer\s+isolation/i.test(text);
      return { pass, detail: `key=${/Pinned Hub Ed25519/i.test(text)} layers=${/4-layer\s+isolation/i.test(text)} ${heads.join("|")}` };
    });

    await step("the Management console loads with zero 4xx/5xx and zero console or page errors", async () => {
      const before = errs.length;
      await p.getByRole("button", { name: "Command Center", exact: true }).first().click();
      await p.waitForTimeout(1000);
      const fresh = errs.slice(before);
      return { pass: fresh.length === 0, detail: fresh.slice(0, 3).join(" | ") };
    });
  } finally {
    await ctx.close();
  }
}

for (const theme of ["light", "dark"]) {
  await step(`measure manage-1440 ${theme}`, () => measure("manage-1440", MANAGER_BASE, waitManage, 1440, 900, theme, null));
}

// 5. Cross-cutting: the employee-side management refusal, reduced motion, and a clean console.
await step("/manage on an employee install explains itself and calls no management API", async () => {
  const { ctx, p } = await open(1440, 900, "light");
  try {
    const before = errs.length;
    const seen = [];
    p.on("request", (r) => /\/api\/management\//.test(r.url()) && seen.push(r.url()));
    await p.goto(BASE + "manage");
    await p.waitForTimeout(1500);
    const text = await p.locator("body").innerText();
    const fresh = errs.slice(before);
    const pass = /Management console is not available on this device/.test(text) && seen.length === 0 && fresh.length === 0;
    return { pass, detail: `managementRequests=${seen.length} errors=${fresh.length}` };
  } finally {
    await ctx.close();
  }
});

await step("reduced motion: no endless motion", async () => {
  const { ctx, p } = await open(1440, 900, "light", { reducedMotion: "reduce" });
  try {
    await p.goto(BASE);
    await waitChat(p);
    await p.waitForTimeout(1200);
    const endless = await p.evaluate(() =>
      document.getAnimations().filter((a) => {
        const t = a.effect && a.effect.getComputedTiming ? a.effect.getComputedTiming() : null;
        return t && t.iterations === Infinity && t.duration > 0;
      }).length
    );
    return { pass: endless === 0, detail: `endless=${endless}` };
  } finally {
    await ctx.close();
  }
});

await step("no console errors, page errors, or 4xx/5xx across the whole gate", async () => {
  return { pass: errs.length === 0, detail: errs.slice(0, 5).join(" | ") };
});

await b.close();
report("gate", checks);
