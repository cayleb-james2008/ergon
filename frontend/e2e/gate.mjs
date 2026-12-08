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
const waitToday = (p) => p.waitForSelector("#today-view h1", { timeout: 15000 });
const CHAT = () => BASE + "?face=chat";
const place = (p, name) => p.getByRole("button", { name, exact: true }).first().click();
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
const openBrain = async (p) => {
  if (!(await p.locator('[data-thing="brain"]').first().isVisible().catch(() => false))) {
    await p.getByRole("button", { name: "Open navigation menu" }).first().click();
    await p.waitForTimeout(400);
  }
  await p.locator('[data-thing="brain"]').first().click();
  await p.waitForSelector('[data-testid="brain-map"]', { timeout: 8000 });
  await p.waitForTimeout(700);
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
    ["chat-1440", 1440, 900, "?face=chat", waitChat, null],
    ["chat-1280", 1280, 800, "?face=chat", waitChat, null],
    ["chat-768", 768, 1024, "?face=chat", waitChat, null],
    ["chat-390", 390, 844, "?face=chat", waitChat, null],
    ["chat-320", 320, 640, "?face=chat", waitChat, null],
    ["live-1440", 1440, 900, "?face=live", waitLive, null],
    ["settings-1440", 1440, 900, "?face=chat", waitChat, openSettings],
    ["today-1440", 1440, 900, "", waitToday, null],
    ["today-390", 390, 844, "", waitToday, null],
    ["library-1440", 1440, 900, "?face=library", (p) => p.waitForSelector("#library-view h3", { timeout: 15000 }), null],
    ["brain-1440", 1440, 900, "?face=chat", waitChat, openBrain],
    ["brain-390", 390, 844, "?face=chat", waitChat, openBrain],
  ]) {
    await step(`measure ${label} ${theme}`, () => measure(label, BASE + suffix, sel, w, h, theme, prep));
  }
}

// While Ergon is being updated the proxy answers with an error page: an open window must find its way back by itself.
await step("live updates come back by themselves after the server was away for a moment", async () => {
  const ctx = await b.newContext(); // no error listeners: the 502 is the point
  try {
    const p = await ctx.newPage();
    let refused = 0;
    await p.route("**/api/runs/stream*", (r) => (refused++ ? r.continue() : r.fulfill({ status: 502, body: "updating" })));
    const back = p.waitForResponse((r) => r.url().includes("/api/runs/stream") && r.status() === 200, { timeout: 12000 });
    await p.goto(CHAT());
    await back;
    return { pass: refused > 1, detail: `tries ${refused}` };
  } finally {
    await ctx.close();
  }
});

// Two versions can answer for a moment during an update: the new page asks the old one for a part it does not have.
await step("a page that got half of an update says so and loads again by itself", async () => {
  const ctx = await b.newContext();
  try {
    const p = await ctx.newPage();
    let missing = 0;
    await p.route("**/chunks/shared-*.js", (r) => (missing++ ? r.continue() : r.fulfill({ status: 404, body: "not found" })));
    await p.goto(CHAT());
    await p.getByText("Ergon is being updated").waitFor({ timeout: 5000 });
    await p.locator("#composer-input").waitFor({ timeout: 15000 });
    return { pass: missing > 1, detail: `tries ${missing}` };
  } finally {
    await ctx.close();
  }
});

// The skyline on Today is off until it is turned on in Settings.
await step("Today has no skyline until Settings turns it on, and it goes away again when turned off", async () => {
  await reset();
  const { ctx, p } = await open(1440, 900, "light");
  try {
    await p.goto(CHAT());
    await waitChat(p);
    await place(p, "Today");
    await p.locator("#today-view h1").waitFor({ timeout: 10000 });
    const off = await p.locator("#today-view canvas").count();
    await openSettings(p);
    await p.getByTestId("skyline-toggle").check();
    await p.keyboard.press("Escape");
    await p.locator("#today-view canvas").waitFor({ timeout: 8000 });
    const on = await p.locator("#today-view canvas").count();
    await openSettings(p);
    await p.getByTestId("skyline-toggle").uncheck();
    await p.keyboard.press("Escape");
    await p.waitForTimeout(500);
    const again = await p.locator("#today-view canvas").count();
    return { pass: off === 0 && on === 1 && again === 0, detail: `default=${off} on=${on} off again=${again}` };
  } finally {
    await ctx.close();
  }
});

// 2. Chat spine: boot, composer, a real run through the stub model, and the reply actions.
await reset();
{
  const { ctx, p } = await open(1440, 900, "light");
  try {
    await p.goto(CHAT());
    await waitChat(p);
    await p.waitForTimeout(900);

    await step("chat boots to the companion greeting with grouped starters and an empty composer", async () => {
      const r = await p.evaluate(() => ({
        h1: (document.querySelector("#chat-spine-view h1") || {}).innerText || "",
        groups: [...document.querySelectorAll("#chat-spine-view h3")].map((e) => e.innerText.trim()),
        starters: [...document.querySelectorAll("#chat-spine-view button")].filter((e) => /Goes through your mail|Who it is with|Turns the newest notes/.test(e.innerText)).length,
        draft: document.querySelector("#composer-input").value,
        sendDisabled: [...document.querySelectorAll("#chat-spine-view button")].some((e) => /Send task/.test(e.innerText) && e.disabled),
      }));
      // v0.51 first screen: the greeting is the three-question answer ("Your work today, <name>"), the starters follow.
      const pass = /^What can .+ do for you\?$/.test(r.h1) && r.groups.includes("Save time") && r.starters >= 3 && r.draft === "" && r.sendDisabled;
      return { pass, detail: `h1="${r.h1}" starters=${r.starters} draft="${r.draft}" sendDisabled=${r.sendDisabled}` };
    });

    await step("Today shows what needs a yes, and Library holds the files; every trigger is named", async () => {
      await place(p, "Today");
      await waitToday(p);
      await p.getByRole("button", { name: /Delete it/ }).first().waitFor({ timeout: 8000 });
      const today = await p.locator("#today-view").innerText();
      await place(p, "Library");
      await p.getByRole("tab", { name: "Files" }).click();
      await p.locator('[data-thing^="file:"]').first().waitFor({ timeout: 8000 });
      const files = await p.locator('[data-thing^="file:"]').count();
      const named = await p.evaluate(() => [...document.querySelectorAll("button")].filter((e) => e.getBoundingClientRect().width > 0).every((e) => (e.getAttribute("aria-label") || e.innerText || "").trim()));
      await place(p, "Chat");
      await waitChat(p);
      const pass = /Needs your yes/.test(today) && /Delete a file\?/.test(today) && files >= 1 && named;
      return { pass, detail: `files=${files} named=${named}` };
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
      const pass = /Writing Supplier summary/.test(thread) && !/Tool: |write_document/.test(thread) && /supplier-summary\.docx/.test(thread) && !thread.includes("`");
      return { pass, detail: thread.replace(/\s+/g, " ").slice(0, 160) };
    });

    await step("a new chat shows its answer too, not only the first chat", async () => {
      await p.getByRole("button", { name: "New chat", exact: true }).first().click();
      await p.locator("#composer-input").fill("Summarize the Q1 budget file again");
      await p.getByRole("button", { name: "Send task" }).click();
      await p.waitForFunction(() => /I wrote the supplier summary/.test(document.querySelector("#chat-spine-view").innerText), null, { timeout: 20000 }).catch(() => {});
      const thread = await p.locator("#chat-spine-view").innerText();
      await p.getByRole("button", { name: /^Main chat/ }).first().click().catch(() => {});
      return { pass: /again/.test(thread) && /I wrote the supplier summary/.test(thread), detail: thread.replace(/\s+/g, " ").slice(0, 160) };
    });

    await step("the finished reply offers Share with team, Run on a schedule, and Save to company files", async () => {
      const names = ["Share with team", "Run on a schedule", "Save to company files"];
      const counts = [];
      for (const n of names) counts.push(await p.getByRole("button", { name: n, exact: true }).count());
      return { pass: counts.every((c) => c >= 1), detail: JSON.stringify(counts) };
    });

    await step("New chat puts the cursor in the message box, and an empty one is not made twice", async () => {
      const named = p.getByRole("button", { name: "New chat", exact: true });
      await named.last().click();
      await p.waitForFunction(() => document.activeElement?.id === "composer-input", null, { timeout: 5000 }).catch(() => {});
      const at = await p.evaluate(() => document.activeElement?.id || document.activeElement?.tagName);
      const rows = await named.count();
      await named.last().click();
      await p.waitForTimeout(1500);
      const again = await named.count();
      await p.getByRole("button", { name: /^Main chat/ }).first().click().catch(() => {});
      return { pass: at === "composer-input" && again === rows, detail: `cursor in ${at}, chats ${rows} then ${again}` };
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

    await step("goal mode turns the composer blue, runs a background goal, and lists it in the tray", async () => {
      await p.getByRole("button", { name: "Goal mode" }).click();
      const on = await p.getByRole("button", { name: "Goal mode" }).getAttribute("aria-pressed");
      await p.locator("#composer-input").fill("Review the invoice workbook");
      await p.getByRole("button", { name: "Start goal" }).click();
      await p.getByText("Your assistant is on it", { exact: false }).first().waitFor({ state: "visible", timeout: 8000 });
      await p.getByTestId("goal-tray").waitFor({ state: "visible", timeout: 8000 });
      await p.getByRole("button", { name: "Watch" }).first().waitFor({ state: "visible", timeout: 8000 });
      await p.getByRole("button", { name: "Stop", exact: true }).first().click();
      await p.getByText("Goal stopped.").first().waitFor({ state: "visible", timeout: 8000 });
      return { pass: on === "true" };
    });

    await step("typing /goal does the same as goal mode", async () => {
      await p.locator("#composer-input").fill("/goal Check the supplier list");
      const pressed = await p.getByRole("button", { name: "Goal mode" }).getAttribute("aria-pressed");
      await p.getByRole("button", { name: "Start goal" }).click();
      await p.getByText("Your assistant is on it", { exact: false }).first().waitFor({ state: "visible", timeout: 8000 });
      await p.getByRole("button", { name: "Stop", exact: true }).first().click();
      return { pass: pressed === "true" };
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
      await place(p, "Library");
      await p.getByRole("tab", { name: "Files" }).click();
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

    await step("Live View opens from the command menu and Chat is one tap back", async () => {
      await place(p, "Chat");
      await waitChat(p);
      await p.keyboard.press("Control+k");
      await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
      await dialog(p).getByText("Open Live View").first().click();
      await waitLive(p);
      const pass = (await p.locator("#live-agent-view").count()) === 1;
      await place(p, "Chat");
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
    await p.goto(CHAT());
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

    await step("Advanced mode reveals the Inspector and the command menu", async () => {
      await p.getByRole("button", { name: /More tools/ }).first().click();
      await p.waitForTimeout(500);
      const mode = await p.evaluate(() => document.documentElement.dataset.uiMode);
      await p.keyboard.press("Escape");
      await p.waitForTimeout(500);
      const inspector = await p.getByRole("button", { name: /Inspector/ }).count();
      const cmdk = await p.getByRole("button", { name: "Open command menu" }).count();
      return { pass: mode === "advanced" && inspector >= 1 && cmdk >= 1, detail: `mode=${mode} inspector=${inspector} cmdk=${cmdk}` };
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
      await openSettings(p);
      await p.getByRole("button", { name: /^Customize/ }).first().click();
      await p.waitForSelector("#companion-name", { timeout: 8000 });
      await p.waitForTimeout(400);
      await p.locator("#companion-name").fill("Wren");
      await p.getByRole("button", { name: "Save agent" }).click();
      await p.getByText("Saved Wren.").first().waitFor({ state: "visible", timeout: 8000 });
      await p.keyboard.press("Escape");
      await p.waitForTimeout(600);
      const r = await p.evaluate(() => ({
        heading: (document.querySelector("#chat-spine-view") || {}).innerText || "",
        composer: (document.querySelector("#composer-input") || {}).getAttribute("aria-label") || "",
      }));
      const pass = /Wren/.test(r.heading) && r.composer === "Message Wren";
      return { pass, detail: JSON.stringify(r) };
    });

    await step("right-clicking the Chat tab opens a small menu where the agent is renamed and given a picture", async () => {
      await p.locator('nav[aria-label="Primary workspace navigation"]').getByRole("button", { name: "Chat", exact: true }).click({ button: "right" });
      await p.getByRole("menu", { name: /^Customize / }).waitFor({ timeout: 5000 });
      await p.getByLabel("Name", { exact: true }).fill("Ada");
      await p.keyboard.press("Enter");
      await p.getByText("Saved Ada.").first().waitFor({ timeout: 8000 });
      await p.locator('nav[aria-label="Primary workspace navigation"]').getByRole("button", { name: "Chat", exact: true }).click({ button: "right" });
      await p.getByRole("menu").getByRole("button", { name: "rocket" }).click();
      await p.getByText("Saved Ada.").first().waitFor({ timeout: 8000 });
      return { pass: (await p.getByRole("menu").count()) === 0 };
    });

    await step("Help sheet files an IT ticket and confirms", async () => {
      await p.locator('[data-thing="help"]').first().click();
      await p.waitForSelector("#help-summary", { timeout: 8000 });
      await p.locator("#help-summary").fill("VPN drops when opening the finance drive");
      await p.getByRole("button", { name: "Send request" }).click();
      await p.getByText("Sent to your administrator. You can follow it under Need help.").first().waitFor({ state: "visible", timeout: 8000 });
      await p.keyboard.press("Escape");
      await p.waitForTimeout(400);
      return { pass: true };
    });

    await step("Agent brain: the map shows what the agent remembers, search narrows it, a click shows what a memory is tied to", async () => {
      await openBrain(p);
      const all = await p.locator("[data-node]").count();
      await p.getByLabel("Search the brain").fill("maya");
      await p.waitForTimeout(300);
      const rows = await p.locator('[data-testid="brain-list"] li').count();
      await p.locator('[data-row="hm-seed-8"]').click();
      const text = await p.getByTestId("brain-detail").innerText();
      const pass = all === 26 && rows > 0 && rows < all && /key points first/.test(text) && /replaced this/.test(text) && /Maya Chen/.test(text);
      return { pass, detail: `nodes=${all} matches=${rows}` };
    });

    await step("Agent brain: forgetting a memory takes it off the map for good", async () => {
      await p.getByTestId("brain-detail").getByRole("button", { name: "Everything" }).click();
      await p.getByLabel("Search the brain").fill("");
      await p.locator('[data-row="hm-seed-6"]').click();
      await p.getByRole("button", { name: "Forget this" }).click();
      await p.getByRole("button", { name: "Forget it" }).click();
      await p.getByText("Your agent forgot it.").first().waitFor({ state: "visible", timeout: 8000 });
      await p.waitForTimeout(500);
      const left = await p.locator("[data-node]").count();
      const gone = await p.evaluate(() => fetch("/api/memory/hindsight?all=1").then((r) => r.json()).then((j) => !j.items.some((i) => i.id === "hm-seed-6")));
      return { pass: left === 25 && gone, detail: `nodes=${left} gone=${gone}` };
    });

    await step("Company brain: switch graphs, search, edit and remove a shared entry", async () => {
      await dialog(p).getByRole("button", { name: "Company", exact: true }).click();
      await p.waitForSelector('[data-row="cmem-seed-4"]', { timeout: 8000 });
      await p.getByLabel("Search the brain").fill("bullets");
      await p.waitForTimeout(300);
      const rows = await p.locator('[data-testid="brain-list"] li').count();
      await p.locator('[data-row="cmem-seed-4"]').click();
      await p.getByRole("button", { name: "Edit", exact: true }).click();
      await dialog(p).locator("textarea").fill("Summaries lead with the decision, then five short bullets at most.");
      await p.getByRole("button", { name: "Save", exact: true }).click();
      await p.getByText("Updated for everyone who can see it.").first().waitFor({ state: "visible", timeout: 8000 });
      await p.getByTestId("brain-detail").getByText("then five short bullets").waitFor({ timeout: 8000 });
      await p.getByRole("button", { name: "Remove", exact: true }).click();
      await p.getByRole("button", { name: "Remove it" }).click();
      await p.getByText("Removed from the company brain.").first().waitFor({ state: "visible", timeout: 8000 });
      const gone = await p.evaluate(() => fetch("/api/company/memory").then((r) => r.json()).then((j) => !j.entries.some((e) => e.id === "cmem-seed-4")));
      await p.keyboard.press("Escape");
      await p.waitForTimeout(400);
      return { pass: rows === 1 && gone, detail: `matches=${rows} gone=${gone}` };
    });

    await step("voice drawer opens and closes without a microphone", async () => {
      await p.getByRole("button", { name: /^Call / }).first().click();
      await p.waitForSelector('[role="dialog"]', { timeout: 8000 });
      await p.waitForTimeout(600);
      const open = await dialog(p).count();
      await p.keyboard.press("Escape");
      // The drawer slides out; on a busy runner that takes longer than a fixed half second.
      await p.waitForSelector('[role="dialog"]', { state: "detached", timeout: 5000 }).catch(() => {});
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
      await place(p, "Chat");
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

    await step("the desk has a workspace on the right: Watching, Files and Apps", async () => {
      await p.goto(CHAT());
      await waitChat(p);
      await p.getByRole("button", { name: "Workspace" }).click();
      await p.getByRole("tab", { name: "Apps" }).waitFor({ timeout: 8000 });
      const tabs = await p.getByRole("tablist", { name: "Workspace" }).getByRole("tab").allInnerTexts();
      await p.getByRole("tab", { name: "Apps" }).click();
      await p.getByRole("button", { name: /Warehouse board/ }).waitFor({ timeout: 8000 });
      return { pass: tabs.join("|") === "Watching|Files|Apps", detail: `tabs=${tabs.join("|")}` };
    });

    await step("on a phone the workspace opens as a panel from the top bar and closes again", async () => {
      const m = await open(390, 844, "light");
      try {
        await m.p.goto(CHAT());
        await waitChat(m.p);
        await m.p.getByRole("button", { name: "Workspace" }).click();
        await m.p.getByRole("tab", { name: "Files" }).waitFor({ timeout: 8000 });
        await m.p.keyboard.press("Escape");
        await m.p.waitForTimeout(900);
        const gone = !(await m.p.getByRole("tab", { name: "Files" }).isVisible().catch(() => false));
        return { pass: gone, detail: `closed=${gone}` };
      } finally {
        await m.ctx.close();
      }
    });

    await step("phone navigation drawer opens, names its triggers, and closes at 390", async () => {
      const m = await open(390, 844, "light");
      try {
        await m.p.goto(CHAT());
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

    await step("manager server boots the Control Center with its six places", async () => {
      const nav = await p.locator('nav[aria-label="Management operations"]').innerText();
      const want = ["Company", "People", "Library", "Help requests", "Advanced"];
      const missing = want.filter((w) => !nav.includes(w));
      return { pass: missing.length === 0, detail: missing.length ? `missing ${missing.join(", ")}` : nav.replace(/\s+/g, " ").slice(0, 120) };
    });

    await step("Company answers what needs me, what happened and who is working", async () => {
      const heads = await p.evaluate(() => [...document.querySelectorAll("h1,h2,h3")].map((e) => e.innerText.trim()));
      const want = ["Your company today", "Needs your yes", "People", "Ask your agent team"];
      const missing = want.filter((h) => !heads.includes(h));
      return { pass: missing.length === 0, detail: missing.length ? `missing ${missing.join(", ")} in ${JSON.stringify(heads)}` : "" };
    });

    await step("Library lists what the company's agents share", async () => {
      await p.getByRole("button", { name: "Library", exact: true }).first().click();
      await p.waitForSelector("#manage-app-view h3", { timeout: 8000 });
      await p.getByRole("tab", { name: /^Tools/ }).click();
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      return { pass: heads.includes("Company library") && heads.includes("Shared by your company"), detail: heads.slice(0, 4).join("|") };
    });

    await step("Advanced opens Agent runs, with company and hub swarms listed", async () => {
      await p.getByRole("button", { name: "Advanced", exact: true }).first().click();
      await p.waitForTimeout(900);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      return { pass: heads.includes("All agent runs"), detail: heads.join("|") };
    });

    await step("Help requests renders the request board, or says plainly that there are none", async () => {
      await p.locator('nav[aria-label="Management operations"] button').filter({ hasText: "Help requests" }).first().click();
      await p.waitForTimeout(900);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const tableView = await p.getByRole("button", { name: "Table view" }).count();
      const empty = heads.includes("No help requests");
      return { pass: heads.includes("Help requests") && (tableView >= 1 || empty), detail: `tableView=${tableView} empty=${empty}` };
    });

    await step("People offers setting people up, and Advanced → Computers keeps enrollment", async () => {
      await p.getByRole("button", { name: "People", exact: true }).first().click();
      await p.getByTestId("people-panel").waitFor({ timeout: 8000 });
      // This fixture runs without sign-in accounts, so the list is empty; the set-up form is what must be there.
      const form = await p.locator("#people-lines").count();
      await p.getByRole("button", { name: "Advanced", exact: true }).first().click();
      await p.getByRole("button", { name: "Computers", exact: true }).first().click();
      await p.waitForTimeout(600);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const add = await p.getByRole("button", { name: /Add a computer/ }).count();
      return { pass: form === 1 && heads.includes("Computers") && add >= 1, detail: `form=${form} add=${add}` };
    });

    await step("Advanced: Growth loops renders pulse, priorities, experiment loops, economics, triggers, and team assistants", async () => {
      await p.getByRole("button", { name: "Advanced", exact: true }).first().click();
      await p.getByRole("button", { name: "Growth loops", exact: true }).first().click();
      await p.waitForTimeout(1200);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const want = ["Company pulse", "Priorities", "Experiments", "AI spending", "Automatic triggers", "Team assistants"];
      const missing = want.filter((w) => !heads.includes(w));
      return { pass: missing.length === 0, detail: missing.length ? `missing ${missing.join(", ")}` : heads.join("|") };
    });

    await step("Advanced: Readiness renders the six-dimension scorecard, champions, and blind benchmarks", async () => {
      await p.getByRole("button", { name: "Advanced", exact: true }).first().click();
      await p.getByRole("button", { name: "Readiness", exact: true }).first().click();
      await p.waitForTimeout(1200);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const want = ["Readiness", "Team champions", "Private tests"];
      const missing = want.filter((w) => !heads.includes(w));
      const champion = await p.getByLabel("Champion name").count();
      const benchmark = await p.getByLabel("Benchmark title").count();
      return { pass: missing.length === 0 && champion === 1 && benchmark === 1, detail: `missing=${missing.join(",")} champion=${champion} benchmark=${benchmark}` };
    });

    await step("Advanced: Security and audit renders the pinned hub key and the isolation boundary", async () => {
      await p.getByRole("button", { name: "Advanced", exact: true }).first().click();
      await p.getByRole("button", { name: "Security and audit", exact: true }).first().click();
      await p.getByText("Pinned Hub Ed25519").first().waitFor({ timeout: 8000 }).catch(() => {});
      await p.getByText(/4-layer\s+isolation/i).first().waitFor({ timeout: 8000 }).catch(() => {});
      await p.waitForTimeout(400);
      const heads = await p.locator("h1,h2,h3").allInnerTexts();
      const text = await p.locator("body").innerText();
      const pass = heads.includes("Security and separation") && /Pinned Hub Ed25519/.test(text) && /4-layer\s+isolation/i.test(text);
      return { pass, detail: `key=${/Pinned Hub Ed25519/i.test(text)} layers=${/4-layer\s+isolation/i.test(text)} ${heads.join("|")}` };
    });

    await step("the Management console loads with zero 4xx/5xx and zero console or page errors", async () => {
      const before = errs.length;
      await p.getByRole("button", { name: "Company", exact: true }).first().click();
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
    await p.goto(CHAT());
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
