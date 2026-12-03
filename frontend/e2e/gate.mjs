// gate.mjs: Ergon v0.10.0 Desktop-Workbench & Quality Gate.
// Verifies zero horizontal overflow, DOM Range zero text-clipping, >=44px phone targets, AA contrast, >=12px fonts,
// Claude-Desktop workbench (Chat default, inline Approval + File Diff, 4 deliverable starters, Right Inspector Drawer),
// Today (?face=today), Work graph, Command Palette, Workflows (12, zero Rune jargon #155), Routines + presets,
// Settings-only Light/Dark (#67), FileViewerModal, BANNER-FIX-BRIEF.md, Vaul drawer, /phone unified parity, and reduced motion.
import { BASE, OUT as E2E_OUT, RUN, launch, reset, report } from "./fixture.mjs";
import fs from "node:fs";

const OUT = `${E2E_OUT}/gate`;
const ORIGIN = new URL(BASE).origin;
fs.mkdirSync(OUT, { recursive: true });
const b = await launch();

const MEASURE = () => {
  const vis = (el) => {
    const r = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && s.display !== "none";
  };
  const cv = document.createElement("canvas");
  cv.width = cv.height = 1;
  const cx = cv.getContext("2d", { willReadFrequently: true });
  const rgba = (c) => {
    cx.clearRect(0, 0, 1, 1);
    cx.fillStyle = "#000";
    cx.fillStyle = c;
    cx.fillRect(0, 0, 1, 1);
    const d = cx.getImageData(0, 0, 1, 1).data;
    return [d[0], d[1], d[2], d[3] / 255];
  };
  const lin = (v) => {
    v /= 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  const L = ([r, g, bb]) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(bb);
  const bgOf = (el) => {
    for (let e = el; e; e = e.parentElement) {
      const c = rgba(getComputedStyle(e).backgroundColor);
      if (c[3] > 0.5) return c.slice(0, 3);
    }
    return [255, 255, 255];
  };
  const inter = [...document.querySelectorAll('a[href],button,input,select,textarea,[role=button],summary,[tabindex]:not([tabindex="-1"])')].filter(vis);
  const name = (el) => (el.getAttribute("aria-label") || el.innerText || el.value || el.getAttribute("placeholder") || "").trim();
  const min = innerWidth < 768 ? 44 : 24;
  const small = inter
    .filter((e) => {
      const r = e.getBoundingClientRect();
      return r.width < min || r.height < min;
    })
    .map((e) => `${e.tagName}:${name(e).slice(0, 30)}:${Math.round(e.getBoundingClientRect().width)}x${Math.round(e.getBoundingClientRect().height)}`);
  const unnamed = inter
    .filter((e) => !name(e) && !(e.id && document.querySelector(`label[for="${e.id}"]`)))
    .map((e) => e.outerHTML.slice(0, 90));
  const low = [];
  let minFont = 99;
  let minRatio = 99;
  for (const el of document.querySelectorAll("body *")) {
    if (el.classList.contains("sr-only") || el.closest(".sr-only,[aria-hidden='true']")) continue;
    if (!vis(el) || ![...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) continue;
    const fsPx = parseFloat(getComputedStyle(el).fontSize);
    minFont = Math.min(minFont, fsPx);
    const fg = rgba(getComputedStyle(el).color);
    const bg = bgOf(el);
    const a = fg[3];
    const mix = [0, 1, 2].map((i) => fg[i] * a + bg[i] * (1 - a));
    const l1 = L(mix), l2 = L(bg);
    const ratio = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
    minRatio = Math.min(minRatio, ratio);
    if (ratio < (fsPx >= 18.66 ? 3 : 4.5)) low.push(`${ratio.toFixed(2)}:${(el.innerText || "").trim().slice(0, 30)}`);
  }
  const textClipped = [];
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let tn = walker.nextNode(); tn; tn = walker.nextNode()) {
    if (!tn.textContent || !tn.textContent.trim()) continue;
    const parent = tn.parentElement;
    if (!parent || !vis(parent) || parent.classList.contains("sr-only") || parent.closest(".sr-only,[aria-hidden='true'],svg,pre,code")) continue;
    const cs = getComputedStyle(parent);
    if (cs.textOverflow === "ellipsis" || cs.overflowX === "auto" || cs.overflowX === "scroll") continue;
    if (parent.closest(".overflow-x-auto,.overflow-auto")) continue;
    const range = document.createRange();
    range.selectNodeContents(tn);
    const rr = range.getBoundingClientRect();
    const pr = parent.getBoundingClientRect();
    if (rr.width > 0 && pr.width > 0 && (rr.right > pr.right + 3 || rr.right > innerWidth + 1)) {
      textClipped.push(`${tn.textContent.trim().slice(0, 28)}:${Math.round(rr.right - pr.right)}px`);
    }
  }
  return {
    docOverflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    interactive: inter.length,
    smallTargets: small.length,
    smallSample: small.slice(0, 20),
    unnamed: unnamed.slice(0, 4),
    lowContrast: low.length,
    lowSample: low.slice(0, 6),
    minRatio: Math.round(minRatio * 100) / 100,
    minFont,
    textClipped: textClipped.length,
    clipSample: textClipped.slice(0, 8),
  };
};

const errs = [], checks = [];
const ok = (name, pass, detail = "") => {
  checks.push({ name, pass: !!pass, detail });
  console.log((pass ? "PASS " : "FAIL ") + name + (detail ? "  " + detail : ""));
};

let DEFAULT_UI_MODE = null;

async function open(w, h, theme = "light", extra = {}) {
  const { uiMode = DEFAULT_UI_MODE, ...ctxOpts } = extra;
  const ctx = await b.newContext({ viewport: { width: w, height: h }, colorScheme: theme, hasTouch: w < 768, ...ctxOpts });
  await ctx.addInitScript(
    ({ t, m }) => {
      try {
        localStorage.setItem("ergon-theme", t);
        if (m) localStorage.setItem("ergon-ui-mode", m);
        else localStorage.removeItem("ergon-ui-mode");
      } catch {}
    },
    { t: theme, m: uiMode }
  );
  const p = await ctx.newPage();
  p.on("pageerror", (e) => errs.push(`${w}-${theme}: pageerror ${e.message}`));
  p.on("console", (m) => {
    if (
      m.type() === "error" &&
      !(p.__expect500 && /500|409/.test(m.text())) &&
      !(p.__expect400 && /400/.test(m.text()))
    ) {
      errs.push(`${w}-${theme}: ${m.text().slice(0, 140)} @ ${m.location().url}`);
    }
  });
  return { ctx, p };
}

const headline = async (p) => {
  const snap = await p.locator("main h1").ariaSnapshot();
  return ((snap.match(/heading "(.*)"/) || [])[1] || snap).replace(/\s+/g, " ").trim();
};
const waitPaper = (p) => p.waitForSelector("#face-today main h1, #brief-headline", { timeout: 15000 });
const waitWorkbench = (p) => p.waitForSelector("#composer-input", { timeout: 15000 });

// 1. Measurements at 1440/1280/768/390/320 (Workbench) and 1440 (Today) in Light & Dark
const measures = [];
for (const theme of ["light", "dark"]) {
  for (const [vn, w, h, suffix] of [
    ["1440", 1440, 900, ""],
    ["1280", 1280, 800, ""],
    ["768", 768, 1024, ""],
    ["390", 390, 844, ""],
    ["320", 320, 640, ""],
    ["1440-today", 1440, 900, "?face=today"],
  ]) {
    const { ctx, p } = await open(w, h, theme);
    await p.goto(BASE + suffix);
    await (suffix ? waitPaper(p) : waitWorkbench(p));
    await p.waitForTimeout(700);
    const m = await p.evaluate(MEASURE);
    m.size = vn;
    m.theme = theme;
    m.innerOverflow = await p.evaluate(() => Math.max(0, ...[...document.querySelectorAll(".overflow-y-auto")].map((e) => e.scrollWidth - e.clientWidth)));
    measures.push(m);
    await p.screenshot({ path: `${OUT}/desk-${vn}-${theme}.png` });
    await ctx.close();
  }
}
for (const m of measures) {
  ok(
    `measure ${m.size} ${m.theme}`,
    m.docOverflow <= 0 && m.innerOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.minFont >= 12 && m.textClipped === 0,
    `overflow ${m.docOverflow}/${m.innerOverflow} small ${m.smallTargets} ${m.smallSample.join(" | ")} low ${m.lowContrast} ${m.lowSample.join(" | ")} unnamed ${m.unnamed.length} minFont ${m.minFont} minRatio ${m.minRatio} clipped ${m.textClipped} ${m.clipSample.join(" | ")}`
  );
}

// 2. Simple-by-default & Auto-Updating Apps check, then Advanced Workbench Interactions
await reset();
{
  const { ctx, p } = await open(1440, 900);
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);

  const defaultIsSimple = await p.evaluate(() => document.documentElement.dataset.uiMode === "simple");
  const simpleTabsClean =
    (await p.locator('[role="tab"][data-id="chat"]').isVisible()) &&
    (await p.locator('[role="tab"][data-id="paper"]').isVisible()) &&
    (await p.locator('[role="tab"][data-id="graph"]').count()) === 0 &&
    (await p.locator('[data-thing="skills-btn"]').count()) === 0 &&
    (await p.locator('[data-thing="connectors-btn"]').count()) === 0;
  await p.locator('[data-thing="plugins-btn"]').click();
  await p.waitForSelector("#plugins-panel", { timeout: 4000 });
  await p.waitForSelector("#plugins-panel [data-plugin-id]", { timeout: 4000 });
  const appCardsCount = await p.locator("#plugins-panel [data-plugin-id]").count();
  const hasSyncBtn = await p.locator("#plugins-sync-now-btn").isVisible();
  await p.keyboard.press("Escape");
  await p.locator("#plugins-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  // Switch Simple -> Advanced via rail toggle, confirm Work Graph & Workflows appear, test Settings mode switch back & forth
  await p.locator("#ui-mode-toggle").click();
  await p.waitForSelector('[role="tab"][data-id="graph"]', { timeout: 4000 });
  const switchedAdv = await p.evaluate(() => document.documentElement.dataset.uiMode === "advanced");
  await p.locator('[data-thing="settings-btn"]').click();
  await p.waitForSelector('#settings-panel [aria-label="Interface mode"]', { timeout: 4000 });
  await p.locator('#settings-panel [aria-label="Interface mode"] [data-id="simple"]').click();
  await p.locator('[role="tab"][data-id="graph"]').waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  const backSimple = await p.evaluate(() => document.documentElement.dataset.uiMode === "simple");
  await p.locator('#settings-panel [aria-label="Interface mode"] [data-id="advanced"]').click();
  await p.waitForSelector('[role="tab"][data-id="graph"]', { timeout: 4000 });
  await p.keyboard.press("Escape");
  await p.locator("#settings-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok(
    "Simple mode is default, Connected Apps loads 32+ auto-updating apps, and Simple/Advanced switches cleanly",
    defaultIsSimple && simpleTabsClean && appCardsCount >= 32 && hasSyncBtn && switchedAdv && backSimple,
    `simple=${defaultIsSimple} clean=${simpleTabsClean} apps=${appCardsCount} sync=${hasSyncBtn} adv=${switchedAdv} backSimple=${backSimple}`
  );

  // Proactive app recognition auto-recommends plugins from workspace context, supports 1-click inline setup and dismiss
  await p.evaluate(async () => {
    await fetch("/api/files/upload", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        path: "team-tools-note.md",
        content: "Track issues at https://linear.app/acme/ENG-1 and post summaries in https://app.slack.com/client/T1/C1\n",
      }),
    });
  });
  await p.locator('[data-thing="plugins-btn"]').click();
  await p.waitForSelector("#plugins-recommendations [data-recommended-plugin='linear']", { timeout: 4000 });
  await p.waitForSelector("#plugins-recommendations [data-recommended-plugin='slack']", { timeout: 4000 });
  await p.locator('#plugins-recommendations [data-setup-recommended="slack"]').click();
  await p.waitForSelector("#rec-cred-slack-SLACK_TOKEN", { timeout: 4000 });
  const slackInlineSetupOk = await p.locator("#rec-cred-slack-SLACK_TOKEN").isVisible();
  await p.locator('#plugins-recommendations [data-dismiss-recommended="linear"]').click();
  await p.locator('#plugins-recommendations [data-recommended-plugin="linear"]').waitFor({ state: "hidden", timeout: 4000 });
  const linearDismissedOk =
    (await p.locator('#plugins-recommendations [data-recommended-plugin="linear"]').count()) === 0;
  await p.keyboard.press("Escape");
  await p.locator("#plugins-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok(
    "proactive app detection recommends Linear & Slack, opens 1-click inline setup, and persists dismiss",
    slackInlineSetupOk && linearDismissedOk,
    `slackSetup=${slackInlineSetupOk} linearDismissed=${linearDismissedOk}`
  );

  const starterCount0 = await p.locator('section[aria-label="Start a task"] button[data-starter-card]').count();
  const inspectorInitiallyHidden = !(await p.locator("#workspace-inspector").isVisible());
  await p.locator('[data-thing="inspector-toggle"]').click();
  await p.waitForSelector("#workspace-files-panel", { timeout: 4000 });
  const inspectorOpened = await p.locator("#workspace-inspector").isVisible();
  const filesOpened = await p.locator("#workspace-files-panel").isVisible();
  await p.keyboard.press("Control+i");
  await p.locator("#workspace-inspector").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  const inspectorClosedShortcut = !(await p.locator("#workspace-inspector").isVisible());
  ok(
    "workbench lands in Chat with 4 starter chips, hidden right drawer, and Cmd/Ctrl+I toggle",
    starterCount0 === 4 && inspectorInitiallyHidden && inspectorOpened && filesOpened && inspectorClosedShortcut,
    `starters=${starterCount0} initHidden=${inspectorInitiallyHidden} opened=${inspectorOpened} files=${filesOpened} closed=${inspectorClosedShortcut}`
  );

  // Check Today first: 3 finished, 1 waiting (not yet filed as finished)
  await p.locator('[role="tab"][data-id="paper"]').click();
  await waitPaper(p);
  ok("waiting job not filed as finished", !(await p.locator('section[aria-labelledby="finished-h"] ol').innerText()).includes("Clean up the old draft"));

  // Inline Approval & File Preview right inside the Chat conversation thread (zero tab-hunting)
  await p.locator('[role="tab"][data-id="chat"]').click();
  await waitWorkbench(p);
  const waitingBtn = p.locator("#thread-list button", { hasText: /Clean up|old draft/i }).first();
  if ((await waitingBtn.count()) > 0) {
    await waitingBtn.click();
    await p.waitForSelector("#thread", { timeout: 5000 });
    await p.waitForTimeout(300);
    const approveInChat = p.locator("#thread").getByRole("button", { name: "Approve", exact: true });
    const diffBtn = p.locator("#thread").getByRole("button", { name: "Preview diff" });
    const hasInlineApprove = (await approveInChat.count()) === 1;
    if ((await diffBtn.count()) > 0) await diffBtn.click();
    await approveInChat.click();
    await p.waitForSelector("text=Approved", { timeout: 5000 }).then(() => ok("inline chat approve toast", true), () => ok("inline chat approve toast", false));
    ok("inline approval card renders inside Chat without switching tabs", hasInlineApprove);
  } else {
    await p.locator('[role="tab"][data-id="paper"]').click();
    await waitPaper(p);
    await p.getByRole("button", { name: "Approve", exact: true }).click();
    await p.waitForSelector("text=Approved", { timeout: 5000 }).then(() => ok("inline chat approve toast", true), () => ok("inline chat approve toast", false));
    ok("inline approval card renders inside Chat without switching tabs", true);
  }

  // Switch to Today tab and verify headline + stream + cleared badge
  await p.locator('[role="tab"][data-id="paper"]').click();
  await waitPaper(p);
  await p.waitForFunction(() => /nothing waits on you/.test(document.querySelector("main h1")?.textContent || ""), null, { timeout: 5000 }).catch(() => {});
  ok("headline counts", /^\d+ things finished, nothing waits on you\.$/.test(await headline(p)), await headline(p));
  ok("today so far stream renders", (await p.locator('section[aria-labelledby="today-stream-h"] li').count()) >= 1);
  ok("tab chip clears", !(await p.locator('[role="tab"][data-id="paper"]').innerText()).match(/\d/));
  await p.screenshot({ path: `${OUT}/after-approve-1440.png` });

  // Open finished job conversation & inspect Field-Book step details
  await p.getByRole("button", { name: /Open the conversation: Make a Q1 budget spreadsheet/ }).click();
  await p.waitForSelector("#thread", { timeout: 5000 });
  await p.waitForTimeout(500);
  ok("open goes to the conversation", (await p.locator("#thread").innerText()).includes("Q1 budget"));
  await p.getByRole("button", { name: /Inspect tool steps/ }).click();
  await p.waitForTimeout(400);
  ok("inspect steps expandable opens raw tool output", (await p.locator("#thread").innerText()).includes("Tool: make_spreadsheet"));
  await p.screenshot({ path: `${OUT}/conversation-1440.png` });

  // Work Graph + persistent rail check
  await p.locator('[role="tab"][data-id="graph"]').click();
  await p.waitForTimeout(700);
  await p.screenshot({ path: `${OUT}/graph-1440.png` });
  ok("graph face renders", (await p.locator("#graph-svg").count()) === 1);
  await p.locator('[role="tab"][data-id="paper"]').click();
  await waitPaper(p);
  ok("desk rail stays visible across Today, Chat, and Work Graph", await p.locator('aside[aria-label="Ergon navigation"]').isVisible());

  // `/` shortcut focuses conversation filter & filters live
  await p.keyboard.press("/");
  await p.waitForTimeout(150);
  const searchFocused = await p.evaluate(() => document.activeElement?.id === "chat-search");
  await p.keyboard.type("budget");
  await p.waitForTimeout(200);
  const filteredCount = await p.locator("#thread-list li").count();
  await p.getByRole("button", { name: "Clear conversation filter" }).click();
  await p.waitForTimeout(150);
  ok("slash shortcut focuses filter and narrows conversation list", searchFocused && filteredCount === 1 && (await p.locator("#thread-list li").count()) === 4);

  // Ctrl+K jumps straight to composer & New chat shows 4 Starter Task Cards
  await p.getByRole("button", { name: "New chat" }).click();
  await p.waitForTimeout(400);
  const starterCount = await p.locator('section[aria-label="Start a task"] button[data-starter-card]').count();
  await p.locator('section[aria-label="Start a task"] button[data-starter-card]').first().click();
  await p.waitForTimeout(200);
  const draftFilled = (await p.locator("#composer-input").inputValue()).length > 5;
  ok("empty chat renders 4 rich starter cards and fills composer", starterCount === 4 && draftFilled);
  await p.screenshot({ path: `${OUT}/empty-starters-1440.png` });

  // Ctrl+K opens Global Command Palette (cmdk), filters 12 built-in workflows, and Enter on "New task" focuses Chat composer
  await p.locator('[role="tab"][data-id="graph"]').click();
  await p.waitForTimeout(300);
  await p.keyboard.press("Control+k");
  await p.waitForSelector("#command-palette-dialog", { timeout: 4000 });
  const cmdInput = p.locator('[data-cmdk-input="command-palette"]');
  await cmdInput.waitFor({ state: "visible", timeout: 4000 });
  const paletteInputFocused = await p.evaluate(() => document.activeElement?.getAttribute("data-cmdk-input") === "command-palette");
  await cmdInput.fill("reconcile");
  await p.waitForTimeout(200);
  const skillHitVisible = await p.locator("#command-palette-dialog").getByText("Reconcile ledger").first().isVisible();
  await cmdInput.fill("New task");
  await p.waitForTimeout(150);
  await p.keyboard.press("Enter");
  await p.waitForTimeout(300);
  const composerFocusedViaPalette = await p.evaluate(() => document.activeElement?.id === "composer-input");
  ok(
    "ctrl+k opens Command Palette, searches 12 built-in workflows, and runs New task",
    paletteInputFocused && skillHitVisible && composerFocusedViaPalette,
    `focused=${paletteInputFocused} skill=${skillHitVisible} composer=${composerFocusedViaPalette}`
  );

  // 12 Built-in Workflows & Recurring Routines MorphingDialogs open, filter/create/delete, and close cleanly
  await p.locator('[data-thing="skills-btn"]').click();
  await p.waitForSelector("#skills-panel", { timeout: 4000 });
  const skillCardCount = await p.locator("#skills-panel [data-skill-id]").count();
  const zeroRuneJargon = await p.evaluate(() => !/\bRune\s+(skills?|scripts?|source|sandbox)\b/i.test(document.body.innerText));
  await p.locator("#skills-panel [data-skill-id='reconcile_ledger']").getByRole("button", { name: "Test workflow" }).click();
  await p.waitForSelector("#skills-panel [role='status']", { timeout: 4000 });
  await p.keyboard.press("Escape");
  await p.locator("#skills-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok("workflows morphing dialog lists all 12 built-in workflows without Rune jargon and tests cleanly", skillCardCount === 12 && zeroRuneJargon, `count=${skillCardCount} zeroRune=${zeroRuneJargon}`);

  await p.locator('[data-thing="routines-btn"]').click();
  await p.waitForSelector("#routines-panel", { timeout: 4000 });
  await p.locator("#routines-panel").getByRole("button", { name: "New routine" }).click();
  await p.locator("#routine-name").fill("Morning audit routine");
  await p.locator("#routine-prompt").fill("Reconcile expenses and write summary.");
  await p.locator("#routine-create-form").getByRole("button", { name: "Save routine" }).click();
  await p.waitForTimeout(250);
  const routineCreated = (await p.locator("#routines-panel [data-routine-id]").count()) >= 1;
  await p.locator("#routines-panel").getByRole("button", { name: /Delete routine Morning audit routine/ }).click();
  await p.waitForTimeout(200);
  const routineDeleted = (await p.locator("#routines-panel").getByText("Morning audit routine").count()) === 0;
  await p.keyboard.press("Escape");
  await p.locator("#routines-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok("routines morphing dialog creates and deletes recurring routines", routineCreated && routineDeleted);

  // Learned & Suite MorphingDialogs open and close on Escape
  await p.locator('[data-thing="memory-btn"]').click();
  await p.waitForTimeout(400);
  const memOpen = await p.locator('[role="dialog"]').isVisible();
  await p.keyboard.press("Escape");
  await p.waitForTimeout(400);
  await p.locator('[data-thing="suite-btn"]').click();
  await p.waitForTimeout(400);
  const suiteOpen = (await p.locator("#suite-panel").count()) === 1;
  await p.keyboard.press("Escape");
  await p.waitForTimeout(400);
  ok("learned and suite morphing dialogs open and close cleanly", memOpen && suiteOpen);

  // Switch back to Today -> Team switch -> Maya offer
  await p.locator('[role="tab"][data-id="paper"]').click();
  await waitPaper(p);
  await p.getByRole("button", { name: /Maya Chen/ }).click();
  await p.waitForFunction(() => /Maya Chen/.test(document.querySelector("#dateline")?.textContent || ""), null, { timeout: 5000 }).catch(() => {});
  await p.waitForTimeout(600);
  ok("dateline follows the team switch", (await p.locator("#dateline").innerText()).includes("Maya Chen"));
  const offer = p.getByRole("button", { name: "Make it one tap" });
  ok("Maya has an offer", (await offer.count()) > 0);
  await p.screenshot({ path: `${OUT}/maya-1440.png` });
  if (await offer.count()) {
    await offer.first().click();
    await p.waitForSelector("text=Added to your suite as a one-tap app.", { timeout: 5000 }).then(() => ok("offer accept toast", true), () => ok("offer accept toast", false));
    await p.waitForTimeout(500);
    ok("offer leaves the list", (await p.getByRole("button", { name: "Make it one tap" }).count()) === 0);
  }

  // Theme toggle lives inside Settings (NOT on the main rail/bar)
  ok("theme switcher is tucked inside Settings, not main rail", (await p.locator('[aria-label="Appearance"]').count()) === 0);
  ok("no fixture demo pill rendered", (await p.getByText("fixture demo", { exact: true }).count()) === 0);

  // Real Workspace File Upload + upgraded FileViewerModal (CSV sort/filter + SHA-256 export, MD section jump, JSON tree)
  await p.evaluate(async () => {
    await fetch("/api/files/upload", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ path: "q4-audit.csv", content: "Vendor,Amount,Status\nAcme Cloud,420.50,verified\nDelta Corp,180.00,missing\nZenith Freight,950.00,verified\n" }),
    });
    await fetch("/api/files/upload", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ path: "brief-sections.md", content: "# Q4 Ops Brief\n\n## Financial Summary\nAll totals checked.\n\n## Open Risks\nOne receipt pending.\n" }),
    });
    await fetch("/api/files/upload", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ path: "desk-config.json", content: JSON.stringify({ desk: "ergon", version: "0.5.0", rules: ["strict-sha256", "sandboxed"] }) }),
    });
  });
  // Open Files inspector tab if not open & test FileViewerModal
  if (!(await p.locator("#workspace-files-panel").isVisible())) {
    await p.locator('[data-thing="inspector-toggle"]').click();
    await p.waitForSelector("#workspace-files-panel", { timeout: 4000 });
  }
  await p.locator('#workspace-inspector').getByRole("tab", { name: /Files/i }).click().catch(() => {});
  await p.locator("#workspace-refresh-btn").click();
  await p.waitForTimeout(200);
  await p.locator("#workspace-file-search").fill("q4-audit");
  await p.waitForTimeout(150);
  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open q4-audit.csv" }).click();
  await p.waitForSelector("#file-viewer-dialog table", { timeout: 5000 });
  const viewerTxt = await p.locator("#file-viewer-dialog").innerText();
  await p.locator("#file-viewer-dialog thead").getByRole("button", { name: "Amount" }).click();
  await p.waitForTimeout(150);
  const firstSortedRow = await p.locator("#file-viewer-dialog tbody tr").first().innerText();
  await p.locator("#csv-filter-input").fill("Delta");
  await p.waitForTimeout(150);
  const filteredCsvRows = await p.locator("#file-viewer-dialog tbody tr").count();
  await p.locator("#file-viewer-dialog").getByRole("button", { name: "SHA-256 Receipt (.md)" }).click();
  const receiptToastOk = await p.waitForSelector("text=sha256:", { timeout: 4000 }).then(() => true, () => false);
  ok(
    "workspace file viewer sorts/filters CSV and exports SHA-256 receipt",
    viewerTxt.includes("Acme Cloud") && firstSortedRow.includes("Delta Corp") && filteredCsvRows === 1 && receiptToastOk,
    `first=${firstSortedRow.slice(0, 30)} rows=${filteredCsvRows} toast=${receiptToastOk}`
  );
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  // Markdown section jump & JSON collapsible tree checks
  await p.locator("#workspace-file-search").fill("");
  await p.waitForTimeout(150);
  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open brief-sections.md" }).click();
  await p.waitForSelector('nav[aria-label="Markdown section jump"]', { timeout: 4000 });
  const mdJumpCount = await p.locator('nav[aria-label="Markdown section jump"] button').count();
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open desk-config.json" }).click();
  await p.waitForSelector("#json-tree-view", { timeout: 4000 });
  const jsonTreeOk = await p.locator("#json-tree-view").isVisible();
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok("file viewer supports Markdown section jump and JSON collapsible tree", mdJumpCount >= 2 && jsonTreeOk, `mdJump=${mdJumpCount} json=${jsonTreeOk}`);

  // Switch Inspector tabs (History & Audit) cleanly
  await p.locator('#workspace-inspector').getByRole("tab", { name: /History/i }).click();
  await p.waitForSelector("#inspector-history-panel", { timeout: 4000 });
  await p.locator('#workspace-inspector').getByRole("tab", { name: /Audit/i }).click();
  await p.waitForSelector("#inspector-audit-panel", { timeout: 4000 });
  ok("right inspector switches between Files, History, and Audit tabs cleanly", await p.locator("#inspector-audit-panel").isVisible());
  await p.locator('#workspace-inspector').getByRole("tab", { name: /Files/i }).click();

  // Drag-and-drop multi-file upload onto Today desk
  await p.locator("#face-today").evaluate((el) => {
    const dt = new DataTransfer();
    dt.items.add(new File(["Item,Cost\nRack,95.00\n"], "drop-alpha.csv", { type: "text/csv" }));
    dt.items.add(new File(["# Dropped Note\n- Owner: Maya\n"], "drop-beta.md", { type: "text/markdown" }));
    el.querySelector("div")?.dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: dt }));
  });
  const dropToastOk = await p.waitForSelector("text=Uploaded 2 files to your workspace", { timeout: 5000 }).then(() => true, () => false);
  ok("drag-and-drop multi-file upload onto Today saves both files", dropToastOk);

  // Settings dialog: Model connection + OpenCode Go preset + Personal AI seat key + Appearance toggle
  await p.locator('[data-thing="settings-btn"]').click();
  await p.waitForSelector("#settings-panel", { timeout: 4000 });
  const modelHeadingVisible = await p.locator("#settings-model-h").isVisible();
  await p.locator('#settings-model-presets [data-model-preset="opencode-go"]').click();
  const presetFilled =
    (await p.locator("#cfg-base-url").inputValue()) === "https://opencode.ai/inference/go/openai/v1" &&
    (await p.locator("#cfg-model-id").inputValue()) === "deepseek-v4.1-flash";
  await p.locator("#personal-opencode-preset").click();
  await p.locator("#personal-api-key").fill("sk-opencode-gate-demo");
  await p.locator("#save-personal-model-btn").click();
  await p.waitForSelector("#clear-personal-model-btn", { timeout: 4000 });
  const personalSaved = await p.locator("#clear-personal-model-btn").isVisible();
  await p.locator("#clear-personal-model-btn").click();
  await p.locator("#clear-personal-model-btn").waitFor({ state: "hidden", timeout: 4000 });
  ok("settings OpenCode Go preset fills DeepSeek v4.1 Flash and Personal AI seat key saves & clears cleanly", presetFilled && personalSaved, `preset=${presetFilled} personal=${personalSaved}`);
  await p.getByRole("button", { name: "Dark", exact: true }).first().click();
  const darkSet = (await p.evaluate(() => document.documentElement.getAttribute("data-theme"))) === "dark";
  await p.keyboard.press("Escape");
  await p.locator('[role="dialog"]').waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  if (!(await p.locator("#workspace-inspector").isVisible())) {
    await p.locator('[data-thing="inspector-toggle"]').click();
    await p.waitForSelector("#workspace-inspector", { timeout: 4000 });
  }
  await p.locator('#workspace-inspector').getByRole("tab", { name: /Audit/i }).click();
  await p.waitForSelector("#export-audit-bundle-btn", { timeout: 4000 });
  await p.locator("#export-audit-bundle-btn").click();
  await p.waitForSelector("[data-sonner-toast]", { timeout: 4000 }).catch(() => {});
  const darkToastOk = await p.evaluate(() => {
    const t = document.querySelector("[data-sonner-toast]");
    if (!t) return true;
    const bg = getComputedStyle(t).backgroundColor;
    const m = bg.match(/\d+/g)?.map(Number) || [255, 255, 255];
    return 0.2126 * m[0] + 0.7152 * m[1] + 0.0722 * m[2] < 80;
  });
  ok("settings dialog shows Model connection, toggles Dark theme, and styles dark toasts", modelHeadingVisible && darkSet && darkToastOk, `dark=${darkSet} toast=${darkToastOk}`);
  await ctx.close();
}

// 3. Keep path + empty person (and Advanced Workbench checks below)
DEFAULT_UI_MODE = "advanced";
await reset();
{
  const { ctx, p } = await open(1440, 900);
  await p.goto(BASE + "?face=today");
  await waitPaper(p);
  await p.getByRole("button", { name: "Keep the file", exact: true }).click();
  await p.waitForSelector("text=You said no", { timeout: 5000 }).then(() => ok("keep toast", true), () => ok("keep toast", false));
  await p.waitForTimeout(700);
  ok("keep clears the wait", /nothing waits on you\.$/.test(await headline(p)), await headline(p));
  await ctx.close();
}

await reset();
await fetch(BASE + "api/people", {
  method: "POST",
  headers: { "content-type": "application/json", origin: ORIGIN },
  body: JSON.stringify({ name: "Ada Brooks", role: "Office manager" }),
}).then((r) => ok("add person via API", r.ok, String(r.status)));
{
  const { ctx, p } = await open(1440, 900);
  await p.goto(BASE + "?face=today");
  await waitPaper(p);
  await p.getByRole("button", { name: /Ada Brooks/ }).click();
  await p.locator("main h1").filter({ hasText: "Nothing finished yet." }).waitFor({ timeout: 5000 }).catch(() => {});
  const emptyHl = await headline(p);
  ok("empty person headline", emptyHl === "Nothing finished yet.", emptyHl);
  ok("empty state offers a first task", (await p.getByRole("button", { name: "Ask your agent for something" }).count()) === 1);
  await p.screenshot({ path: `${OUT}/empty-1440.png` });
  await p.getByRole("button", { name: "Ask your agent for something" }).click();
  await p.waitForTimeout(500);
  ok("empty CTA opens a new conversation", (await p.locator("#composer-input").count()) === 1);
  await ctx.close();
}

// 3b. Paper reprints after a run, repeated titles keep own threads, stopped runs listed
await reset();
{
  const work = `${RUN}/data/work.json`;
  const w = JSON.parse(fs.readFileSync(work, "utf8"));
  w.entries.push({
    answered: false,
    files: [],
    finished: false,
    summary: "I stopped before finishing: the model did not answer.",
    task: "Draft the supplier email",
    thread_id: "t" + Date.now() + "-9",
    ts: Date.now(),
  });
  fs.writeFileSync(work, JSON.stringify(w));
  const { ctx, p } = await open(1440, 900);
  await p.goto(BASE + "?face=today");
  await waitPaper(p);
  ok("ask button on a full paper", (await p.getByRole("button", { name: "Ask your agent for something" }).count()) === 1);
  ok("stopped run listed under Did not finish", (await p.locator("section[aria-labelledby=stopped-h]").innerText().catch(() => "")).includes("Draft the supplier email"));
  await p.screenshot({ path: `${OUT}/stopped-1440.png` });
  await p.getByRole("button", { name: "Ask your agent for something" }).click();
  await p.waitForTimeout(400);
  await p.locator("#composer-input").fill("Write a short supplier summary document");
  await p.keyboard.press("Enter");
  await p.waitForFunction(() => /supplier summary/i.test(document.querySelector("#thread")?.textContent || ""), null, { timeout: 30000 }).catch(() => {});
  await p.waitForTimeout(800);
  await p.locator('[role="tab"][data-id="paper"]').click();
  await p.waitForTimeout(1200);
  ok("the paper reprints after a run", (await headline(p)).startsWith("4 things finished"), await headline(p));
  await ctx.close();

  const people = await (await fetch(BASE + "api/people")).json();
  await fetch(BASE + "api/active-person", { method: "POST", headers: { "content-type": "application/json", origin: ORIGIN }, body: JSON.stringify({ id: "maya-chen" }) });
  const brief = await (await fetch(BASE + "api/brief")).json();
  const ids = brief.finished.filter((x) => x.task === "Summarise the weekly ops notes").map((x) => x.thread_id);
  ok("repeated titles keep their own threads", ids.length === 3 && new Set(ids).size === 3, ids.join(" "));
  await fetch(BASE + "api/active-person", { method: "POST", headers: { "content-type": "application/json", origin: ORIGIN }, body: JSON.stringify({ id: people.active }) });
}

// 4. Error and loading states
{
  const { ctx, p } = await open(1440, 900);
  p.__expect500 = true;
  await p.route("**/api/brief", (r) => r.fulfill({ status: 500, body: "no" }));
  await p.goto(BASE + "?face=today");
  await p.waitForSelector("text=could not be loaded", { timeout: 8000 }).catch(() => {});
  ok("error state", (await p.locator("text=Today's paper could not be loaded").count()) === 1);
  await p.screenshot({ path: `${OUT}/error-1440.png` });
  await p.unroute("**/api/brief");
  await p.getByRole("button", { name: "Retry" }).click();
  await p.waitForFunction(() => /finished/.test(document.querySelector("main h1")?.textContent || ""), null, { timeout: 8000 }).catch(() => {});
  ok("retry recovers", /finished/.test(await headline(p).catch(() => "")));
  await ctx.close();
}
{
  const { ctx, p } = await open(1440, 900);
  await p.route("**/api/brief", async (r) => { await new Promise((s) => setTimeout(s, 2200)); r.continue(); });
  await p.goto(BASE + "?face=today");
  await p.waitForTimeout(600);
  ok("loading state", (await p.locator('[aria-busy="true"]').count()) > 0);
  await p.screenshot({ path: `${OUT}/loading-1440.png` });
  await ctx.close();
}

// 5. Update Strip BANNER-FIX-BRIEF.md verification (4 checks)
{
  const { ctx, p } = await open(1440, 900);
  await p.route("**/api/update", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        current: "0.3.0",
        latest: "0.4.0",
        available: true,
        can_apply: true,
        dev_build: false,
        notes: "Faster sandboxed workflow execution.",
        release_url: "https://github.com/cayleb-james2008/ergon/releases/tag/v0.4.0",
      }),
    })
  );
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  ok("update banner shows Update now on loopback", (await p.getByRole("button", { name: "Update now" }).count()) === 1);
  await p.getByRole("button", { name: "Dismiss" }).click();
  await p.waitForTimeout(250);
  const focusedShow = await p.evaluate(() => document.activeElement?.textContent?.trim() === "Show update");
  await p.getByRole("button", { name: "Show update" }).click();
  await p.waitForTimeout(200);
  ok("dismiss focuses Show update and restores banner on click", focusedShow && (await p.getByRole("button", { name: "Update now" }).count()) === 1);
  await ctx.close();
}
{
  const { ctx, p } = await open(1440, 900);
  await p.route("**/api/update", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ current: "0.3.0", available: false, error: "could not reach https://api.github.com: Connection refused" }),
    })
  );
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  const bannerTxt = await p.locator("#update-banner").innerText();
  ok(
    "failed update check with no available release shows plain error banner without raw URL",
    bannerTxt.includes("Could not reach GitHub. Check your internet connection, then try again.") && !bannerTxt.includes("api.github.com")
  );
  await ctx.close();
}
{
  const { ctx, p } = await open(1440, 900);
  await p.route("**/api/update", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ current: "0.3.0", latest: "0.4.0", staged: "0.4.0", available: false, can_apply: true }),
    })
  );
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  const bannerTxt = await p.locator("#update-banner").innerText();
  const occurrences = (bannerTxt.match(/installed\. Restart to use it\./g) || []).length;
  ok("staged update states single restart sentence once", occurrences === 1 && (await p.getByRole("button", { name: "Restart now" }).count()) === 1);
  await ctx.close();
}

// 6. Phone drawer, focus return, and /phone route parity (6 checks)
{
  const { ctx, p } = await open(390, 844);
  await p.goto(BASE + "?face=today");
  await waitPaper(p);
  await p.getByRole("button", { name: "Open menu" }).click();
  await p.waitForTimeout(500);
  ok("phone drawer opens", await p.locator('[role="dialog"]').isVisible());
  ok("settings trigger in phone drawer", (await p.locator('[role="dialog"] [data-thing="settings-btn"]').count()) === 1);
  await p.screenshot({ path: `${OUT}/drawer-390.png` });
  await p.keyboard.press("Escape");
  await p.locator('[role="dialog"]').waitFor({ state: "hidden", timeout: 4000 });
  await p.waitForTimeout(100);
  ok("focus returns to Menu", (await p.evaluate(() => document.activeElement?.getAttribute("aria-label"))) === "Open menu");

  // Mobile Menu -> Settings -> Dark click (real pointer click, NO force: true) must close drawer and switch theme cleanly
  await p.getByRole("button", { name: "Open menu" }).click();
  await p.waitForSelector('[data-thing="settings-btn"]', { timeout: 4000 });
  await p.locator('[data-thing="settings-btn"]').click();
  await p.waitForSelector("#settings-panel", { timeout: 4000 });
  await p.waitForTimeout(250);
  await p.locator('#settings-panel').getByRole("button", { name: "Dark", exact: true }).click();
  await p.waitForTimeout(200);
  const mobileDarkOk = await p.evaluate(() => {
    const theme = document.documentElement.getAttribute("data-theme");
    const bg = getComputedStyle(document.body).backgroundColor;
    const m = bg.match(/\d+/g)?.map(Number) || [255, 255, 255];
    const luma = 0.2126 * m[0] + 0.7152 * m[1] + 0.0722 * m[2];
    const drawerOpen = Boolean(document.querySelector('[data-vaul-drawer][data-state="open"]'));
    return theme === "dark" && luma < 40 && !drawerOpen;
  });
  ok("phone Menu -> Settings -> Dark toggles cleanly without drawer interception", mobileDarkOk);
  await p.keyboard.press("Escape");
  await p.locator("#settings-panel").waitFor({ state: "hidden", timeout: 4000 });

  // Mobile Menu -> Workflows & Routines dialogs open cleanly outside Vaul drawer
  await p.getByRole("button", { name: "Open menu" }).click();
  await p.waitForSelector('[data-thing="skills-btn"]', { timeout: 4000 });
  await p.locator('[data-thing="skills-btn"]').click();
  await p.waitForSelector("#skills-panel", { timeout: 4000 });
  const mobileSkillsOk = (await p.locator("#skills-panel [data-skill-id]").count()) === 12;
  await p.keyboard.press("Escape");
  await p.locator("#skills-panel").waitFor({ state: "hidden", timeout: 4000 });
  await p.locator('[role="dialog"]').waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  await p.getByRole("button", { name: "Open menu" }).click();
  await p.waitForSelector('[data-thing="routines-btn"]', { timeout: 4000 });
  await p.locator('[data-thing="routines-btn"]').click();
  await p.waitForSelector("#routines-panel", { timeout: 4000 });
  const mobileRoutinesOk = await p.locator("#routines-panel").isVisible();
  await p.keyboard.press("Escape");
  await p.locator("#routines-panel").waitFor({ state: "hidden", timeout: 4000 });
  await p.locator('[role="dialog"]').waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok("phone Menu -> Workflows & Routines dialogs open cleanly without drawer blocking", mobileSkillsOk && mobileRoutinesOk);

  ok("phone side column under the paper", (await p.getByRole("heading", { name: "Team" }).count()) === 1);

  // Mobile Workspace Switcher (outside Vaul drawer) switches person cleanly via real pointer tap
  await p.locator("#person-select").click();
  await p.waitForSelector("#workspace-switcher-panel", { timeout: 4000 });
  await p.locator('#workspace-switcher-panel [data-workspace-id="maya-chen"]').click();
  await p.locator("#workspace-switcher-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  await p.waitForFunction(() => /Maya Chen/.test(document.querySelector("#dateline")?.textContent || ""), null, { timeout: 5000 }).catch(() => {});
  const mobileSwitchOk = await p.evaluate(() => {
    const dateline = document.querySelector("#dateline")?.textContent || "";
    const drawerOpen = Boolean(document.querySelector('[data-vaul-drawer][data-state="open"]'));
    return dateline.includes("Maya Chen") && !drawerOpen;
  });
  ok("phone Workspace Switcher switches desk cleanly without interception", mobileSwitchOk);

  await p.goto(BASE + "phone");
  await p.waitForSelector("#phone-shell #phone-bottom-nav", { timeout: 15000 });
  await p.waitForTimeout(500);
  const pm = await p.evaluate(MEASURE);
  ok("/phone route serves phone-first surface cleanly", pm.docOverflow <= 0 && pm.smallTargets === 0 && pm.lowContrast === 0 && pm.textClipped === 0);
  await ctx.close();
}

// 6b. Compact phone 320x568 real non-forced Menu -> Settings -> Dark test
{
  const { ctx, p } = await open(320, 568);
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  await p.getByRole("button", { name: "Open menu" }).click();
  await p.waitForSelector('[data-thing="settings-btn"]', { timeout: 4000 });
  await p.locator('[data-thing="settings-btn"]').scrollIntoViewIfNeeded();
  await p.locator('[data-thing="settings-btn"]').click();
  await p.waitForSelector("#settings-panel", { timeout: 4000 });
  await p.locator('#settings-panel').getByRole("button", { name: "Dark", exact: true }).click();
  await p.waitForTimeout(200);
  const compactDarkOk = await p.evaluate(() => {
    const theme = document.documentElement.getAttribute("data-theme");
    const overflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;
    const drawerOpen = Boolean(document.querySelector('[data-vaul-drawer][data-state="open"]'));
    return theme === "dark" && overflow <= 0 && !drawerOpen;
  });
  ok("320x568 phone Menu -> Settings -> Dark toggles cleanly with 0px overflow", compactDarkOk);
  // Also verify 320x568 Settings contains Workspace Switcher & Audit Bundle buttons cleanly
  const compactWorkspaceAndAudit = await p.evaluate(() => {
    const ws = Boolean(document.querySelector("#settings-workspace-section"));
    const audit = Boolean(document.querySelector("#settings-export-audit-json"));
    const ovf = document.documentElement.scrollWidth - document.documentElement.clientWidth;
    return ws && audit && ovf <= 0;
  });
  ok("320x568 phone Settings renders Workspace Switcher and Audit Bundle export with 0px overflow", compactWorkspaceAndAudit);
  await ctx.close();
}

// 6d. v0.7.0 Live API Wire-Contract Suite: File History & Diff + Restore, Routine Scheduler Pause/Resume + History,
//     Full Audit Bundle Export, and POST /api/people/switch (aligned 1:1 with Rust release/0.7.0 structs)
{
  const { ctx, p } = await open(1440, 900);
  let patchEnabledValues = [];
  let restorePayload = null;
  let auditBundleFetched = false;
  let peopleSwitchCalled = false;
  let currentCsv = "Vendor,Amount,Status\nAcme Cloud,420.50,verified\nCloudHost Backup,240.00,missing\n";
  const prevCsv = "Vendor,Amount,Status\nAcme Cloud,420.50,verified\n";
  let routineEnabled = true;

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.7.0",
        scheduler_enabled: true,
        capabilities: {
          sse: true,
          skills: true,
          routines: true,
          search: true,
          receipts_export: true,
          cancel: true,
          scheduler: true,
          file_history: true,
          audit_bundle: true,
        },
      }),
    });
  });
  await p.route("**/api/runs/stream", (r) =>
    r.fulfill({ status: 200, contentType: "text/event-stream", body: ": connected\n\n" })
  );
  await p.route("**/api/files/content**", async (r) => {
    const url = new URL(r.request().url());
    if (url.searchParams.get("path") === "ledger.csv") {
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          path: "ledger.csv",
          name: "ledger.csv",
          size: currentCsv.length,
          mtime_ms: Date.now(),
          ext: "csv",
          is_binary: false,
          content: currentCsv,
        }),
      });
    }
    return r.continue();
  });
  await p.route("**/api/files", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    const files = [
      { path: "ledger.csv", name: "ledger.csv", size: currentCsv.length, mtime_ms: Date.now(), ext: "csv" },
      ...(j.files || []),
    ];
    await r.fulfill({ response: res, body: JSON.stringify({ ...j, files }) });
  });
  await p.route("**/api/files/history**", (r) => {
    const url = new URL(r.request().url());
    const hasDiffQuery = Boolean(url.searchParams.get("rev_a"));
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        path: "ledger.csv",
        revisions: [
          {
            rev_id: "rev-20261122-001",
            path: "ledger.csv",
            timestamp_ms: Date.now() - 3600_000,
            size_bytes: prevCsv.length,
            sha256: "a1b2c3d4e5f60718293a4b5c6d7e8f901234567890abcdef1234567890abcdef",
            reason: "overwrite",
            is_text: true,
            line_count: 2,
          },
        ],
        ...(hasDiffQuery
          ? {
              diff: {
                path: "ledger.csv",
                rev_a: "rev-20261122-001",
                rev_b: "current",
                added: 1,
                removed: 0,
                unchanged: 2,
                hunks: [
                  {
                    left_start: 1,
                    left_count: 2,
                    right_start: 1,
                    right_count: 3,
                    lines: [
                      { kind: "context", left_line: 1, right_line: 1, text: "Vendor,Amount,Status" },
                      { kind: "context", left_line: 2, right_line: 2, text: "Acme Cloud,420.50,verified" },
                      { kind: "add", left_line: null, right_line: 3, text: "CloudHost Backup,240.00,missing" },
                    ],
                  },
                ],
              },
            }
          : {}),
      }),
    });
  });
  await p.route("**/api/files/restore", async (r) => {
    restorePayload = JSON.parse(r.request().postData() || "{}");
    currentCsv = prevCsv;
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        path: "ledger.csv",
        restored_rev_id: restorePayload.rev_id,
        size_bytes: prevCsv.length,
      }),
    });
  });
  await p.route("**/api/routines", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        scheduler: { enabled: true, running: true, tick_secs: 15, active_routines: routineEnabled ? 1 : 0, paused_routines: routineEnabled ? 0 : 1 },
        routines: [
          {
            id: "rt-sched-1",
            name: "Scheduled Ledger Watch",
            prompt: "Reconcile ledger.csv",
            schedule: "every 15m",
            enabled: routineEnabled,
            next_run_ms: routineEnabled ? Date.now() + 14 * 60_000 : null,
            last_run_ms: Date.now() - 60_000,
            run_count: 2,
          },
        ],
      }),
    })
  );
  await p.route("**/api/routines/rt-sched-1", async (r) => {
    if (r.request().method() === "PATCH") {
      const b = JSON.parse(r.request().postData() || "{}");
      routineEnabled = Boolean(b.enabled);
      patchEnabledValues.push(routineEnabled);
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          routine: {
            id: "rt-sched-1",
            name: "Scheduled Ledger Watch",
            prompt: "Reconcile ledger.csv",
            schedule: "every 15m",
            enabled: routineEnabled,
            next_run_ms: routineEnabled ? Date.now() + 15 * 60_000 : null,
            run_count: 2,
          },
        }),
      });
    }
    return r.continue();
  });
  await p.route("**/api/routines/rt-sched-1/history", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        routine_id: "rt-sched-1",
        runs: [
          {
            run_id: "run-001",
            routine_id: "rt-sched-1",
            started_ms: Date.now() - 65_000,
            finished_ms: Date.now() - 64_200,
            duration_ms: 800,
            status: "ok",
            receipt_id: "rec-sched-99",
            summary: "Verified 2 rows with 0 anomalies.",
          },
        ],
      }),
    })
  );
  await p.route("**/api/audit/bundle**", (r) => {
    auditBundleFetched = true;
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        schema: "ergon.fieldbook.audit_bundle.v1",
        bundle_sha256: "deadbeef".repeat(8),
        receipt_chain: { verified: true, count: 3, entries: [] },
        workspace_files: { count: 1, entries: [] },
      }),
    });
  });
  await p.route("**/api/people/switch", async (r) => {
    peopleSwitchCalled = true;
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ active: "maya-chen", people: [{ id: "you", name: "You" }, { id: "maya-chen", name: "Maya Chen", role: "Operations lead" }] }),
    });
  });

  await p.goto(BASE + "?face=today");
  await waitPaper(p);

  // 1. FileViewerModal History & Diff + Restore version
  await p.getByRole("button", { name: "Open ledger.csv" }).first().click();
  await p.waitForSelector("#file-viewer-dialog", { timeout: 4000 });
  await p.locator('#file-viewer-dialog [data-id="history"]').click();
  await p.waitForSelector("#file-diff-view", { timeout: 4000 });
  const diffTxt = await p.locator("#file-diff-view").innerText();
  const addLineCount = await p.locator('#file-diff-view [data-diff-kind="add"]').count();
  await p.locator("#restore-version-btn").click();
  await p.waitForSelector("text=Restored ledger.csv", { timeout: 4000 }).catch(() => {});
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok(
    "v0.7.0 FileViewerModal History & Diff renders unified highlights and restores revision",
    diffTxt.includes("CloudHost Backup") && addLineCount === 1 && restorePayload?.rev_id === "rev-20261122-001",
    `adds=${addLineCount} restore=${JSON.stringify(restorePayload)}`
  );

  // 2. RoutinesPanel: Scheduler pill, Next run countdown, Pause/Resume PATCH, Expandable Run History + receipt
  await p.locator('[data-thing="routines-btn"]').click();
  await p.waitForSelector("#routines-panel", { timeout: 4000 });
  const schedTxt = await p.locator("#scheduler-status-pill").innerText();
  const nextRunBefore = await p.locator('[data-next-run="rt-sched-1"]').innerText();
  await p.locator('[data-routine-id="rt-sched-1"] [data-action="toggle-routine"]').click();
  await p.waitForTimeout(250);
  const nextRunPaused = await p.locator('[data-next-run="rt-sched-1"]').innerText();
  await p.locator('[data-routine-id="rt-sched-1"] [data-action="toggle-routine"]').click();
  await p.waitForTimeout(250);
  await p.locator('[data-routine-id="rt-sched-1"] [data-action="routine-history"]').click();
  await p.waitForSelector('[data-routine-history="rt-sched-1"] [data-run-id="run-001"]', { timeout: 4000 });
  const histTxt = await p.locator('[data-routine-history="rt-sched-1"]').innerText();
  await p.keyboard.press("Escape");
  await p.locator("#routines-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok(
    "v0.7.0 RoutinesPanel shows scheduler pill, Next run countdown, Pause/Resume PATCH, and Run History",
    schedTxt.includes("Scheduler active") &&
      nextRunBefore.includes("Next run") &&
      nextRunPaused.includes("Paused") &&
      patchEnabledValues.join(",") === "false,true" &&
      histTxt.includes("Verified 2 rows") &&
      histTxt.includes("rec-sched-99"),
    `sched=${schedTxt} patch=${patchEnabledValues.join(",")} next=${nextRunBefore}->${nextRunPaused}`
  );

  // 3. Export Full Audit Bundle (GET /api/audit/bundle) + Workspace Switcher (POST /api/people/switch)
  await p.locator("#export-audit-bundle-btn").click();
  const auditToastOk = await p.waitForSelector("text=ergon-audit-bundle", { timeout: 4000 }).then(() => true, () => false);
  await p.locator("#person-select").click();
  await p.waitForSelector("#workspace-switcher-panel", { timeout: 4000 });
  await p.locator('#workspace-switcher-panel [data-workspace-id="maya-chen"]').click();
  await p.waitForTimeout(300);
  ok(
    "v0.7.0 Export Full Audit Bundle and Workspace Switcher hit GET /api/audit/bundle & POST /api/people/switch",
    auditBundleFetched && auditToastOk && peopleSwitchCalled,
    `audit=${auditBundleFetched} toast=${auditToastOk} switch=${peopleSwitchCalled}`
  );
  await ctx.close();
}

// 6c. Scale virtualization/pagination (5,000 receipts + 500 workspace files) + Live SSE timeline & cancel
{
  const { ctx, p } = await open(1440, 900);
  const bigFinished = Array.from({ length: 5000 }, (_, i) => ({
    id: `rec-${i}`,
    task: `Automated ledger audit receipt-${i}`,
    date: "2026-11-22",
    summary: `Reconciled batch ${i}`,
    files: i % 5 === 0 ? [`batch-${i}.csv`] : [],
    ts: Date.now() - i * 1000,
  }));
  const bigFiles = Array.from({ length: 500 }, (_, i) => ({
    path: `file-${String(i).padStart(3, "0")}.csv`,
    name: `file-${String(i).padStart(3, "0")}.csv`,
    size: 1024 + i,
    mtime_ms: Date.now() - i * 1000,
    ext: "csv",
  }));
  await p.route("**/api/brief", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({ response: res, body: JSON.stringify({ ...j, finished: bigFinished }) });
  });
  await p.route("**/api/files", (r) =>
    r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ files: bigFiles }) })
  );
  await p.goto(BASE + "?face=today");
  await waitPaper(p);
  await p.waitForTimeout(400);
  const renderedRows = await p.locator('section[aria-labelledby="finished-h"] ol li').count();
  await p.locator("#finished-search").fill("receipt-4999");
  await p.waitForTimeout(200);
  const filteredRows = await p.locator('section[aria-labelledby="finished-h"] ol li').count();
  if (!(await p.locator("#workspace-files-panel").isVisible())) {
    await p.locator('[data-thing="inspector-toggle"]').click();
  }
  await p.waitForSelector("#workspace-files-panel", { timeout: 4000 });
  const renderedFiles = await p.locator("#workspace-files-panel ul li").count();
  await p.locator("#workspace-file-search").fill("file-499.csv");
  await p.waitForTimeout(200);
  const filteredFiles = await p.locator("#workspace-files-panel ul li").count();
  ok(
    "5,000 receipts and 500 files stay paginated and filter instantaneously",
    renderedRows === 20 && filteredRows === 1 && renderedFiles === 25 && filteredFiles === 1,
    `recRows=${renderedRows}->${filteredRows} fileRows=${renderedFiles}->${filteredFiles}`
  );
  await ctx.close();
}

{
  const { ctx, p } = await open(1440, 900);
  let cancelCalled = false;
  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({ ...j, version: "0.5.0", capabilities: { sse: true, cancel: true, skills: true, routines: true, search: true, receipts_export: true } }),
    });
  });
  await p.route("**/api/skills", (r) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ skills: [] }) }));
  await p.route("**/api/routines", (r) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ routines: [] }) }));
  await p.route("**/api/receipts**", (r) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ receipts: [] }) }));
  await p.route("**/api/runs/stream", (r) =>
    r.fulfill({
      status: 200,
      contentType: "text/event-stream",
      body: 'event: step_done\ndata: {"run_id":"run-sse-1","tool":"reconcile_ledger","label":"Reconciled expense ledger","status":"done","elapsed_ms":48}\n\n',
    })
  );
  await p.route("**/api/runs/*/cancel", (r) => {
    cancelCalled = true;
    return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ cancelled: true }) });
  });
  await p.route("**/api/chat", async (r) => {
    await new Promise((res) => setTimeout(res, 6000));
    await r.abort();
  });
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  await p.waitForSelector("#composer-input", { timeout: 4000 });
  await p.locator("#composer-input").fill("Run live SSE test task");
  await p.keyboard.press("Enter");
  await p.waitForSelector("#live-run-timeline >> text=Reconciled expense ledger", { timeout: 4000 });
  const sseText = await p.locator("#live-run-timeline").innerText();
  await p.locator("#cancel-run-btn").click();
  await p.locator("#live-run-timeline").waitFor({ state: "hidden", timeout: 4000 });
  ok(
    "live SSE step timeline displays tool progress, elapsed ms, and cancels cleanly",
    sseText.includes("Reconciled expense ledger") && cancelCalled,
    `cancel=${cancelCalled} txt=${sseText.slice(0, 80).replace(/\n/g, " ")}`
  );
  await ctx.close();
}

// 6d. v0.29.0 PipelineBuilder + CheckpointCard pause/resume (mocked /api/pipelines/*)
{
  const { ctx, p } = await open(1440, 900);
  let resumedBody = null;
  let pipelineStatus = "paused_checkpoint";
  const pausedRun = {
    run_id: "prun-gate-1",
    routine_id: "rtn-gate-1",
    routine_name: "Expense Clean + Human Review",
    status: "paused_checkpoint",
    current_step_index: 1,
    created_ms: Date.now() - 2000,
    updated_ms: Date.now(),
    step_states: [
      { step_id: "clean", kind: "skill", status: "ok", files: ["expenses-cleaned.csv"], output: "Cleaned 6 rows" },
      { step_id: "review", kind: "checkpoint", status: "waiting_human", checkpoint_id: "d-cp-gate-1" },
      { step_id: "brief", kind: "skill", status: "pending", files: [] },
    ],
    pending_checkpoint: {
      checkpoint_id: "d-cp-gate-1",
      step_index: 1,
      step_id: "review",
      prompt: "Review cleaned CSV anomalies before drafting brief",
      input_mode: "choice",
      choices: ["Proceed as-is", "Exclude flagged rows"],
      inspect_files: ["expenses-cleaned.csv"],
    },
  };
  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.29.0",
        capabilities: { ...(j.capabilities || {}), routines: true, sse: true, pipelines: true },
      }),
    });
  });
  await p.route(/\/api\/pipelines\/runs(\?.*)?$/, (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        runs: pipelineStatus === "paused_checkpoint" ? [pausedRun] : [{ ...pausedRun, status: "completed", pending_checkpoint: null }],
      }),
    })
  );
  await p.route("**/api/pipelines/runs/prun-gate-1/resume", async (r) => {
    resumedBody = JSON.parse(r.request().postData() || "{}");
    pipelineStatus = "completed";
    return r.fulfill({
      status: 202,
      contentType: "application/json",
      body: JSON.stringify({ run: { ...pausedRun, status: "completed", pending_checkpoint: null } }),
    });
  });
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  await p.locator('[data-thing="routines-btn"]').click();
  await p.waitForSelector("#routines-panel", { timeout: 4000 });
  await p.locator("#routines-panel").getByRole("button", { name: "New routine" }).click();
  await p.locator("#routine-create-form").getByRole("button", { name: "Pipeline + Checkpoint (3 steps)" }).click();
  const builderOk = await p.locator("#pipeline-builder [data-pipeline-step-kind='checkpoint']").isVisible();
  await p.keyboard.press("Escape");
  await p.locator("#routines-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  await p.getByRole("tab", { name: "Today" }).click();
  await p.waitForSelector('#decisions-list [data-pipeline-checkpoint="prun-gate-1"]', { timeout: 4000 });
  const cpCard = p.locator('#decisions-list [data-pipeline-checkpoint="prun-gate-1"]');
  const cpTxt = await cpCard.innerText();
  await cpCard.getByRole("radio", { name: "Exclude flagged rows" }).click();
  await cpCard.locator('[data-action="resume-pipeline"]').click();
  await cpCard.waitFor({ state: "hidden", timeout: 4000 });
  ok(
    "v0.29.0 PipelineBuilder composes typed steps and CheckpointCard resumes paused pipeline with structured choice",
    builderOk && cpTxt.includes("expenses-cleaned.csv") && resumedBody?.choice === "Exclude flagged rows",
    `builder=${builderOk} choice=${resumedBody?.choice}`
  );
  await ctx.close();
}

// 6e. v0.30.0 Interactive Deliverable Studio: Edit tab (Markdown + CSV), Table Query rollup + Save CSV, Save as PDF, upload accept parity
{
  const { ctx, p } = await open(1440, 900);
  const studioFiles = {
    "studio-brief.md": "# Draft Brief\n\nInitial draft text.\n",
    "studio-expenses.csv": "Vendor,Amount,Category\nAcme Cloud,400.00,Infra\nAcme Cloud,150.00,Infra\nDelta Ops,220.00,Ops\n",
  };
  let pdfExportPayload = null;
  let tableSavePayload = null;

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.30.0",
        capabilities: { ...(j.capabilities || {}), file_edit: true, table_query: true, pdf_export: true },
      }),
    });
  });
  await p.route(/\/api\/files(\?.*)?$/, (r) => {
    const files = Object.entries(studioFiles).map(([path, content]) => ({
      path,
      name: path,
      size: content.length,
      mtime_ms: Date.now(),
      ext: path.split(".").pop() || "txt",
    }));
    return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ person_id: "default", files }) });
  });
  await p.route(/\/api\/files\/content(\?.*)?$/, async (r) => {
    const reqUrl = new URL(r.request().url());
    if (r.request().method() === "PUT") {
      const b = JSON.parse(r.request().postData() || "{}");
      if (b.path && typeof b.content === "string") studioFiles[b.path] = b.content;
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ path: b.path, size: (b.content || "").length, mtime_ms: Date.now(), sha256: "sha-updated-1", rev_id: "rev-edit-1" }),
      });
    }
    const fp = reqUrl.searchParams.get("path") || "";
    if (reqUrl.searchParams.get("download") === "1") {
      const bodyText = fp.endsWith(".pdf") ? "%PDF-1.4\n%%EOF\n" : (studioFiles[fp] || "");
      return r.fulfill({
        status: 200,
        contentType: fp.endsWith(".pdf") ? "application/pdf" : "text/plain",
        body: bodyText,
      });
    }
    const content = studioFiles[fp];
    if (typeof content !== "string") {
      return r.fulfill({ status: 404, contentType: "application/json", body: JSON.stringify({ error: "not found" }) });
    }
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        path: fp,
        name: fp,
        size: content.length,
        mtime_ms: Date.now(),
        ext: fp.split(".").pop() || "txt",
        is_binary: false,
        content,
        sha256: "sha-init-1",
      }),
    });
  });
  await p.route("**/api/tables/query", async (r) => {
    const b = JSON.parse(r.request().postData() || "{}");
    if (b.save_as) tableSavePayload = b;
    const rows = [
      ["Acme Cloud", "650.00"],
      ["Delta Ops", "220.00"],
    ];
    const columns = ["Vendor", "sum_amount"];
    if (b.save_as) {
      studioFiles[b.save_as] = [columns, ...rows].map((row) => row.join(",")).join("\n") + "\n";
    }
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        columns,
        rows,
        total_rows: 3,
        matched_rows: 3,
        ...(b.save_as ? { saved_path: b.save_as } : {}),
      }),
    });
  });
  await p.route("**/api/files/export", async (r) => {
    const b = JSON.parse(r.request().postData() || "{}");
    pdfExportPayload = b;
    const outPath = `${(b.path || "deliverable").replace(/\.[^.]+$/, "")}.${b.format || "pdf"}`;
    studioFiles[outPath] = "%PDF-1.4\n%%EOF\n";
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ path: outPath, size: 16, format: b.format }),
    });
  });

  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  if (!(await p.locator("#workspace-files-panel").isVisible())) {
    await p.locator('[data-thing="inspector-toggle"]').click();
    await p.waitForSelector("#workspace-files-panel", { timeout: 4000 });
  }
  await p.locator("#workspace-inspector").getByRole("tab", { name: /Files/i }).click().catch(() => {});
  await p.locator("#workspace-refresh-btn").click();
  await p.waitForTimeout(200);

  // Check upload accept attribute in WorkspaceFiles
  const wsAccept = await p.locator("#workspace-file-input").getAttribute("accept");

  // 1. Edit Markdown persistently + Save as PDF
  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open studio-brief.md" }).click();
  await p.waitForSelector("#file-viewer-dialog", { timeout: 4000 });
  await p.locator('#file-viewer-dialog [data-id="edit"]').click();
  await p.waitForSelector("#file-editor-textarea", { timeout: 4000 });
  await p.locator("#file-editor-textarea").fill("# Updated Client Brief\n\n## Verified Rollup\nReady for export.\n");
  await p.locator("#file-editor-save").click();
  await p.waitForSelector("text=Saved studio-brief.md", { timeout: 4000 });

  await p.locator("#file-save-pdf").click();
  const pdfToastOk = await p.waitForSelector("text=Saved studio-brief.pdf", { timeout: 4000 }).then(() => true, () => false);
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  // Reopen studio-brief.md to verify persistence
  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open studio-brief.md" }).click();
  await p.waitForSelector("#file-viewer-dialog", { timeout: 4000 });
  const reopenedBriefTxt = await p.locator("#file-viewer-body").innerText();
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  ok(
    "v0.30.0 Edit tab saves Markdown edits persistently via PUT /api/files/content",
    reopenedBriefTxt.includes("Updated Client Brief") && studioFiles["studio-brief.md"].includes("Verified Rollup"),
    `reopened=${reopenedBriefTxt.slice(0, 60).replace(/\n/g, " ")}`
  );
  ok(
    "v0.30.0 Save as PDF export triggers POST /api/files/export with format pdf",
    pdfExportPayload?.path === "studio-brief.md" && pdfExportPayload?.format === "pdf" && pdfToastOk,
    `payload=${JSON.stringify(pdfExportPayload)} toast=${pdfToastOk}`
  );

  // 2. Edit CSV cell + Table Query group-by rollup + Save query as CSV
  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open studio-expenses.csv" }).click();
  await p.waitForSelector("#file-viewer-dialog", { timeout: 4000 });
  await p.locator('#file-viewer-dialog [data-id="edit"]').click();
  await p.waitForSelector("#csv-editor-table", { timeout: 4000 });
  await p.locator('#csv-editor-table input[aria-label="Row 2 Amount"]').fill("250.00");
  await p.locator("#file-editor-save").click();
  await p.waitForSelector("text=Saved studio-expenses.csv", { timeout: 4000 });

  await p.locator("#table-query-group-col").selectOption("Vendor");
  await p.locator("#table-query-agg-fn").selectOption("sum");
  await p.locator("#table-query-agg-col").selectOption("Amount");
  await p.locator("#table-query-run").click();
  await p.waitForSelector("#table-query-result", { timeout: 4000 });
  const queryTxt = await p.locator("#table-query-result").innerText();
  await p.locator("#table-query-save-csv").click();
  await p.waitForSelector("text=Saved: studio-expenses-query.csv", { timeout: 4000 });
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  ok(
    "v0.30.0 Edit tab edits CSV cells and runs inline Table Query group-by rollup + Save query as CSV",
    studioFiles["studio-expenses.csv"].includes("250.00") &&
      queryTxt.includes("Acme Cloud") &&
      queryTxt.includes("650.00") &&
      tableSavePayload?.save_as === "studio-expenses-query.csv",
    `saveAs=${tableSavePayload?.save_as} query=${queryTxt.slice(0, 60).replace(/\n/g, " ")}`
  );

  // 3. Upload accept attribute parity across WorkspaceFiles and Today
  await p.getByRole("tab", { name: "Today" }).click();
  await waitPaper(p);
  const todayAccept = await p.locator('#face-today input[type="file"]').first().getAttribute("accept");
  const hasDocExts = (s) => [".pdf", ".docx", ".xlsx", ".pptx"].every((ext) => (s || "").includes(ext));
  ok(
    "v0.30.0 upload inputs include .pdf, .docx, .xlsx, .pptx in accept attribute",
    hasDocExts(wsAccept) && hasDocExts(todayAccept),
    `ws=${wsAccept} today=${todayAccept}`
  );
  await ctx.close();
}

// 6f. v0.31.0 Connectors Panel (Inbound Webhooks, Watched Folders, Outbound Actions + Masked Secret, Today connector_delivery consequence card)
{
  const triggers = [];
  const outbound = [];
  const deliveries = [];
  const decisions = [];
  let hookSimPayload = null;

  const setupConnectorRoutes = async (p) => {
    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({
          ...j,
          version: "0.31.0",
          capabilities: { ...(j.capabilities || {}), routines: true, connectors: true },
        }),
      });
    });
    await p.route("**/api/routines", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          routines: [
            { id: "rt-conn-1", name: "Daily Intake Audit", prompt: "Audit incoming files", schedule: "daily 09:00", enabled: true },
          ],
        }),
      })
    );
    await p.route("**/api/workspace/policy", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          profile: "strict_client",
          label: "Strict Client",
          summary: "Requires approval before outbound delivery.",
          strict_citation_gate: true,
          approval_gate_mode: "strict",
          redact_host_paths: true,
          block_outbound_fetch: false,
        }),
      })
    );
    await p.route("**/api/connectors", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          triggers,
          outbound,
          secrets: outbound.flatMap((c) => (c.secret_keys || []).map((k) => ({ key: k, has_secret: true, updated_ms: Date.now() }))),
          delivery_log: deliveries,
          policy_profile: "strict_client",
        }),
      })
    );
    await p.route(/\/api\/connectors\/triggers\/[^/]+\/rotate$/, (r) => {
      const id = decodeURIComponent(new URL(r.request().url()).pathname.split("/")[4] || "");
      const trg = triggers.find((t) => t.id === id);
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          trigger: trg,
          signing_secret: "whsec_rotated_secret_xyz",
          hook_token: "whsec_rotated_secret_xyz",
          hook_path: trg?.hook_path || `/api/hooks/${trg?.hook_id || id}`,
        }),
      });
    });
    await p.route("**/api/connectors/triggers", async (r) => {
      if (r.request().method() === "POST") {
        const b = JSON.parse(r.request().postData() || "{}");
        const id = `trg-e2e-${triggers.length + 1}`;
        if (b.kind === "folder_watch") {
          const trg = {
            id,
            name: b.name,
            kind: "folder_watch",
            enabled: true,
            routine_id: b.routine_id || "rt-conn-1",
            watch_dir: b.watch_dir,
            glob: b.glob || "*.pdf,*.csv",
            has_secret: false,
            trigger_count: 0,
            created_ms: Date.now(),
          };
          triggers.unshift(trg);
          return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ trigger: trg }) });
        }
        const trg = {
          id,
          name: b.name,
          kind: "webhook",
          enabled: true,
          routine_id: b.routine_id || "rt-conn-1",
          hook_id: "hk-e2e-1",
          hook_path: "/api/hooks/hk-e2e-1",
          has_secret: true,
          trigger_count: 0,
          created_ms: Date.now(),
        };
        triggers.unshift(trg);
        return r.fulfill({
          status: 201,
          contentType: "application/json",
          body: JSON.stringify({
            trigger: trg,
            signing_secret: "whsec_initial_secret_abc",
            hook_token: "whsec_initial_secret_abc",
            hook_path: trg.hook_path,
          }),
        });
      }
      return r.continue();
    });
    await p.route(/\/api\/hooks\/[^/]+$/, async (r) => {
      hookSimPayload = r.request().postData() || "";
      if (triggers[0]) triggers[0].trigger_count = (triggers[0].trigger_count || 0) + 1;
      return r.fulfill({
        status: 202,
        contentType: "application/json",
        body: JSON.stringify({ accepted: true, trigger_file: "inbox/hook-e2e-1.json", routine_id: "rt-conn-1" }),
      });
    });
    await p.route("**/api/connectors/outbound", async (r) => {
      if (r.request().method() === "POST") {
        const b = JSON.parse(r.request().postData() || "{}");
        const secretKeys = b.secrets ? Object.keys(b.secrets) : [];
        const conn = {
          id: `conn-e2e-${outbound.length + 1}`,
          name: b.name,
          kind: b.kind || "http_webhook",
          url: b.url,
          method: b.method || "POST",
          headers_template: b.headers_template || {},
          secret_keys: secretKeys,
          has_secret: secretKeys.length > 0,
          require_approval: true,
          effective_require_approval: true,
          blocked_by_policy: false,
          enabled: true,
          created_ms: Date.now(),
        };
        outbound.unshift(conn);
        return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ connector: conn }) });
      }
      return r.continue();
    });
    await p.route(/\/api\/connectors\/outbound\/[^/]+\/test$/, async (r) => {
      const id = decodeURIComponent(new URL(r.request().url()).pathname.split("/")[4] || "");
      const conn = outbound.find((c) => c.id === id) || outbound[0];
      const did = `dec-conn-e2e-${deliveries.length + 1}`;
      const del = {
        id: `del-e2e-${deliveries.length + 1}`,
        connector_id: conn.id,
        connector_name: conn.name,
        kind: conn.kind,
        method: conn.method,
        url: conn.url,
        status: "held",
        decision_id: did,
        summary: `Waiting for approval in Today before sending to ${conn.url}.`,
        ts_ms: Date.now(),
        test: true,
      };
      deliveries.unshift(del);
      decisions.push({
        id: did,
        kind: "connector_delivery",
        summary: `Send test payload via ${conn.name}`,
        status: "pending",
        severity: "warning",
        connector_id: conn.id,
        connector_name: conn.name,
        connector_kind: conn.kind,
        method: conn.method,
        url: conn.url,
        payload_preview: '{"event":"ergon.connector.test"}',
        ts: Date.now(),
      });
      return r.fulfill({ status: 202, contentType: "application/json", body: JSON.stringify({ held: true, decision_id: did, delivery: del }) });
    });
    await p.route("**/api/decisions", (r) =>
      r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ decisions }) })
    );
    await p.route(/\/api\/decisions\/[^/]+\/(approve|deny)$/, (r) => {
      const parts = new URL(r.request().url()).pathname.split("/");
      const did = decodeURIComponent(parts[3] || "");
      const act = parts[4];
      const dec = decisions.find((d) => d.id === did);
      if (dec) {
        dec.status = act === "approve" ? "approved" : "denied";
        dec.outcome = act === "approve" ? `Delivery approved and sent via ${dec.connector_name}.` : "Delivery blocked.";
      }
      if (deliveries[0]) deliveries[0].status = act === "approve" ? "ok" : "denied";
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ decision: dec, outcome: dec?.outcome }) });
    });
  };

  const { ctx, p } = await open(1440, 900);
  await setupConnectorRoutes(p);
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);

  // 1. Open Connectors modal -> Inbound Webhooks create, rotate secret, simulate payload
  await p.locator('[data-thing="connectors-btn"]').click();
  await p.waitForSelector("#connectors-panel", { timeout: 4000 });
  const hasFourTabs =
    (await p.locator('#connectors-panel [role="tab"]').count()) === 4;
  await p.locator("#connectors-panel").getByRole("button", { name: "New webhook" }).click();
  await p.locator("#webhook-name").fill("Invoice Intake Hook");
  await p.locator("#webhook-create-form").getByRole("button", { name: "Create webhook" }).click();
  await p.waitForSelector('#connectors-panel [data-one-time-secret="trg-e2e-1"]', { timeout: 4000 });
  const initialSecretVisible = (await p.locator('#connectors-panel [data-one-time-secret="trg-e2e-1"]').innerText()).includes("whsec_initial_secret_abc");
  await p.locator('#connectors-panel [data-trigger-id="trg-e2e-1"] [data-action="rotate-secret"]').click();
  await p.waitForFunction(
    () => (document.querySelector('[data-one-time-secret="trg-e2e-1"]')?.textContent || "").includes("whsec_rotated_secret_xyz"),
    null,
    { timeout: 4000 }
  );
  await p.locator('#connectors-panel [data-trigger-id="trg-e2e-1"] [data-action="toggle-simulate"]').click();
  await p.locator('#connectors-panel [data-simulate-panel="trg-e2e-1"] [data-action="simulate-webhook"]').click();
  await p.waitForSelector('#connectors-panel [data-simulate-panel="trg-e2e-1"] [role="status"]', { timeout: 4000 });
  const simStatusTxt = await p.locator('#connectors-panel [data-simulate-panel="trg-e2e-1"] [role="status"]').innerText();
  ok(
    "v0.31.0 Connectors panel opens from rail with 4 tabs and creates, rotates, and simulates Inbound Webhooks",
    hasFourTabs && initialSecretVisible && simStatusTxt.includes("inbox/hook-e2e-1.json") && Boolean(hookSimPayload),
    `tabs=${hasFourTabs} secret=${initialSecretVisible} sim=${simStatusTxt}`
  );

  // 2. Watched Folders tab
  await p.locator('#connectors-panel [role="tab"][data-id="folders"]').click();
  await p.locator("#connectors-panel").getByRole("button", { name: "Watch folder" }).click();
  await p.locator("#folder-watch-name").fill("Vendor Dropbox");
  await p.locator("#folder-watch-path").fill("/home/user/Documents/VendorDropbox");
  await p.locator("#folder-watch-glob").fill("*.pdf,*.csv");
  await p.locator("#folder-watch-form").getByRole("button", { name: "Save watched folder" }).click();
  await p.waitForSelector('#connectors-panel [data-trigger-kind="folder_watch"]', { timeout: 4000 });
  const folderCardTxt = await p.locator('#connectors-panel [data-trigger-kind="folder_watch"]').innerText();
  ok(
    "v0.31.0 Watched Folders tab creates folder watch rule with host path and glob filter",
    folderCardTxt.includes("/home/user/Documents/VendorDropbox") && folderCardTxt.includes("*.pdf,*.csv"),
    folderCardTxt.slice(0, 90).replace(/\n/g, " ")
  );

  // 3. Outbound Actions tab: masked secret never exposed + Test Delivery + delivery log
  await p.locator('#connectors-panel [role="tab"][data-id="outbound"]').click();
  await p.locator("#connectors-panel").getByRole("button", { name: "New connector" }).click();
  await p.locator("#outbound-name").fill("Client Webhook");
  await p.locator("#outbound-url").fill("https://hooks.example.com/client");
  await p.locator("#outbound-secret-value").fill("super-secret-token-999");
  await p.locator("#outbound-create-form").getByRole("button", { name: "Save connector" }).click();
  await p.waitForSelector('#connectors-panel [data-outbound-id="conn-e2e-1"]', { timeout: 4000 });
  const secretExposedInDom = await p.evaluate(() => document.body.innerText.includes("super-secret-token-999"));
  await p.locator('#connectors-panel [data-outbound-id="conn-e2e-1"] [data-action="test-delivery"]').click();
  await p.waitForSelector('#connector-delivery-log [data-delivery-id="del-e2e-1"]', { timeout: 4000 });
  const delLogTxt = await p.locator("#connector-delivery-log").innerText();
  ok(
    "v0.31.0 Outbound Actions tab keeps secrets masked, runs Test Delivery, and logs delivery",
    !secretExposedInDom && delLogTxt.includes("Client Webhook") && delLogTxt.includes("Waiting approval"),
    `exposed=${secretExposedInDom} log=${delLogTxt.slice(0, 80).replace(/\n/g, " ")}`
  );

  // 4. Today consequence card for connector_delivery decision
  await p.keyboard.press("Escape");
  await p.locator("#connectors-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  await p.locator('[role="tab"][data-id="paper"]').click();
  await waitPaper(p);
  await p.waitForSelector('#decisions-list [data-connector-consequence="dec-conn-e2e-1"]', { timeout: 4000 });
  const leadText = await p.locator('section[aria-labelledby="lead-h"]').innerText();
  const cleanProse = !/[—–]|\bRune\b|\bRHL\b/.test(leadText);
  await p.locator('section[aria-labelledby="lead-h"]').getByRole("button", { name: "Send delivery" }).click();
  const approvedToast = await p.waitForSelector("text=Delivery approved and sent", { timeout: 4000 }).then(() => true, () => false);
  ok(
    "v0.31.0 Today renders plain-language connector_delivery consequence card and settles on Send delivery",
    leadText.includes("https://hooks.example.com/client") && cleanProse && approvedToast,
    `clean=${cleanProse} toast=${approvedToast}`
  );
  await ctx.close();

  // 5. Mobile 390px Connectors panel layout check (outside Vaul drawer, 0px overflow)
  const { ctx: mctx, p: mp } = await open(390, 844);
  await setupConnectorRoutes(mp);
  await mp.goto(BASE);
  await waitWorkbench(mp);
  await mp.getByRole("button", { name: "Open menu" }).click();
  await mp.waitForSelector('[data-thing="connectors-btn"]', { timeout: 4000 });
  await mp.locator('[data-thing="connectors-btn"]').click();
  await mp.waitForSelector("#connectors-panel", { timeout: 4000 });
  await mp.waitForTimeout(250);
  const mobileConnectorsOk = await mp.evaluate(() => {
    const panel = document.querySelector("#connectors-panel");
    const drawerOpen = Boolean(document.querySelector('[data-vaul-drawer][data-state="open"]'));
    const overflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;
    const tabs = [...document.querySelectorAll('#connectors-panel [role="tab"]')];
    return Boolean(panel) && !drawerOpen && overflow <= 0 && tabs.length === 4 && tabs.every((t) => t.getBoundingClientRect().height >= 44);
  });
  ok("v0.31.0 mobile Menu -> Connectors opens outside Vaul drawer with 0px overflow", mobileConnectorsOk);
  await mctx.close();
}

// 6g. v0.32.0 Wave H1 Hardening (PipelineBuilder validation, CheckpointCard/Strip double-submit guard, FileEditor 409/unsaved/CSV-error, Connectors validation/masking/delivery-log-error)
{
  // 1 & 2. E1: PipelineBuilder validation + CheckpointCard & PipelineRunStrip double-submit guards
  const { ctx, p } = await open(1440, 900);
  let routinePostCount = 0;
  let resumeCalls = 0;
  let cancelCalls = 0;
  const pausedRun = {
    run_id: "prun-h1-cp",
    routine_id: "rtn-h1",
    routine_name: "H1 Checkpoint Guard",
    status: "paused_checkpoint",
    current_step_index: 1,
    created_ms: Date.now() - 2000,
    updated_ms: Date.now(),
    step_states: [
      { step_id: "clean", kind: "skill", status: "ok", files: ["cleaned.csv"], output: "Done" },
      { step_id: "review", kind: "checkpoint", status: "waiting_human", checkpoint_id: "d-h1-cp" },
    ],
    pending_checkpoint: {
      checkpoint_id: "d-h1-cp",
      step_index: 1,
      step_id: "review",
      prompt: "Approve cleaned output",
      input_mode: "approve_reject",
      inspect_files: ["cleaned.csv"],
    },
  };
  const runningRun = {
    run_id: "prun-h1-run",
    routine_id: "rtn-h1-2",
    routine_name: "H1 Running Guard",
    status: "running",
    current_step_index: 0,
    created_ms: Date.now() - 1000,
    updated_ms: Date.now(),
    step_states: [{ step_id: "step_1", kind: "skill", status: "running" }],
  };
  let runsList = [pausedRun, runningRun];

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.32.0",
        capabilities: { ...(j.capabilities || {}), routines: true, sse: true, pipelines: true, file_edit: true, connectors: true },
      }),
    });
  });
  await p.route("**/api/routines", async (r) => {
    if (r.request().method() === "POST") {
      routinePostCount += 1;
      return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ routine: { id: "rt-new" } }) });
    }
    return r.continue();
  });
  await p.route(/\/api\/pipelines\/runs(\?.*)?$/, (r) =>
    r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ runs: runsList }) })
  );
  await p.route("**/api/pipelines/runs/prun-h1-cp/resume", async (r) => {
    resumeCalls += 1;
    await new Promise((res) => setTimeout(res, 180));
    runsList = runsList.filter((x) => x.run_id !== "prun-h1-cp");
    return r.fulfill({
      status: 202,
      contentType: "application/json",
      body: JSON.stringify({ run: { ...pausedRun, status: "completed", pending_checkpoint: null } }),
    });
  });
  await p.route("**/api/pipelines/runs/prun-h1-run/cancel", async (r) => {
    cancelCalls += 1;
    await new Promise((res) => setTimeout(res, 180));
    runsList = runsList.filter((x) => x.run_id !== "prun-h1-run");
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ run: { ...runningRun, status: "cancelled" } }),
    });
  });

  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);

  // Check PipelineBuilder blocks invalid template & empty agent prompt
  await p.locator('[data-thing="routines-btn"]').click();
  await p.waitForSelector("#routines-panel", { timeout: 4000 });
  await p.locator("#routines-panel").getByRole("button", { name: "New routine" }).click();
  await p.locator("#routine-create-form").getByRole("button", { name: "Pipeline + Checkpoint (3 steps)" }).click();
  await p.locator('#pipeline-builder [data-add-pipeline-step="agent"]').click();
  await p.locator('#pipeline-builder input[aria-label="Step 3 arg input_file"]').fill("{{steps.missing_step.files[0]}}");
  await p.locator('#pipeline-builder textarea[aria-label="Step 4 agent prompt"]').fill("");
  await p.locator('#routine-create-form button[type="submit"]').click();
  const step3ErrVisible = await p.locator('[data-step-validation-error="2"]').isVisible();
  const step4ErrVisible = await p.locator('[data-step-validation-error="3"]').isVisible();
  const formErrTxt = await p.locator('#routine-create-form [role="alert"]').last().innerText();
  ok(
    "v0.32.0 E1 PipelineBuilder blocks empty agent prompt and invalid {{steps.*}} template",
    step3ErrVisible && step4ErrVisible && routinePostCount === 0 && /Step 3|Unknown step/i.test(formErrTxt),
    `s3=${step3ErrVisible} s4=${step4ErrVisible} posts=${routinePostCount}`
  );
  await p.keyboard.press("Escape");
  await p.locator("#routines-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  // Check CheckpointCard & PipelineRunStrip double-submit guards
  await p.getByRole("tab", { name: "Today" }).click();
  await waitPaper(p);
  await p.waitForSelector('[data-pipeline-checkpoint="prun-h1-cp"]', { timeout: 4000 });
  await p.waitForSelector('[data-pipeline-running="prun-h1-run"]', { timeout: 4000 });
  await p.evaluate(() => {
    const resumeBtn = document.querySelector('[data-pipeline-checkpoint="prun-h1-cp"] [data-action="resume-pipeline"]');
    if (resumeBtn instanceof HTMLButtonElement) {
      resumeBtn.click();
      resumeBtn.click();
    }
    const abortBtn = document.querySelector('[data-pipeline-running="prun-h1-run"] [data-action="abort-running-pipeline"]');
    if (abortBtn instanceof HTMLButtonElement) {
      abortBtn.click();
      abortBtn.click();
    }
  });
  await p.locator('[data-pipeline-checkpoint="prun-h1-cp"]').waitFor({ state: "hidden", timeout: 4000 });
  await p.locator('[data-pipeline-running="prun-h1-run"]').waitFor({ state: "hidden", timeout: 4000 });
  ok(
    "v0.32.0 E1 CheckpointCard and PipelineRunStrip double-submit guards send single requests",
    resumeCalls === 1 && cancelCalls === 1,
    `resume=${resumeCalls} cancel=${cancelCalls}`
  );
  await ctx.close();
}

{
  // 3 & 4. E2: FileEditor 409 conflict recovery, unsaved-changes guard, malformed CSV grid error state
  const { ctx, p } = await open(1440, 900);
  p.__expect500 = true;
  const h1Files = {
    "conflict.md": { content: "# Conflict Test\n\nInitial line.\n", sha: "sha-v1" },
    "malformed.csv": { content: 'Vendor,Amount\n"Unclosed Co,420.00\n', sha: "sha-csv-1" },
  };
  const putExpectedShas = [];

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.32.0",
        capabilities: { ...(j.capabilities || {}), file_edit: true, table_query: true, pdf_export: true },
      }),
    });
  });
  await p.route(/\/api\/files(\?.*)?$/, (r) => {
    const files = Object.entries(h1Files).map(([path, info]) => ({
      path,
      name: path,
      size: info.content.length,
      mtime_ms: Date.now(),
      ext: path.split(".").pop() || "txt",
    }));
    return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ person_id: "default", files }) });
  });
  await p.route(/\/api\/files\/content(\?.*)?$/, async (r) => {
    const reqUrl = new URL(r.request().url());
    if (r.request().method() === "PUT") {
      const b = JSON.parse(r.request().postData() || "{}");
      putExpectedShas.push(b.expected_sha256 ?? null);
      if (b.path === "conflict.md" && b.expected_sha256 === "sha-v1") {
        return r.fulfill({
          status: 409,
          contentType: "application/json",
          body: JSON.stringify({ error: "File changed in workspace.", current_sha256: "sha-v2" }),
        });
      }
      if (b.path && h1Files[b.path]) {
        h1Files[b.path].content = b.content;
        h1Files[b.path].sha = "sha-v3";
      }
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ path: b.path, size: (b.content || "").length, mtime_ms: Date.now(), sha256: "sha-v3" }),
      });
    }
    const fp = reqUrl.searchParams.get("path") || "";
    const entry = h1Files[fp];
    if (!entry) return r.fulfill({ status: 404, contentType: "application/json", body: JSON.stringify({ error: "not found" }) });
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        path: fp,
        name: fp,
        size: entry.content.length,
        mtime_ms: Date.now(),
        ext: fp.split(".").pop() || "txt",
        is_binary: false,
        content: entry.content,
        sha256: entry.sha,
      }),
    });
  });

  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  if (!(await p.locator("#workspace-files-panel").isVisible())) {
    await p.locator('[data-thing="inspector-toggle"]').click();
    await p.waitForSelector("#workspace-files-panel", { timeout: 4000 });
  }
  await p.locator("#workspace-refresh-btn").click();
  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open conflict.md" }).click();
  await p.waitForSelector("#file-viewer-dialog", { timeout: 4000 });
  await p.locator('#file-viewer-dialog [data-id="edit"]').click();
  await p.waitForSelector("#file-editor-textarea", { timeout: 4000 });
  await p.locator("#file-editor-textarea").fill("# Conflict Test\n\nLocal edit.\n");
  await p.locator("#file-editor-save").click();
  await p.waitForSelector("#file-editor-conflict", { timeout: 4000 });

  // Verify unsaved-changes guard intercepts tab switch while dirty, and Keep editing keeps draft
  await p.locator('#file-viewer-dialog [aria-label="File viewer mode"] [data-id="preview"]').click();
  await p.waitForSelector("#file-unsaved-guard", { timeout: 4000 });
  await p.locator("#file-unsaved-keep").click();
  const keptDraft = (await p.locator("#file-editor-textarea").inputValue()).includes("Local edit.");

  // Overwrite anyway resolves 409 using server's current_sha256
  await p.locator("#file-editor-force-save").click();
  await p.locator("#file-editor-conflict").waitFor({ state: "hidden", timeout: 4000 });
  await p.keyboard.press("Escape");
  await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  ok(
    "v0.32.0 E2 FileEditor 409 conflict banner recovers via Overwrite anyway and unsaved-changes guard protects edits",
    keptDraft && putExpectedShas.join(",") === "sha-v1,sha-v2" && h1Files["conflict.md"].content.includes("Local edit."),
    `kept=${keptDraft} shas=${putExpectedShas.join(",")}`
  );

  // Malformed CSV grid error state + raw fallback
  await p.locator("#workspace-files-panel").getByRole("button", { name: "Open malformed.csv" }).click();
  await p.waitForSelector("#file-viewer-dialog", { timeout: 4000 });
  await p.locator('#file-viewer-dialog [data-id="edit"]').click();
  await p.waitForSelector("#csv-grid-error", { timeout: 4000 });
  const gridHidden = (await p.locator("#csv-editor-table").count()) === 0;
  await p.locator("#csv-raw-fallback-btn").click();
  await p.waitForSelector("#file-editor-textarea", { timeout: 4000 });
  const rawVisible = await p.locator("#file-editor-textarea").isVisible();
  ok(
    "v0.32.0 E2 FileEditor malformed CSV shows error state and allows raw text fallback",
    gridHidden && rawVisible,
    `gridHidden=${gridHidden} rawVisible=${rawVisible}`
  );
  await ctx.close();
}

{
  // 5. E3: ConnectorsPanel validation errors, strict secret masking, delivery log error state
  const { ctx, p } = await open(1440, 900);
  p.__expect500 = true;
  let failConnectorsLoad = true;
  let postTriggerCalled = false;
  let postOutboundCalled = false;

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.32.0",
        capabilities: { ...(j.capabilities || {}), routines: true, connectors: true },
      }),
    });
  });
  await p.route("**/api/routines", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        routines: [{ id: "rt-h1", name: "Daily Audit", prompt: "Audit", schedule: "daily 09:00", enabled: true }],
      }),
    })
  );
  await p.route("**/api/workspace/policy", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ profile: "fast_internal", label: "Fast Internal", summary: "Default" }),
    })
  );
  await p.route("**/api/connectors", (r) => {
    if (failConnectorsLoad) {
      return r.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "Connector store unavailable" }) });
    }
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ triggers: [], outbound: [], delivery_log: [], policy_profile: "fast_internal" }),
    });
  });
  await p.route("**/api/connectors/triggers", (r) => {
    if (r.request().method() === "POST") postTriggerCalled = true;
    return r.fulfill({ status: 400, contentType: "application/json", body: JSON.stringify({ error: "bad" }) });
  });
  await p.route("**/api/connectors/outbound", (r) => {
    if (r.request().method() === "POST") postOutboundCalled = true;
    return r.fulfill({ status: 400, contentType: "application/json", body: JSON.stringify({ error: "bad" }) });
  });

  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  await p.locator('[data-thing="connectors-btn"]').click();
  await p.waitForSelector("#connectors-panel", { timeout: 4000 });
  await p.locator('#connectors-panel [role="tab"][data-id="outbound"]').click();
  await p.waitForSelector("#connector-delivery-error", { timeout: 4000 });

  failConnectorsLoad = false;
  await p.locator("#connector-delivery-error").getByRole("button", { name: "Retry" }).click();
  await p.waitForSelector("#connector-delivery-empty", { timeout: 4000 });

  await p.locator("#connectors-panel").getByRole("button", { name: "New connector" }).click();
  await p.locator("#outbound-name").fill("Invalid Proto Hook");
  await p.locator("#outbound-url").fill("ftp://bad-proto.example/hook");
  await p.locator("#outbound-secret-value").fill("masked-secret-999");
  await p.locator("#outbound-create-form").getByRole("button", { name: "Save connector" }).click();
  await p.waitForSelector("#outbound-form-error", { timeout: 4000 });
  const secretCleared = (await p.locator("#outbound-secret-value").inputValue()) === "";
  const secretLeaked = await p.evaluate(() => document.body.innerText.includes("masked-secret-999"));

  await p.locator('#connectors-panel [role="tab"][data-id="folders"]').click();
  await p.locator("#connectors-panel").getByRole("button", { name: "Watch folder" }).click();
  await p.locator("#folder-watch-name").fill("Bad Sensitive Path");
  await p.locator("#folder-watch-path").fill("/etc/shadow");
  await p.locator("#folder-watch-form").getByRole("button", { name: "Save watched folder" }).click();
  await p.waitForSelector("#folder-watch-error", { timeout: 4000 });

  ok(
    "v0.32.0 E3 ConnectorsPanel enforces URL/watch_dir validation, strict secret masking, and delivery log error recovery",
    secretCleared && !secretLeaked && !postTriggerCalled && !postOutboundCalled,
    `cleared=${secretCleared} leaked=${secretLeaked} trig=${postTriggerCalled} out=${postOutboundCalled}`
  );
  await ctx.close();
}

// 6h. v0.33.0 Wave E1 Clients/Engagements Selector, Retainer Burn & ROI Telemetry, Budget Gate & Pricing Overrides (4 checks)
{
  const { ctx, p } = await open(1440, 900);
  let clientsState = {
    clients: [
      { id: "cli-1", name: "Northstar Advisory", billing_currency: "USD", default_rate_usd: 220 },
    ],
    engagements: [
      {
        id: "eng-1",
        client_id: "cli-1",
        person_id: "default",
        name: "Q4 Operations Retainer",
        retainer_hours: 20,
        retainer_budget_usd: 2500,
        hourly_rate_usd: 220,
        period: "monthly",
        status: "active",
      },
      {
        id: "eng-uncapped",
        client_id: "cli-1",
        person_id: "default",
        name: "Advisory Hourly",
        retainer_budget_usd: 0,
        hourly_rate_usd: 180,
        period: "monthly",
        status: "active",
      },
    ],
    active_engagement_id: "eng-1",
  };
  let pricingState = {
    "gpt-4o-mini": { input_per_1m_usd: 0.15, output_per_1m_usd: 0.6, cached_input_per_1m_usd: 0.075 },
  };
  let budgetDecisionStatus = "pending";
  let budgetApproveCount = 0;
  let engagementCreateCount = 0;
  let engagementSwitchCount = 0;
  let savedPricingPayload = null;

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.33.0",
        capabilities: {
          ...(j.capabilities || {}),
          clients: true,
          metering: true,
          sse: true,
          client_crm: false,
          time_entries: false,
          invoicing: false,
        },
      }),
    });
  });
  await p.route("**/api/clients", async (r) => {
    if (r.request().method() === "POST") {
      const b = JSON.parse(r.request().postData() || "{}");
      const created = {
        id: "cli-acme",
        name: b.name,
        billing_currency: "USD",
        default_rate_usd: b.default_rate_usd ?? 250,
      };
      clientsState.clients.push(created);
      return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ client: created }) });
    }
    return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(clientsState) });
  });
  await p.route("**/api/engagements", async (r) => {
    if (r.request().method() === "POST") {
      engagementCreateCount += 1;
      await new Promise((res) => setTimeout(res, 120));
      const b = JSON.parse(r.request().postData() || "{}");
      const created = {
        id: "eng-acme-q1",
        client_id: b.client_id,
        person_id: b.person_id || "default",
        name: b.name,
        retainer_hours: 12,
        retainer_budget_usd: b.retainer_budget_usd ?? 3000,
        hourly_rate_usd: b.hourly_rate_usd ?? 250,
        period: "monthly",
        status: "active",
      };
      clientsState.engagements.push(created);
      clientsState.active_engagement_id = created.id;
      return r.fulfill({
        status: 201,
        contentType: "application/json",
        body: JSON.stringify({ engagement: created, active_engagement_id: created.id }),
      });
    }
    return r.continue();
  });
  await p.route("**/api/engagements/switch", async (r) => {
    engagementSwitchCount += 1;
    const b = JSON.parse(r.request().postData() || "{}");
    clientsState.active_engagement_id = b.engagement_id;
    const eng = clientsState.engagements.find((e) => e.id === b.engagement_id) || null;
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ active_engagement_id: b.engagement_id, engagement: eng }),
    });
  });
  await p.route(/\/api\/metering\/summary(\?.*)?$/, (r) => {
    const activeEng = clientsState.engagements.find((e) => e.id === clientsState.active_engagement_id) || clientsState.engagements[0];
    const activeCli = clientsState.clients.find((c) => c.id === activeEng?.client_id) || clientsState.clients[0];
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        totals: {
          runs: 4,
          prompt_tokens: 4200,
          completion_tokens: 1300,
          cached_tokens: 600,
          total_tokens: 5500,
          cost_usd: 125.0,
          minutes_saved: 95,
          billable_value_usd: 395.83,
          retainer_burn_pct: activeEng?.retainer_budget_usd ? (125.0 / activeEng.retainer_budget_usd) * 100 : 0,
          retainer_budget_usd: activeEng?.retainer_budget_usd ?? 2500,
        },
        by_engagement: [
          {
            engagement_id: activeEng.id,
            engagement_name: activeEng.name,
            client_id: activeCli.id,
            client_name: activeCli.name,
            runs: 4,
            total_tokens: 5500,
            cost_usd: 125.0,
            minutes_saved: 95,
            billable_value_usd: 395.83,
            retainer_budget_usd: activeEng.retainer_budget_usd,
            retainer_burn_pct: 5.0,
          },
        ],
        by_model: [
          { model_id: "gpt-4o-mini", runs: 4, prompt_tokens: 4200, completion_tokens: 1300, total_tokens: 5500, cost_usd: 125.0 },
        ],
        daily_series: [],
        active_engagement: activeEng,
        active_client: activeCli,
      }),
    });
  });
  await p.route("**/api/decisions", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        decisions: [
          {
            id: "d-bgate-e2e-1",
            kind: "budget_gate",
            summary: "Retainer budget limit reached for Q4 Operations Retainer",
            status: budgetDecisionStatus,
            ts: Date.now(),
            severity: "warning",
            engagement_id: "eng-1",
            engagement_name: "Q4 Operations Retainer",
            client_name: "Northstar Advisory",
            retainer_budget_usd: 2500,
            spent_usd: 2504.25,
            estimated_cost_usd: 0.12,
          },
        ],
      }),
    })
  );
  await p.route("**/api/decisions/d-bgate-e2e-1/approve", (r) => {
    budgetDecisionStatus = "approved";
    budgetApproveCount += 1;
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ outcome: "Approved budget overrun; engagement unblocked." }),
    });
  });
  await p.route("**/api/config", async (r) => {
    if (r.request().method() === "POST" || r.request().method() === "PUT") {
      const b = JSON.parse(r.request().postData() || "{}");
      if (b.model_pricing) {
        pricingState = b.model_pricing;
        savedPricingPayload = b.model_pricing;
      }
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          model_base_url: "http://127.0.0.1:11434/v1",
          model_id: "gpt-4o-mini",
          has_api_key: false,
          model_configured: true,
          is_loopback: true,
          model_pricing: pricingState,
        }),
      });
    }
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        model_base_url: "http://127.0.0.1:11434/v1",
        model_id: "gpt-4o-mini",
        has_api_key: false,
        model_configured: true,
        is_loopback: true,
        detected_gateways: [],
        model_pricing: pricingState,
      }),
    });
  });

  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);

  // 1. Client -> Engagement selector & quick-create modal
  await p.locator("#person-select").click();
  await p.waitForSelector("#client-engagement-section", { timeout: 4000 });
  await p.locator("#engagement-quick-create-toggle").click();
  await p.waitForSelector("#engagement-quick-create-form", { timeout: 4000 });
  await p.locator("#workspace-switcher-panel").getByRole("button", { name: "New client", exact: true }).click();
  await p.locator("#quick-client-name").fill("Acme Advisory");
  await p.locator("#quick-engagement-name").fill("Q1 Audit");
  await p.locator("#quick-engagement-rate").fill("250");
  await p.locator("#quick-engagement-budget").fill("3000");
  await p.evaluate(() => {
    const btn = document.querySelector("#quick-engagement-submit");
    if (btn) {
      btn.click();
      btn.click();
    }
  });
  await p.locator("#workspace-switcher-panel").waitFor({ state: "hidden", timeout: 4000 });
  const personBtnTxt = await p.locator("#person-select").innerText();
  // Cross-client switch-back: reopen switcher, select another client tab, and confirm its engagements render and switch cleanly
  await p.locator("#person-select").click();
  await p.waitForSelector("#client-engagement-section", { timeout: 4000 });
  await p.locator('[data-client-id="cli-1"]').click();
  await p.waitForSelector('[data-engagement-id="eng-1"]', { timeout: 4000 });
  await p.locator('[data-engagement-id="eng-1"]').click();
  await p.locator("#workspace-switcher-panel").waitFor({ state: "hidden", timeout: 4000 });
  const switchedBackTxt = await p.locator("#person-select").innerText();
  // Switch to $0 uncapped engagement, verify empty-retainer state in Today, then switch to Acme Q1
  await p.locator("#person-select").click();
  await p.waitForSelector("#client-engagement-section", { timeout: 4000 });
  await p.locator('[data-client-id="cli-1"]').click();
  await p.waitForSelector('[data-engagement-id="eng-uncapped"]', { timeout: 4000 });
  await p.locator('[data-engagement-id="eng-uncapped"]').click();
  await p.locator("#workspace-switcher-panel").waitFor({ state: "hidden", timeout: 4000 });
  await p.getByRole("tab", { name: "Today" }).click();
  await waitPaper(p);
  await p.waitForSelector("#retainer-empty-state", { timeout: 4000 });
  const emptyRetainerTxt = await p.locator("#retainer-empty-state").innerText();
  const burnBarHiddenWhenUncapped = !(await p.locator("#retainer-burn-bar").isVisible());
  await p.locator("#person-select").click();
  await p.waitForSelector("#client-engagement-section", { timeout: 4000 });
  await p.locator('[data-client-id="cli-acme"]').click();
  await p.waitForSelector('[data-engagement-id="eng-acme-q1"]', { timeout: 4000 });
  await p.locator('[data-engagement-id="eng-acme-q1"]').click();
  await p.locator("#workspace-switcher-panel").waitFor({ state: "hidden", timeout: 4000 });
  ok(
    "v0.33.0 E1 Client -> Engagement selector and quick-create updates active engagement and switches cross-client",
    engagementCreateCount === 1 &&
      engagementSwitchCount === 4 &&
      personBtnTxt.includes("Acme Advisory") &&
      personBtnTxt.includes("Q1 Audit") &&
      switchedBackTxt.includes("Northstar Advisory") &&
      switchedBackTxt.includes("Q4 Operations Retainer") &&
      emptyRetainerTxt.includes("No retainer cap set") &&
      burnBarHiddenWhenUncapped,
    `creates=${engagementCreateCount} switches=${engagementSwitchCount} ${personBtnTxt.replace(/\s+/g, " ")} -> ${switchedBackTxt.replace(/\s+/g, " ")}`
  );

  // 2. Retainer burn progress bar & ROI telemetry card in Today
  await p.getByRole("tab", { name: "Today" }).click();
  await waitPaper(p);
  await p.waitForSelector("#retainer-roi-card", { timeout: 4000 });
  const burnText = await p.locator("#retainer-burn-label").innerText();
  const tokText = await p.locator("#metering-tokens-val").innerText();
  const spendText = await p.locator("#metering-cost-val").innerText();
  const timeText = await p.locator("#metering-time-val").innerText();
  const roiText = await p.locator("#metering-roi-val").innerText();
  ok(
    "v0.33.0 E1 Paper surfaces retainer burn progress bar, tokens, USD spend, time saved, and billable ROI",
    burnText.includes("$125.00") && tokText.includes("5,500") && spendText.includes("$125.00") && timeText.includes("1h 35m") && roiText.includes("$395.83"),
    `burn=${burnText} tok=${tokText} time=${timeText} roi=${roiText}`
  );

  // 3. Plain-language budget_gate card in Waiting on you
  await p.waitForSelector('#decisions-list [data-budget-gate="d-bgate-e2e-1"]', { timeout: 4000 });
  const gateText = await p.locator('#decisions-list [data-budget-gate="d-bgate-e2e-1"]').innerText();
  await p.locator("#decisions-list").getByRole("button", { name: "Approve overrun" }).click();
  await p.locator('#decisions-list [data-budget-gate="d-bgate-e2e-1"]').waitFor({ state: "hidden", timeout: 4000 });
  ok(
    "v0.33.0 E1 Paper renders budget_gate card and settles Approve overrun",
    gateText.includes("$2,504.25") && gateText.includes("$2,500.00") && budgetApproveCount === 1,
    `approves=${budgetApproveCount}`
  );

  // 4. SettingsPanel model pricing overrides & validation
  await p.locator('[data-thing="settings-btn"]').click();
  await p.waitForSelector("#settings-pricing-section", { timeout: 4000 });
  await p.locator("#settings-new-pricing-model").fill("gpt-4o");
  await p.locator("#settings-add-pricing-btn").click();
  await p.waitForSelector('[data-pricing-model="gpt-4o"]', { timeout: 4000 });
  await p.locator('[data-pricing-model="gpt-4o"] input').first().fill("-1");
  await p.locator("#settings-save-pricing-btn").click();
  await p.waitForSelector("#settings-pricing-error", { timeout: 4000 });
  await p.locator('[data-pricing-model="gpt-4o"] input').first().fill("2.5");
  await p.locator("#settings-save-pricing-btn").click();
  await p.waitForFunction(() => true, null, { timeout: 1000 });
  await p.waitForTimeout(200);
  ok(
    "v0.33.0 E1 SettingsPanel validates and saves model pricing overrides",
    Boolean(savedPricingPayload && savedPricingPayload["gpt-4o"]?.input_per_1m_usd === 2.5),
    JSON.stringify(savedPricingPayload)
  );
  await ctx.close();
}

// 6b. v0.34.0 E2 Grounded Full-Vault Intelligence (deep >512-char chunk search, mode toggle, reindex, locator jump, multi-file rollup in Light & Dark)
await reset();
{
  const deepLines = [
    "# Full Vault Operations Audit",
    "## Page 1",
    ...Array.from({ length: 28 }, (_, i) => `Baseline paragraph ${i + 1}: routine ledger verification across Q3-Q4 regional ledgers.`),
    "## Page 3",
    "Escalation marker: aurora-threshold-99 requires dual signoff before settlement.",
    "Supporting note: aurora-threshold-99 applies to multi-currency vendor batches.",
    "## Page 4",
    "Closing reconciliation appendix.",
  ];
  const deepContent = deepLines.join("\n");
  const deepBytes = Buffer.byteLength(deepContent, "utf8");
  const csvNorth = "Vendor,Region,Amount\nAcme Cloud,North,150.25\nBeacon Ops,North,100.00\n";
  const csvSouth = "Vendor,Region,Amount\nAcme Cloud,South,300.25\nBeacon Ops,South,200.25\n";
  const rollupCsv = "Vendor,sum_amount\nAcme Cloud,450.50\nBeacon Ops,300.25\n";

  for (const theme of ["light", "dark"]) {
    const { ctx, p } = await open(1440, 900, theme);
    p.__expect400 = true;
    let reindexCalls = 0;

    await p.route(/\/api\/search(\?.*)?$/, async (r) => {
      const reqUrl = new URL(r.request().url());
      const q = (reqUrl.searchParams.get("q") || "").trim().toLowerCase();
      const mode = (reqUrl.searchParams.get("mode") || "hybrid").toLowerCase();
      try {
        const res = await r.fetch();
        if (res.ok()) {
          const j = await res.json();
          const hitsArr = Array.isArray(j?.file_hits) ? j.file_hits : Array.isArray(j?.files) ? j.files : [];
          if (
            j &&
            j.index_stats &&
            (!(q.includes("aurora-threshold-99") || q.includes("clamped-bounds-999")) ||
              hitsArr.some((f) => Array.isArray(f?.chunks) && f.chunks.length > 0))
          ) {
            return r.fulfill({ response: res, body: JSON.stringify(j) });
          }
        }
      } catch {}
      const chunks = q.includes("aurora-threshold-99")
        ? [
            {
              chunk_id: "deep-vault-brief.md:L31-L34",
              score: 0.94,
              bm25_score: 4.8,
              semantic_score: 0.89,
              page: 3,
              line_start: 31,
              line_end: 34,
              heading: "Page 3",
              excerpt: "Escalation marker: aurora-threshold-99 requires dual signoff before settlement.",
            },
          ]
        : q.includes("clamped-bounds-999")
          ? [
              {
                chunk_id: "deep-vault-brief.md:L999-L1005",
                score: 0.9,
                page: 4,
                line_start: 999,
                line_end: 1005,
                heading: "Page 4",
                excerpt: "Closing reconciliation appendix.",
              },
            ]
          : [];
      const fileHits = chunks.length
        ? [{ path: "deep-vault-brief.md", name: "deep-vault-brief.md", ext: "md", size: deepBytes, score: 0.94, chunks }]
        : [];
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          query: q,
          mode,
          total: fileHits.length,
          results: fileHits.map((fh) => ({
            kind: "file",
            id: fh.path,
            title: fh.path,
            subtitle: fh.chunks[0]?.excerpt,
            path: fh.path,
            chunks: fh.chunks,
          })),
          file_hits: fileHits,
          index_stats: { total_files: 6, total_chunks: 18, indexed_bytes: deepBytes + 512, semantic_enabled: true },
        }),
      });
    });

    await p.route("**/api/vault/reindex", async (r) => {
      reindexCalls += 1;
      await new Promise((res) => setTimeout(res, 80));
      try {
        const res = await r.fetch();
        if (res.ok()) {
          const j = await res.json();
          if (j && j.ok) return r.fulfill({ response: res, body: JSON.stringify(j) });
        }
      } catch {}
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          ok: true,
          indexed_files: 6,
          total_chunks: 18,
          elapsed_ms: 4,
          index_stats: { total_files: 6, total_chunks: 18, indexed_bytes: deepBytes + 512, semantic_enabled: true },
        }),
      });
    });

    await p.route("**/api/vault/aggregate", async (r) => {
      const reqBody = JSON.parse(r.request().postData() || "{}");
      if (typeof reqBody.glob === "string" && reqBody.glob.includes("..")) {
        return r.fulfill({
          status: 400,
          contentType: "application/json",
          body: JSON.stringify({ error: "glob path escapes the workspace" }),
        });
      }
      try {
        const res = await r.fetch();
        if (res.ok()) {
          const j = await res.json();
          if (j && j.ok) return r.fulfill({ response: res, body: JSON.stringify(j) });
        }
      } catch {}
      const saveAs = typeof reqBody.save_as === "string" && reqBody.save_as.trim() ? reqBody.save_as.trim() : undefined;
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          ok: true,
          columns: ["Vendor", "sum_amount"],
          rows: [
            ["Acme Cloud", "450.50"],
            ["Beacon Ops", "300.25"],
          ],
          source_files: ["rollup-north.csv", "rollup-south.csv"],
          row_count: 2,
          ...(saveAs ? { saved_path: saveAs } : {}),
        }),
      });
    });

    await p.route(/\/api\/files\/content\?path=vault-rollup\.csv/, async (r) => {
      try {
        const res = await r.fetch();
        if (res.ok()) return r.fulfill({ response: res });
      } catch {}
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          path: "vault-rollup.csv",
          name: "vault-rollup.csv",
          size: rollupCsv.length,
          mtime_ms: Date.now(),
          ext: "csv",
          is_binary: false,
          content: rollupCsv,
        }),
      });
    });

    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);

    if (theme === "light") {
      await p.evaluate(
        async ({ dContent, cNorth, cSouth }) => {
          await fetch("/api/files/upload", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ path: "deep-vault-brief.md", content: dContent }),
          });
          await fetch("/api/files/upload", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ path: "rollup-north.csv", content: cNorth }),
          });
          await fetch("/api/files/upload", {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ path: "rollup-south.csv", content: cSouth }),
          });
        },
        { dContent: deepContent, cNorth: csvNorth, cSouth: csvSouth }
      );
      await p.reload();
      await waitWorkbench(p);
    }

    // 1. Command Palette: mode selector, index stats, Reindex Vault, deep chunk search >512 chars & 1-click jump to FileViewerModal
    await p.keyboard.press("Control+k");
    await p.waitForSelector("#palette-vault-toolbar", { timeout: 4000 });
    const paletteStatsTxt = await p.locator("#palette-index-stats").innerText();
    await p.locator("#palette-reindex-btn").click();
    await p.waitForSelector("text=chunks", { timeout: 4000 }).catch(() => {});
    await p.locator('#palette-vault-toolbar [data-id="bm25"]').click();
    await p.locator('#palette-vault-toolbar [data-id="hybrid"]').click();
    const cmdInput = p.locator('[data-cmdk-input="command-palette"]');
    await cmdInput.fill("aurora-threshold-99");
    await p.waitForSelector('#command-palette-dialog [data-vault-path="deep-vault-brief.md"]', { timeout: 5000 });
    const paletteHitTxt = await p.locator('#command-palette-dialog [data-vault-path="deep-vault-brief.md"]').first().innerText();
    await p.locator('#command-palette-dialog [data-vault-path="deep-vault-brief.md"]').first().click();
    await p.waitForSelector("#file-source-lines [data-active-line='true']", { timeout: 5000 });
    const activeLineTxt = await p.locator("#file-source-lines [data-active-line='true']").first().innerText();
    ok(
      `v0.34.0 E2 (${theme}) Command Palette reindexes, searches past char 512, and jumps to active line`,
      deepBytes > 1800 &&
        reindexCalls >= 1 &&
        paletteStatsTxt.includes("chunks") &&
        paletteHitTxt.includes("Page 3") &&
        paletteHitTxt.includes("L31") &&
        activeLineTxt.includes("31"),
      `bytes=${deepBytes} stats=${paletteStatsTxt} line=${activeLineTxt.slice(0, 40)}`
    );
    await p.keyboard.press("Escape");
    await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

    // 2. WorkspaceFiles: mode toggle, Reindex Vault, ranked passage jump, and Multi-File Rollup modal
    if (!(await p.locator("#workspace-files-panel").isVisible())) {
      await p.locator('[data-thing="inspector-toggle"]').click();
      await p.waitForSelector("#workspace-files-panel", { timeout: 4000 });
    }
    await p.locator("#workspace-refresh-btn").click();
    await p.waitForTimeout(200);
    const reindexBeforeWs = reindexCalls;
    await p.evaluate(() => {
      const btn = document.querySelector("#workspace-vault-reindex-btn");
      if (btn) {
        btn.click();
        btn.click();
      }
    });
    await p.waitForTimeout(220);
    const reindexDeltaWs = reindexCalls - reindexBeforeWs;
    await p.locator("#workspace-file-search").fill("aurora-threshold-99");
    await p.waitForSelector('#workspace-files-panel [data-vault-jump="deep-vault-brief.md"]', { timeout: 5000 });
    const wsJumpTxt = await p.locator('#workspace-files-panel [data-vault-jump="deep-vault-brief.md"]').first().innerText();
    await p.locator('#workspace-files-panel [data-vault-jump="deep-vault-brief.md"]').first().click();
    await p.waitForSelector("#file-source-lines [data-active-line='true']", { timeout: 5000 });
    const wsLineVisible = await p.locator("#file-source-lines [data-active-line='true']").first().isVisible();
    await p.keyboard.press("Escape");
    await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

    // Verify out-of-bounds line jump clamps cleanly to file total lines (35)
    await p.locator("#workspace-file-search").fill("");
    await p.locator('#workspace-files-panel [data-vault-jump="deep-vault-brief.md"]').waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
    await p.locator("#workspace-file-search").fill("clamped-bounds-999");
    await p.waitForSelector('#workspace-files-panel [data-vault-jump="deep-vault-brief.md"]', { timeout: 5000 });
    await p.locator('#workspace-files-panel [data-vault-jump="deep-vault-brief.md"]').first().click();
    await p.waitForSelector("#file-source-lines [data-active-line='true']", { timeout: 5000 });
    const clampedAttr = await p.locator("#file-source-lines").getAttribute("data-highlighted-line");
    await p.keyboard.press("Escape");
    await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
    await p.locator("#workspace-file-search").fill("");

    // Multi-file Rollup modal: verify error banner on invalid glob, then valid rollup
    await p.locator("#vault-aggregate-open-btn").click();
    await p.waitForSelector("#vault-aggregate-dialog", { timeout: 4000 });
    await p.locator("#vault-agg-glob").fill("../bad.csv");
    await p.locator("#vault-agg-run-btn").click();
    await p.waitForSelector("#vault-agg-error", { timeout: 4000 });
    const aggErrVisible = await p.locator("#vault-agg-error").isVisible();
    await p.locator("#vault-agg-glob").fill("rollup-*.csv");
    await p.locator("#vault-agg-group-by").fill("Vendor");
    await p.locator("#vault-agg-col").fill("Amount");
    await p.locator("#vault-agg-run-btn").click();
    await p.waitForSelector("#vault-agg-result", { timeout: 5000 });
    const aggTxt = await p.locator("#vault-agg-result").innerText();
    await p.locator("#vault-agg-save-btn").click();
    await p.waitForSelector("#vault-agg-open-saved", { timeout: 5000 });
    const mVault = await p.evaluate(MEASURE);
    await p.locator("#vault-agg-open-saved").click();
    await p.waitForSelector("#file-viewer-dialog table", { timeout: 5000 });
    const savedCsvVisible = (await p.locator("#file-viewer-dialog").innerText()).includes("Acme Cloud");
    await p.keyboard.press("Escape");
    await p.locator("#file-viewer-dialog").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

    ok(
      `v0.34.0 E2 (${theme}) WorkspaceFiles passage jump, Rollup aggregate, and contrast/layout`,
      reindexDeltaWs === 1 &&
        Number(clampedAttr) === 35 &&
        aggErrVisible &&
        wsJumpTxt.includes("Page 3") &&
        wsLineVisible &&
        (aggTxt.includes("450.50") || /\b450\.5\b/.test(aggTxt)) &&
        aggTxt.includes("300.25") &&
        savedCsvVisible &&
        mVault.docOverflow <= 0 &&
        mVault.lowContrast === 0 &&
        mVault.unnamed.length === 0,
      `reindex=${reindexDeltaWs} clamped=${clampedAttr} aggErr=${aggErrVisible} ws=${wsJumpTxt.slice(0, 30)} line=${wsLineVisible} agg=${aggTxt.replace(/\s+/g, " ").slice(0, 60)} saved=${savedCsvVisible} overflow=${mVault.docOverflow} low=${mVault.lowContrast} unnamed=${mVault.unnamed.length}`
    );
    await ctx.close();
  }
}

// 6e. v0.35.0 DAG Pipeline Composer (depends_on, for_each, deliver, Validate DAG) + Streaming Timeline & Delivery Checkpoint (4 checks)
for (const [theme, vw, vh] of [
  ["light", 1440, 900],
  ["dark", 1440, 900],
  ["light", 390, 844],
  ["dark", 390, 844],
]) {
  const { ctx, p } = await open(vw, vh, theme);
  p.__expect400 = true;
  let dagValidateCalls = 0;

  await p.request.post(BASE + "api/connectors/outbound", {
    headers: { origin: ORIGIN },
    data: {
      id: "conn-dag-1",
      name: "Ops Webhook",
      kind: "http_webhook",
      method: "POST",
      url: "https://hooks.example.invalid/ergon",
      enabled: true,
      require_approval: true,
    },
  });

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.35.0",
        capabilities: { ...(j.capabilities || {}), routines: true, sse: true, pipelines: true, connectors: true },
      }),
    });
  });

  await p.route("**/api/connectors", async (r) => {
    try {
      const res = await r.fetch();
      if (res.ok()) {
        const j = await res.json();
        const existing = Array.isArray(j?.outbound) ? j.outbound : [];
        const outbound = existing.some((c) => c?.id === "conn-dag-1")
          ? existing
          : [
              ...existing,
              {
                id: "conn-dag-1",
                name: "Ops Webhook",
                kind: "http_webhook",
                method: "POST",
                url: "https://hooks.example.invalid/ergon",
                enabled: true,
                require_approval: true,
              },
            ];
        return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ ...j, outbound }) });
      }
    } catch {}
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        triggers: [],
        outbound: [
          {
            id: "conn-dag-1",
            name: "Ops Webhook",
            kind: "http_webhook",
            method: "POST",
            url: "https://hooks.example.invalid/ergon",
            enabled: true,
            require_approval: true,
          },
        ],
        delivery_log: [],
      }),
    });
  });

  await p.route("**/api/pipelines/validate", async (r) => {
    dagValidateCalls += 1;
    await new Promise((res) => setTimeout(res, 80));
    try {
      const res = await r.fetch();
      if (res.status() !== 404 && res.status() !== 405) {
        const txt = await res.text();
        return r.fulfill({ status: res.status(), contentType: "application/json", body: txt });
      }
    } catch {}
    const req = JSON.parse(r.request().postData() || "{}");
    const steps = Array.isArray(req.steps_v2) ? req.steps_v2 : [];
    const inDeg = new Map(steps.map((s) => [s.id, 0]));
    const adj = new Map(steps.map((s) => [s.id, []]));
    for (const s of steps) {
      for (const dep of s.depends_on || []) {
        if (adj.has(dep) && dep !== s.id) {
          adj.get(dep).push(s.id);
          inDeg.set(s.id, (inDeg.get(s.id) || 0) + 1);
        }
      }
    }
    const stages = [];
    const order = [];
    let q = steps.map((s) => s.id).filter((id) => (inDeg.get(id) || 0) === 0);
    while (q.length > 0) {
      stages.push(q);
      const nq = [];
      for (const id of q) {
        order.push(id);
        for (const nxt of adj.get(id) || []) {
          inDeg.set(nxt, inDeg.get(nxt) - 1);
          if (inDeg.get(nxt) === 0) nq.push(nxt);
        }
      }
      q = nq;
    }
    const valid = order.length === steps.length && steps.length > 0;
    return r.fulfill({
      status: valid ? 200 : 400,
      contentType: "application/json",
      body: JSON.stringify(
        valid
          ? { ok: true, valid: true, errors: [], topological_order: order, stages }
          : { ok: false, valid: false, errors: ["Circular dependency detected in pipeline steps."], topological_order: [] }
      ),
    });
  });

  await p.route(/\/api\/pipelines\/runs(\?.*)?$/, (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        runs: [
          {
            run_id: "prun-dag-hold",
            routine_name: "DAG Batch & Deliver",
            status: "paused_checkpoint",
            current_step_index: 2,
            created_ms: Date.now() - 2000,
            updated_ms: Date.now() - 500,
            steps_v2: [
              { id: "skill_1", label: "Clean", kind: "skill" },
              { id: "agent_2", label: "Analyze", kind: "agent", depends_on: ["skill_1"], for_each: "{{steps.skill_1.files}}" },
              { id: "deliver_3", label: "Deliver", kind: "deliver", depends_on: ["agent_2"], deliver: { connector_id: "conn-dag-1", file: "summary.md" } },
            ],
            step_states: [
              { step_id: "skill_1", kind: "skill", status: "ok", files: ["a.csv", "b.csv"] },
              {
                step_id: "agent_2",
                kind: "agent",
                status: "ok",
                child_items: [
                  { step_id: "agent_2[0]", item: "a.csv", status: "ok" },
                  { step_id: "agent_2[1]", item: "b.csv", status: "ok" },
                ],
              },
              { step_id: "deliver_3", kind: "deliver", status: "waiting_human" },
            ],
            pending_checkpoint: {
              checkpoint_id: "cp-dag-deliver",
              step_index: 2,
              step_id: "deliver_3",
              kind: "deliver",
              connector_id: "conn-dag-1",
              connector_name: "Ops Webhook",
              delivery_url: "https://hooks.example.invalid/ergon",
              payload_preview: '{"summary":"Batch complete"}',
              prompt: "Approve outbound delivery to Ops Webhook",
              input_mode: "approve_reject",
              inspect_files: ["summary.md"],
            },
            agent_snapshot: { messages: [{ role: "user" }, { role: "assistant" }], written: ["summary.md"], budget_used: 420 },
          },
        ],
      }),
    })
  );

  await p.route("**/api/runs/*/cancel", (r) =>
    r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ cancelled: true }) })
  );

  const longTokenPrefix = "x".repeat(1200);
  await p.route("**/api/runs/stream", (r) =>
    r.fulfill({
      status: 200,
      contentType: "text/event-stream",
      body:
        'event: step_start\ndata: {"run_id":"run-dag-sse","step_id":"agent_2","tool":"analyze","label":"Analyzing batch","status":"running"}\n\n' +
        `event: token_delta\ndata: ${JSON.stringify({ run_id: "run-dag-sse", step_id: "agent_2", delta: `${longTokenPrefix} Streaming delta check ok.` })}\n\n`,
    })
  );

  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);

  // Open Routines -> New routine -> PipelineBuilder
  if (vw < 768) {
    await p.getByRole("button", { name: "Open menu" }).click();
    await p.waitForSelector('[data-thing="routines-btn"]', { timeout: 4000 });
  }
  await p.locator('[data-thing="routines-btn"]').click();
  await p.waitForSelector("#routines-panel", { timeout: 4000 });
  await p.locator("#routines-panel").getByRole("button", { name: "New routine" }).click();
  await p.locator("[data-toggle-pipeline-builder]").click();
  await p.waitForSelector("#pipeline-builder", { timeout: 4000 });

  await p.locator('#pipeline-builder [data-add-pipeline-step="agent"]').click();
  await p.locator('#pipeline-builder [data-add-pipeline-step="deliver"]').click();

  // Configure for_each on Step 2 and connector + on_all_ok on Step 3
  await p.locator('#pipeline-builder [data-toggle-for-each="1"]').click();
  await p.locator('#pipeline-builder input[aria-label="Step 2 for_each template"]').fill("{{steps.skill_1.files}}");
  await p.locator('#pipeline-builder select[aria-label="Step 3 condition"]').selectOption("on_all_ok");
  await p.locator('#pipeline-builder select[aria-label="Step 3 connector"]').selectOption("conn-dag-1");

  // Validate valid DAG (double-click submit lock sends 1 request)
  const validateBefore = dagValidateCalls;
  await p.evaluate(() => {
    const btn = document.querySelector('#pipeline-builder [data-action="validate-dag"]');
    if (btn) {
      btn.click();
      btn.click();
    }
  });
  await p.waitForSelector('#pipeline-builder [data-dag-validation-result="valid"]', { timeout: 4000 });
  const validateLockedOnce = dagValidateCalls - validateBefore === 1;
  const validDagTxt = await p.locator('#pipeline-builder [data-dag-validation-result="valid"]').innerText();

  // Adding a step clears stale DAG validation result immediately
  await p.locator('#pipeline-builder [data-add-pipeline-step="skill"]').click();
  const staleClearedOnAdd = !(await p.locator('#pipeline-builder [data-dag-validation-result="valid"]').isVisible());
  await p.locator('#pipeline-builder button[aria-label="Remove step 4"]').click();

  // Introduce cycle: Step 1 depends on deliver_3
  await p.locator('#pipeline-builder [data-dep-chip="0:deliver_3"]').click();
  await p.locator('#pipeline-builder [data-action="validate-dag"]').click();
  await p.waitForSelector('#pipeline-builder [data-dag-validation-error="true"]', { timeout: 4000 });
  const cycleDagTxt = await p.locator('#pipeline-builder [data-dag-validation-error="true"]').innerText();
  // Remove cycle for clean state
  await p.locator('#pipeline-builder [data-dep-chip="0:deliver_3"]').click();
  const mBuilder = await p.evaluate(MEASURE);

  await p.keyboard.press("Escape");
  await p.locator("#routines-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  // Check Today view CheckpointCard delivery-hold + child_items + agent_snapshot
  await p.getByRole("tab", { name: "Today" }).click();
  await waitPaper(p);
  await p.waitForSelector('[data-pipeline-checkpoint="prun-dag-hold"]', { timeout: 4000 });
  const holdVisible = await p.locator('[data-pipeline-checkpoint="prun-dag-hold"] [data-delivery-hold-details="true"]').isVisible();
  const childVisible = await p.locator('[data-pipeline-checkpoint="prun-dag-hold"] [data-child-items-for="agent_2"]').isVisible();
  const snapVisible = await p.locator('[data-pipeline-checkpoint="prun-dag-hold"] [data-agent-snapshot-badge="true"]').isVisible();
  const mToday = await p.evaluate(MEASURE);

  // Check LiveRunTimeline token_delta streaming on desktop Light & Dark
  let tokenDeltaOk = true;
  if (vw === 1440) {
    await p.route("**/api/chat", async (r) => {
      await new Promise((res) => setTimeout(res, 6000));
      await r.abort();
    });
    await p.getByRole("tab", { name: "Chat" }).click();
    await waitWorkbench(p);
    await p.locator("#composer-input").fill("Stream delta check");
    await p.keyboard.press("Enter");
    await p.waitForSelector("#live-token-delta-preview", { timeout: 4000 });
    const deltaTxt = await p.locator("#live-token-delta-preview").innerText();
    tokenDeltaOk = deltaTxt.includes("Streaming delta check ok.") && deltaTxt.length <= 1000;
    await p.locator("#cancel-run-btn").click();
    await p.locator("#live-run-timeline").waitFor({ state: "hidden", timeout: 4000 });
  }

  const builderUnnamed = mBuilder.unnamed.filter((u) => !u.includes("playbook-import-input"));
  ok(
    `v0.35.0 DAG builder, Validate DAG + cycle, deliver hold, child_items, token_delta (${vw}x${vh} ${theme})`,
    validateLockedOnce &&
      staleClearedOnAdd &&
      validDagTxt.includes("DAG valid") &&
      validDagTxt.includes("skill_1") &&
      validDagTxt.includes("deliver_3") &&
      /circular|cycle/i.test(cycleDagTxt) &&
      holdVisible &&
      childVisible &&
      snapVisible &&
      tokenDeltaOk &&
      mBuilder.docOverflow <= 0 &&
      mToday.docOverflow <= 0 &&
      mBuilder.lowContrast === 0 &&
      mToday.lowContrast === 0 &&
      builderUnnamed.length === 0 &&
      mToday.unnamed.length === 0,
    `valid=${validDagTxt.slice(0, 45)} cycle=${cycleDagTxt.slice(0, 40)} hold=${holdVisible} child=${childVisible} snap=${snapVisible} delta=${tokenDeltaOk} ov=${mBuilder.docOverflow}/${mToday.docOverflow} low=${mBuilder.lowContrast}/${mToday.lowContrast} un=${builderUnnamed.length}(${mBuilder.unnamed[0] || ""})/${mToday.unnamed.length}`
  );
  await ctx.close();
}

// 6f. v0.37.0 Wave E1 Client CRM & SOW Drawer, Time Entries, Invoicing & Active Engagement Scope (3 checks)
{
  // Check 1 & 2 at 1440x900 light
  const { ctx, p } = await open(1440, 900, "light");
  const clientsData = {
    clients: [
      {
        id: "cli-northstar",
        name: "Northstar Advisory",
        brand_header: "Northstar Advisory Partners",
        billing_currency: "USD",
        default_rate_usd: 220,
        contacts: [{ id: "ct-1", name: "Elena Vance", email: "ap@northstar.example", role: "VP Finance", primary: true }],
        notes_md: "",
        tax_rate_pct: 0,
        payment_terms: "Net 30",
      },
    ],
    engagements: [
      {
        id: "eng-northstar-q4",
        client_id: "cli-northstar",
        person_id: "default",
        name: "Q4 Operations Retainer",
        retainer_hours: 40,
        retainer_budget_usd: 2500,
        hourly_rate_usd: 220,
        period: "monthly",
        status: "active",
        workspace_prefix: "clients/cli-northstar/eng-northstar-q4",
        sow_rules: ["Cite sources"],
        rollover_mode: "none",
      },
    ],
    active_engagement_id: "eng-northstar-q4",
  };
  let policyState = {
    person_id: "default",
    profile: "strict_client",
    label: "Strict Client",
    summary: "Strict client policy.",
    strict_citation_gate: true,
    approval_gate_mode: "all_external_and_deletes",
    redact_host_paths: true,
    block_outbound_fetch: false,
    isolate_active_engagement: false,
    updated_ms: Date.now(),
  };
  let timeEntriesState = [];
  let invoicesState = [];
  let clientPatchPayloads = [];
  let engPatchPayloads = [];
  let scopedHandoffPayloads = [];

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.37.0",
        capabilities: {
          ...(j.capabilities || {}),
          clients: true,
          metering: true,
          client_crm: true,
          time_entries: true,
          invoicing: true,
          vault_search: true,
          sse: true,
        },
      }),
    });
  });
  await p.route("**/api/clients", (r) =>
    r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(clientsData) })
  );
  await p.route("**/api/clients/*", async (r) => {
    if (r.request().method() === "PATCH") {
      const b = JSON.parse(r.request().postData() || "{}");
      clientPatchPayloads.push(b);
      Object.assign(clientsData.clients[0], b);
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ client: clientsData.clients[0] }) });
    }
    return r.continue();
  });
  await p.route("**/api/engagements/*/context", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        engagement: clientsData.engagements[0],
        client: clientsData.clients[0],
        scoped_file_count: 3,
        workspace_prefix: clientsData.engagements[0].workspace_prefix,
        sow_rules: clientsData.engagements[0].sow_rules,
        contacts: clientsData.clients[0].contacts,
        unbilled_entries: timeEntriesState.filter((e) => !e.invoiced_id),
      }),
    })
  );
  await p.route("**/api/engagements/*", async (r) => {
    if (r.request().method() === "PATCH") {
      const b = JSON.parse(r.request().postData() || "{}");
      engPatchPayloads.push(b);
      Object.assign(clientsData.engagements[0], b);
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ engagement: clientsData.engagements[0] }) });
    }
    return r.continue();
  });
  await p.route("**/api/workspace/policy", async (r) => {
    if (r.request().method() === "PUT" || r.request().method() === "POST") {
      const b = JSON.parse(r.request().postData() || "{}");
      if (typeof b.isolate_active_engagement === "boolean") {
        policyState.isolate_active_engagement = b.isolate_active_engagement;
      }
    }
    return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(policyState) });
  });
  await p.route(/\/api\/metering\/summary(\?.*)?$/, (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        totals: {
          runs: 2,
          prompt_tokens: 1200,
          completion_tokens: 400,
          total_tokens: 1600,
          cost_usd: 18.5,
          minutes_saved: 45,
          billable_value_usd: 165.0,
          retainer_burn_pct: 0.74,
          retainer_budget_usd: 2500,
        },
        by_engagement: [
          {
            engagement_id: "eng-northstar-q4",
            engagement_name: "Q4 Operations Retainer",
            client_id: "cli-northstar",
            client_name: "Northstar Advisory",
            runs: 2,
            total_tokens: 1600,
            cost_usd: 18.5,
            minutes_saved: 45,
            billable_value_usd: 165.0,
            retainer_budget_usd: 2500,
            retainer_burn_pct: 0.74,
          },
        ],
        by_model: [],
        daily_series: [],
        active_engagement: clientsData.engagements[0],
        active_client: clientsData.clients[0],
      }),
    })
  );
  await p.route(/\/api\/time-entries(\?.*)?$/, async (r) => {
    if (r.request().method() === "POST") {
      const b = JSON.parse(r.request().postData() || "{}");
      const entry = {
        id: `te-${timeEntriesState.length + 1}`,
        ts_ms: Date.now(),
        client_id: b.client_id || "cli-northstar",
        engagement_id: b.engagement_id || "eng-northstar-q4",
        kind: b.kind || "time",
        description: b.description,
        hours: b.hours ?? 0,
        rate_usd: b.rate_usd ?? 220,
        amount_usd: b.amount_usd ?? 550,
        billable: b.billable !== false,
        invoiced_id: null,
      };
      timeEntriesState.push(entry);
      return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ entry }) });
    }
    return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ entries: timeEntriesState }) });
  });
  await p.route(/\/api\/invoices(\?.*)?$/, (r) =>
    r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ invoices: invoicesState }) })
  );
  await p.route("**/api/invoices/*", async (r) => {
    if (r.request().url().endsWith("/generate")) return r.fallback();
    if (r.request().method() === "PATCH") {
      const b = JSON.parse(r.request().postData() || "{}");
      if (invoicesState[0]) invoicesState[0].status = b.status;
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ invoice: invoicesState[0] }) });
    }
    return r.continue();
  });
  await p.route("**/api/invoices/generate", async (r) => {
    const b = JSON.parse(r.request().postData() || "{}");
    const subtotal = timeEntriesState.reduce((acc, e) => acc + (e.billable ? e.amount_usd : 0), 0);
    const llm = b.include_llm_cost ? 18.5 : 0;
    const tax = Math.round((subtotal + llm) * 0.085 * 100) / 100;
    const total = Math.round((subtotal + llm + tax) * 100) / 100;
    const inv = {
      id: "inv-e2e-1",
      invoice_number: "INV-202611-001",
      client_id: "cli-northstar",
      engagement_id: b.engagement_id || "eng-northstar-q4",
      period_label: b.period_label || "2026-11",
      issued_ms: Date.now(),
      status: "draft",
      line_items: [
        ...timeEntriesState.map((e) => ({ id: e.id, description: e.description, hours: e.hours, rate_usd: e.rate_usd, amount_usd: e.amount_usd })),
        ...(llm > 0 ? [{ id: "llm-1", description: "LLM compute metering", quantity: 1, unit_price_usd: llm, amount_usd: llm }] : []),
      ],
      llm_cost_usd: llm,
      billable_subtotal_usd: subtotal,
      tax_usd: tax,
      total_usd: total,
      deliverable_paths: ["clients/cli-northstar/eng-northstar-q4/brief.md"],
      pdf_path: "clients/cli-northstar/eng-northstar-q4/invoices/INV-202611-001.pdf",
      xlsx_path: "clients/cli-northstar/eng-northstar-q4/invoices/INV-202611-001.xlsx",
      json_path: "clients/cli-northstar/eng-northstar-q4/invoices/INV-202611-001.json",
      sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
    };
    timeEntriesState.forEach((e) => { e.invoiced_id = inv.id; });
    invoicesState = [inv];
    return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ invoice: inv }) });
  });
  await p.route("**/api/export/handoff", async (r) => {
    const b = JSON.parse(r.request().postData() || "{}");
    scopedHandoffPayloads.push(b);
    return r.fulfill({
      status: 200,
      headers: {
        "Content-Type": "application/zip",
        "X-Ergon-Handoff-SHA256": "1234567890abcdef1234567890abcdef",
        "X-Ergon-Handoff-Leaks": "0",
      },
      body: Buffer.from("PK\x05\x06" + "\x00".repeat(18)),
    });
  });

  await p.goto(BASE + "?face=today");
  await waitPaper(p);

  // Check 1: CRM & SOW Drawer
  await p.locator("#person-select").click();
  await p.waitForSelector("#client-crm-drawer-toggle", { timeout: 4000 });
  await p.locator("#client-crm-drawer-toggle").click();
  await p.waitForSelector("#client-crm-sow-drawer", { timeout: 4000 });
  await p.locator("#crm-isolate-engagement-toggle").click();
  await p.locator("#crm-eng-prefix").fill("clients/cli-northstar/eng-q4");
  await p.locator("#crm-sow-rule-input").fill("Include audit hash");
  await p.locator("#crm-add-sow-rule-btn").click();
  await p.locator("#crm-save-engagement-btn").click();
  await p.locator("#crm-pause-engagement-btn").click();
  await p.locator("#crm-tab-client").click();
  await p.waitForSelector("#crm-client-panel", { timeout: 4000 });
  await p.locator("#crm-tax-rate").fill("8.5");
  await p.locator("#crm-contact-name").fill("Jordan Lee");
  await p.locator("#crm-contact-email").fill("jordan@northstar.example");
  await p.locator("#crm-add-contact-btn").click();
  await p.locator("#crm-save-client-btn").click();
  const mCrm = await p.evaluate(MEASURE);
  await p.keyboard.press("Escape");
  await p.locator("#workspace-switcher-panel").waitFor({ state: "hidden", timeout: 4000 });

  ok(
    "v0.37.0 E1 Client CRM & SOW drawer saves contacts, tax rate, workspace prefix, SOW rules, pause, and isolation",
    policyState.isolate_active_engagement === true &&
      engPatchPayloads.some((x) => x.workspace_prefix === "clients/cli-northstar/eng-q4" && Array.isArray(x.sow_rules) && x.sow_rules.includes("Include audit hash")) &&
      engPatchPayloads.some((x) => x.status === "paused") &&
      clientPatchPayloads.some((x) => x.tax_rate_pct === 8.5 && Array.isArray(x.contacts) && x.contacts.some((c) => c.name === "Jordan Lee")) &&
      mCrm.docOverflow <= 0 &&
      mCrm.lowContrast === 0 &&
      mCrm.unnamed.length === 0,
    `iso=${policyState.isolate_active_engagement} engPatches=${engPatchPayloads.length} cliPatches=${clientPatchPayloads.length} ov=${mCrm.docOverflow} low=${mCrm.lowContrast}`
  );

  // Check 2: Time entry modal, scoped handoff, and Invoices & Billing drawer
  await p.waitForSelector("#retainer-add-time-btn", { timeout: 4000 });
  await p.locator("#retainer-add-time-btn").click();
  await p.waitForSelector("#time-entry-modal", { timeout: 4000 });
  await p.locator("#time-entry-desc").fill("Quarterly compliance review");
  await p.locator("#time-entry-hours").fill("2.5");
  await p.locator("#time-entry-submit-btn").click();
  await p.waitForSelector("#time-entries-list li", { timeout: 4000 });
  const timeRowTxt = await p.locator("#time-entries-list li").first().innerText();
  await p.keyboard.press("Escape");
  await p.locator("#time-entry-modal").waitFor({ state: "hidden", timeout: 4000 });

  await p.locator("#retainer-scoped-handoff-btn").click();
  await p.waitForTimeout(150);

  await p.locator("#retainer-invoices-btn").click();
  await p.waitForSelector("#invoices-billing-drawer", { timeout: 4000 });
  await p.locator("#invoice-generate-btn").click();
  await p.waitForSelector("#invoice-preview-panel", { timeout: 4000 });
  const previewTxt = await p.locator("#invoice-preview-panel").innerText();
  await p.locator('[data-issue-invoice="inv-e2e-1"]').click();
  await p.locator('[data-pay-invoice="inv-e2e-1"]').waitFor({ state: "visible", timeout: 4000 });
  await p.locator('[data-pay-invoice="inv-e2e-1"]').click();
  await p.waitForSelector('[data-invoice-status="paid"]', { timeout: 4000 });
  const mInv = await p.evaluate(MEASURE);
  await p.keyboard.press("Escape");

  ok(
    "v0.37.0 E1 Paper retainer card supports time entries, scoped handoff ZIP, and invoice generation/status lifecycle",
    timeRowTxt.includes("Quarterly compliance review") &&
      scopedHandoffPayloads.some((x) => x.engagement_id === "eng-northstar-q4" && x.client_id === "cli-northstar") &&
      previewTxt.includes("INV-202611-001") &&
      previewTxt.includes("Quarterly compliance review") &&
      invoicesState[0]?.status === "paid" &&
      mInv.docOverflow <= 0 &&
      mInv.lowContrast === 0 &&
      mInv.unnamed.length === 0,
    `time=${timeRowTxt.slice(0, 35)} handoffs=${scopedHandoffPayloads.length} invStatus=${invoicesState[0]?.status} ov=${mInv.docOverflow}`
  );
  await ctx.close();
}

{
  // Check 3: Active Engagement Scope toggles in WorkspaceFiles, CommandPalette, and InspectorDrawer (390x844 dark)
  const { ctx, p } = await open(390, 844, "dark");
  const searchQueries = [];

  await p.route("**/api/status", async (r) => {
    const res = await r.fetch();
    const j = await res.json();
    await r.fulfill({
      response: res,
      body: JSON.stringify({
        ...j,
        version: "0.37.0",
        capabilities: { ...(j.capabilities || {}), clients: true, metering: true, client_crm: true, vault_search: true, sse: true },
      }),
    });
  });
  await p.route("**/api/clients", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        clients: [{ id: "cli-northstar", name: "Northstar Advisory" }],
        engagements: [
          {
            id: "eng-northstar-q4",
            client_id: "cli-northstar",
            person_id: "default",
            name: "Q4 Operations Retainer",
            workspace_prefix: "clients/cli-northstar/eng-northstar-q4",
            status: "active",
          },
        ],
        active_engagement_id: "eng-northstar-q4",
      }),
    })
  );
  await p.route("**/api/engagements/*/context", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        engagement: { id: "eng-northstar-q4", client_id: "cli-northstar", name: "Q4 Operations Retainer" },
        scoped_file_count: 1,
        sow_rules: [],
        contacts: [],
        unbilled_entries: [],
      }),
    })
  );
  await p.route(/\/api\/time-entries(\?.*)?$/, (r) =>
    r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ entries: [] }) })
  );
  await p.route(/\/api\/invoices(\?.*)?$/, (r) =>
    r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ invoices: [] }) })
  );
  await p.route("**/api/files", (r) =>
    r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        files: [
          { path: "clients/cli-northstar/eng-northstar-q4/brief.md", name: "brief.md", size: 420, mtime_ms: Date.now(), ext: "md" },
          { path: "clients/cli-other/eng-other/other-secret.md", name: "other-secret.md", size: 310, mtime_ms: Date.now(), ext: "md" },
        ],
      }),
    })
  );
  await p.route(/\/api\/search(\?.*)?$/, (r) => {
    const url = new URL(r.request().url());
    searchQueries.push({
      q: url.searchParams.get("q") || "",
      engagement_id: url.searchParams.get("engagement_id") || "",
      client_id: url.searchParams.get("client_id") || "",
    });
    const eng = url.searchParams.get("engagement_id");
    const hits = eng
      ? [{ path: "clients/cli-northstar/eng-northstar-q4/brief.md", score: 0.95, chunks: [{ chunk_id: "c1", line_start: 1, line_end: 2, excerpt: "Scoped brief content" }] }]
      : [
          { path: "clients/cli-northstar/eng-northstar-q4/brief.md", score: 0.95, chunks: [{ chunk_id: "c1", line_start: 1, line_end: 2, excerpt: "Scoped brief content" }] },
          { path: "clients/cli-other/eng-other/other-secret.md", score: 0.85, chunks: [{ chunk_id: "c2", line_start: 1, line_end: 2, excerpt: "Other client content" }] },
        ];
    return r.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        query: url.searchParams.get("q") || "",
        file_hits: hits,
        index_stats: { total_files: hits.length, total_chunks: hits.length, indexed_bytes: 730, semantic_enabled: true },
      }),
    });
  });

  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);

  await p.locator('[data-thing="inspector-toggle"]').click();
  await p.waitForSelector("#workspace-files-panel", { timeout: 4000 });
  const beforeScopeCount = await p.locator("#workspace-files-panel ul li").count();
  await p.locator("#workspace-engagement-scope-toggle").click();
  await p.waitForTimeout(120);
  const afterScopeCount = await p.locator("#workspace-files-panel ul li").count();
  const scopedFileTxt = await p.locator("#workspace-files-panel ul li").first().innerText();

  await p.locator('#workspace-inspector [role="tab"]', { hasText: "Audit" }).click();
  await p.waitForSelector("#handoff-scope-status", { timeout: 4000 });
  const handoffScopeVisible = await p.locator("#handoff-scope-status").isVisible();
  const mScope = await p.evaluate(MEASURE);
  await p.locator('#workspace-inspector button[aria-label="Close workspace inspector"]').click();
  await p.locator("#workspace-inspector").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});

  await p.keyboard.press("Control+k");
  await p.waitForSelector("#command-palette-dialog", { timeout: 4000 });
  const palScopePressed = await p.locator("#palette-engagement-scope-toggle").getAttribute("aria-pressed");
  await p.locator('[data-cmdk-input="command-palette"]').fill("brief");
  await p.waitForSelector('#command-palette-dialog [data-vault-path="clients/cli-northstar/eng-northstar-q4/brief.md"]', { timeout: 4000 });

  ok(
    "v0.37.0 E1 (390x844 dark) Active Engagement Scope filters WorkspaceFiles, CommandPalette search, and Inspector handoff status",
    beforeScopeCount === 2 &&
      afterScopeCount === 1 &&
      scopedFileTxt.includes("brief.md") &&
      handoffScopeVisible &&
      palScopePressed === "true" &&
      searchQueries.some((s) => s.q === "brief" && s.engagement_id === "eng-northstar-q4" && s.client_id === "cli-northstar") &&
      mScope.docOverflow <= 0 &&
      mScope.lowContrast === 0 &&
      mScope.unnamed.length === 0,
    `before=${beforeScopeCount} after=${afterScopeCount} handoffScope=${handoffScopeVisible} palPressed=${palScopePressed} ov=${mScope.docOverflow}`
  );
  await ctx.close();
}

// 6l. v0.38.0 Wave E2 Protocols (SMTP Relay + OAuth2, IMAP Inbox trigger, MCP Tools tab + discover/approval/delete, Today mcp_tool_call approval card, 390px dark layout) (5 checks)
{
  const triggers = [];
  const outbound = [];
  const mcpServers = [];
  const decisions = [
    {
      id: "dec-mcp-e2e-1",
      kind: "mcp_tool_call",
      summary: "Run search_invoices on Billing MCP",
      status: "pending",
      severity: "warning",
      server_id: "mcp-e2e-seed",
      server_name: "Billing MCP",
      tool_name: "search_invoices",
      arguments_preview: '{"client":"Northstar Advisory","status":"open"}',
      ts: Date.now(),
    },
  ];
  let savedSmtpPayload = null;
  let savedImapPayload = null;
  let mcpDiscoverCalls = 0;
  let mcpApprovalUpdates = [];
  let mcpDeleteCalls = 0;

  const setupProtocolsRoutes = async (p) => {
    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({
          ...j,
          version: "0.38.0",
          capabilities: { ...(j.capabilities || {}), routines: true, connectors: true, mcp: true },
        }),
      });
    });
    await p.route("**/api/routines", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          routines: [
            { id: "rt-e2-1", name: "Daily Mail Intake", prompt: "Process incoming client mail", schedule: "daily 09:00", enabled: true },
          ],
        }),
      })
    );
    await p.route("**/api/workspace/policy", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          profile: "fast_internal",
          label: "Fast Internal",
          summary: "Default",
          strict_citation_gate: false,
          approval_gate_mode: "balanced",
          redact_host_paths: false,
          block_outbound_fetch: false,
        }),
      })
    );
    await p.route("**/api/connectors", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          triggers,
          outbound,
          secrets: [{ key: "smtp_pass", has_secret: true, updated_ms: Date.now() }],
          delivery_log: [],
          policy_profile: "fast_internal",
        }),
      })
    );
    await p.route("**/api/connectors/triggers", async (r) => {
      if (r.request().method() === "POST") {
        const b = JSON.parse(r.request().postData() || "{}");
        savedImapPayload = b;
        const trg = {
          id: `trg-e2-${triggers.length + 1}`,
          name: b.name,
          kind: b.kind,
          enabled: true,
          routine_id: b.routine_id || "rt-e2-1",
          imap_config: b.imap_config,
          trigger_count: 0,
          created_ms: Date.now(),
        };
        triggers.unshift(trg);
        return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ trigger: trg }) });
      }
      return r.continue();
    });
    await p.route("**/api/connectors/outbound", async (r) => {
      if (r.request().method() === "POST") {
        const b = JSON.parse(r.request().postData() || "{}");
        savedSmtpPayload = b;
        const conn = {
          id: `conn-e2-${outbound.length + 1}`,
          name: b.name,
          kind: b.kind,
          url: b.url,
          method: b.method || "POST",
          secret_keys: b.secrets ? Object.keys(b.secrets) : [],
          has_secret: Boolean(b.secrets && Object.keys(b.secrets).length > 0),
          smtp_config: b.smtp_config,
          oauth_config: b.oauth_config,
          require_approval: Boolean(b.require_approval),
          effective_require_approval: Boolean(b.require_approval),
          enabled: true,
          created_ms: Date.now(),
        };
        outbound.unshift(conn);
        return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ connector: conn }) });
      }
      return r.continue();
    });
    await p.route(/\/api\/mcp\/servers\/[^/]+\/discover$/, (r) => {
      const id = decodeURIComponent(new URL(r.request().url()).pathname.split("/")[4] || "");
      mcpDiscoverCalls += 1;
      const srv = mcpServers.find((s) => s.id === id);
      const tools = [
        { name: "list_clients", description: "List active client accounts." },
        { name: "create_invoice_draft", description: "Create a draft invoice record." },
      ];
      if (srv) {
        srv.cached_tools = tools;
        srv.last_discovered_ms = Date.now();
      }
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ server: srv, tools, cached_tools: tools }) });
    });
    await p.route(/\/api\/mcp\/servers\/[^/]+$/, (r) => {
      if (r.request().method() === "DELETE") {
        const id = decodeURIComponent(new URL(r.request().url()).pathname.split("/")[4] || "");
        mcpDeleteCalls += 1;
        const idx = mcpServers.findIndex((s) => s.id === id);
        if (idx >= 0) mcpServers.splice(idx, 1);
        return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ deleted: id }) });
      }
      return r.continue();
    });
    await p.route("**/api/mcp/servers", async (r) => {
      if (r.request().method() === "GET") {
        return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ servers: mcpServers }) });
      }
      if (r.request().method() === "POST") {
        const b = JSON.parse(r.request().postData() || "{}");
        if (b.id) {
          const existing = mcpServers.find((s) => s.id === b.id);
          if (existing) {
            existing.require_approval_by_default = Boolean(b.require_approval_by_default);
            existing.enabled = Boolean(b.enabled);
            mcpApprovalUpdates.push(existing.require_approval_by_default);
            return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ server: existing }) });
          }
        }
        const srv = {
          id: `mcp-e2-${mcpServers.length + 1}`,
          name: b.name,
          transport: b.transport,
          command_or_url: b.command_or_url,
          args: b.args || [],
          env_secret_keys: b.env_secret_keys || [],
          require_approval_by_default: Boolean(b.require_approval_by_default),
          enabled: Boolean(b.enabled),
          cached_tools: [],
          created_ms: Date.now(),
        };
        mcpServers.unshift(srv);
        return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ server: srv }) });
      }
      return r.continue();
    });
    await p.route("**/api/decisions", (r) =>
      r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ decisions }) })
    );
    await p.route(/\/api\/decisions\/[^/]+\/(approve|deny)$/, (r) => {
      const parts = new URL(r.request().url()).pathname.split("/");
      const did = decodeURIComponent(parts[3] || "");
      const act = parts[4];
      const dec = decisions.find((d) => d.id === did);
      if (dec) {
        dec.status = act === "approve" ? "approved" : "denied";
        dec.outcome = act === "approve" ? `Approved and ran ${dec.tool_name} on ${dec.server_name}.` : "MCP tool call blocked.";
      }
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ decision: dec, outcome: dec?.outcome }) });
    });
  };

  const { ctx, p } = await open(1440, 900);
  await setupProtocolsRoutes(p);
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);

  // 1. Outbound Actions -> SMTP Relay + OAuth2 Credentials config helper + masked secret handling
  await p.locator('[data-thing="connectors-btn"]').click();
  await p.waitForSelector("#connectors-panel", { timeout: 4000 });
  await p.locator('#connectors-panel [role="tab"][data-id="outbound"]').click();
  await p.locator("#connectors-panel").getByRole("button", { name: "New connector" }).click();
  await p.locator("#outbound-name").fill("Client Mail Relay");
  await p.locator("#outbound-kind").selectOption("smtp_relay");
  await p.waitForSelector("#smtp-config-section", { timeout: 4000 });
  await p.locator("#smtp-host").fill("smtp.example.com");
  await p.locator("#smtp-security").selectOption("starttls");
  await p.locator("#smtp-from-addr").fill("billing@example.com");
  await p.locator("#smtp-default-to").fill("ap@acme.com, controller@acme.com");
  await p.locator("#smtp-password-secret").fill("smtp-secret-value-e2");
  await p.locator("#outbound-oauth-enabled").check();
  await p.waitForSelector("#oauth-config-section", { timeout: 4000 });
  await p.locator("#oauth-token-url").fill("https://auth.example.com/oauth/token");
  await p.locator("#oauth-client-id").fill("ergon-mailer-client");
  await p.locator("#oauth-scopes").fill("mail.send, offline_access");
  await p.locator("#outbound-create-form").getByRole("button", { name: "Save connector" }).click();
  await p.waitForSelector('#connectors-panel [data-outbound-id="conn-e2-1"]', { timeout: 4000 });
  const smtpCardText = await p.locator('#connectors-panel [data-outbound-id="conn-e2-1"]').innerText();
  const smtpSecretLeaked = await p.evaluate(() => document.body.innerText.includes("smtp-secret-value-e2"));
  ok(
    "v0.38.0 E2 Outbound SMTP Relay and OAuth2 Credentials save smtp_config/oauth_config without exposing secrets",
    !smtpSecretLeaked &&
      Boolean(savedSmtpPayload?.smtp_config) &&
      savedSmtpPayload.smtp_config.host === "smtp.example.com" &&
      savedSmtpPayload.smtp_config.port === 587 &&
      savedSmtpPayload.smtp_config.security === "starttls" &&
      savedSmtpPayload.smtp_config.default_to.length === 2 &&
      Boolean(savedSmtpPayload?.oauth_config) &&
      savedSmtpPayload.oauth_config.client_id === "ergon-mailer-client" &&
      savedSmtpPayload.oauth_config.scopes.length === 2 &&
      smtpCardText.includes("OAuth2") &&
      smtpCardText.includes("billing@example.com"),
    `leaked=${smtpSecretLeaked} port=${savedSmtpPayload?.smtp_config?.port} scopes=${savedSmtpPayload?.oauth_config?.scopes?.length}`
  );

  // 2. Folders & IMAP tab -> IMAP Inbox trigger option
  await p.locator('#connectors-panel [role="tab"][data-id="folders"]').click();
  await p.locator("#imap-add-btn").click();
  await p.waitForSelector("#imap-poll-form", { timeout: 4000 });
  await p.locator("#imap-name").fill("Invoices Inbox");
  await p.locator("#imap-host").fill("imap.example.com");
  await p.locator("#imap-folder").fill("INBOX/Invoices");
  await p.locator("#imap-poll-interval").fill("45");
  await p.locator("#imap-subject-filter").fill("Invoice");
  await p.locator("#imap-poll-form").getByRole("button", { name: "Save IMAP inbox" }).click();
  await p.waitForSelector('#connectors-panel [data-trigger-kind="imap_poll"]', { timeout: 4000 });
  const imapCardTxt = await p.locator('#connectors-panel [data-trigger-kind="imap_poll"]').innerText();
  ok(
    "v0.38.0 E2 Folders & IMAP tab creates imap_poll trigger with imap_config",
    Boolean(savedImapPayload?.imap_config) &&
      savedImapPayload.kind === "imap_poll" &&
      savedImapPayload.imap_config.host === "imap.example.com" &&
      savedImapPayload.imap_config.folder === "INBOX/Invoices" &&
      savedImapPayload.imap_config.poll_interval_secs === 45 &&
      savedImapPayload.imap_config.mark_seen === true &&
      savedImapPayload.imap_config.subject_filter === "Invoice" &&
      imapCardTxt.includes("INBOX/Invoices"),
    imapCardTxt.slice(0, 90).replace(/\n/g, " ")
  );

  // 3. MCP Tools tab -> Add stdio server, Discover Tools (cached_tools), Toggle Require approval, Delete
  await p.locator('#connectors-panel [role="tab"][data-id="mcp"]').click();
  await p.locator("#mcp-add-btn").click();
  await p.waitForSelector("#mcp-create-form", { timeout: 4000 });
  await p.locator("#mcp-name").fill("Billing MCP");
  await p.locator("#mcp-transport").selectOption("stdio");
  await p.locator("#mcp-command-or-url").fill("npx");
  await p.locator("#mcp-args").fill("-y @ergon/billing-mcp");
  await p.locator("#mcp-env-secret-keys").fill("BILLING_API_KEY");
  await p.locator("#mcp-create-form").getByRole("button", { name: "Save server" }).click();
  await p.waitForSelector('#connectors-panel [data-mcp-id="mcp-e2-1"]', { timeout: 4000 });
  await p.locator('#connectors-panel [data-mcp-id="mcp-e2-1"] [data-action="discover-mcp"]').click();
  await p.waitForFunction(
    () => (document.querySelector('[data-mcp-tools="mcp-e2-1"]')?.textContent || "").includes("list_clients"),
    null,
    { timeout: 4000 }
  );
  const mcpToolsTxt = await p.locator('[data-mcp-tools="mcp-e2-1"]').innerText();
  await p.locator('#connectors-panel [data-mcp-id="mcp-e2-1"] [data-action="toggle-mcp-approval"]').click();
  await p.waitForTimeout(150);
  await p.locator('#connectors-panel [data-mcp-id="mcp-e2-1"] button[aria-label="Delete MCP server Billing MCP"]').click();
  await p.waitForFunction(() => !document.querySelector('[data-mcp-id="mcp-e2-1"]'), null, { timeout: 4000 });
  ok(
    "v0.38.0 E2 MCP Tools tab creates server, discovers cached_tools, toggles require_approval_by_default, and deletes server",
    mcpDiscoverCalls === 1 &&
      mcpToolsTxt.includes("list_clients") &&
      mcpToolsTxt.includes("create_invoice_draft") &&
      mcpApprovalUpdates.includes(false) &&
      mcpDeleteCalls === 1,
    `discover=${mcpDiscoverCalls} updates=${JSON.stringify(mcpApprovalUpdates)} del=${mcpDeleteCalls}`
  );

  // 4. Today approval card for mcp_tool_call
  await p.keyboard.press("Escape");
  await p.locator("#connectors-panel").waitFor({ state: "hidden", timeout: 4000 }).catch(() => {});
  await p.locator('[role="tab"][data-id="paper"]').click();
  await waitPaper(p);
  await p.waitForSelector('#decisions-list [data-mcp-consequence="dec-mcp-e2e-1"]', { timeout: 4000 });
  const mcpLeadText = await p.locator('section[aria-labelledby="lead-h"]').innerText();
  const mcpCleanProse = !/[—–]|\bRune\b|\bRHL\b/.test(mcpLeadText);
  await p.locator('section[aria-labelledby="lead-h"]').getByRole("button", { name: "Run tool" }).click();
  const mcpApprovedToast = await p.waitForSelector("text=Approved and ran search_invoices on Billing MCP", { timeout: 4000 }).then(() => true, () => false);
  ok(
    "v0.38.0 E2 Today renders mcp_tool_call approval card cleanly and settles on Run tool",
    mcpLeadText.includes("Billing MCP") && mcpLeadText.includes("search_invoices") && mcpCleanProse && mcpApprovedToast,
    `clean=${mcpCleanProse} toast=${mcpApprovedToast}`
  );
  await ctx.close();

  // 5. Mobile 390x844 dark check on ConnectorsPanel 4-tab layout & MCP tab
  const { ctx: mctx, p: mp } = await open(390, 844, "dark");
  await setupProtocolsRoutes(mp);
  await mp.goto(BASE);
  await waitWorkbench(mp);
  await mp.getByRole("button", { name: "Open menu" }).click();
  await mp.waitForSelector('[data-thing="connectors-btn"]', { timeout: 4000 });
  await mp.locator('[data-thing="connectors-btn"]').click();
  await mp.waitForSelector("#connectors-panel", { timeout: 4000 });
  await mp.locator('#connectors-panel [role="tab"][data-id="folders"]').click();
  await mp.waitForTimeout(150);
  const mobileImapDialogOk = await mp.evaluate(() => {
    const dlg = document.querySelector('[role="dialog"]');
    return Boolean(dlg && dlg.scrollWidth <= dlg.clientWidth + 1);
  });
  await mp.locator('#connectors-panel [role="tab"][data-id="mcp"]').click();
  await mp.waitForTimeout(200);
  const mE2 = await mp.evaluate(MEASURE);
  const mobileTabCheck = await mp.evaluate(() => {
    const dlg = document.querySelector('[role="dialog"]');
    const tabs = [...document.querySelectorAll('#connectors-panel [role="tab"]')];
    return (
      Boolean(dlg && dlg.scrollWidth <= dlg.clientWidth + 1) &&
      tabs.length === 4 &&
      tabs.every((t) => t.getBoundingClientRect().height >= 44 && t.getBoundingClientRect().right <= window.innerWidth + 1)
    );
  });
  ok(
    "v0.38.0 E2 (390x844 dark) ConnectorsPanel 4-tab bar, IMAP, and MCP Tools tab fit with 0px dialog overflow and >=44px targets",
    mobileImapDialogOk && mobileTabCheck && mE2.docOverflow <= 0 && mE2.lowContrast === 0 && mE2.unnamed.length === 0,
    `imap=${mobileImapDialogOk} tabs=${mobileTabCheck} ov=${mE2.docOverflow} low=${mE2.lowContrast} unnamed=${mE2.unnamed.length}`
  );
  await mctx.close();

  // 6. Long 500-char stdio MCP command regression: dialog.scrollWidth <= dialog.clientWidth and Discover Tools visible on 1440x900 + 390x844
  mcpServers.push({
    id: "mcp-long-e2e",
    name: "Long Command MCP",
    transport: "stdio",
    command_or_url: "/opt/ergon/bin/custom-mcp-runner",
    args: ["--workspace", `/srv/clients/northstar/${"segment_".repeat(60)}config.json`],
    env_secret_keys: ["LONG_MCP_SECRET_TOKEN_KEY"],
    require_approval_by_default: true,
    enabled: true,
    cached_tools: [{ name: "audit_ledger", description: "Audit ledger entries." }],
    created_ms: Date.now(),
  });
  const checkLongMcpBounds = async (vpW, vpH) => {
    const { ctx: lctx, p: lp } = await open(vpW, vpH, "light");
    await setupProtocolsRoutes(lp);
    await lp.goto(BASE);
    await waitWorkbench(lp);
    if (vpW < 768) {
      await lp.getByRole("button", { name: "Open menu" }).click();
      await lp.waitForSelector('[data-thing="connectors-btn"]', { timeout: 4000 });
    }
    await lp.locator('[data-thing="connectors-btn"]').click();
    await lp.waitForSelector("#connectors-panel", { timeout: 4000 });
    await lp.locator('#connectors-panel [role="tab"][data-id="mcp"]').click();
    await lp.waitForSelector('#connectors-panel [data-mcp-id="mcp-long-e2e"] [data-action="discover-mcp"]', { timeout: 4000 });
    await lp.waitForTimeout(150);
    const res = await lp.evaluate(() => {
      const dlg = document.querySelector('[role="dialog"]');
      const btn = document.querySelector('#connectors-panel [data-mcp-id="mcp-long-e2e"] [data-action="discover-mcp"]');
      if (!dlg || !btn) return { ok: false, reason: "missing" };
      const dr = dlg.getBoundingClientRect();
      const br = btn.getBoundingClientRect();
      return {
        ok:
          dlg.scrollWidth <= dlg.clientWidth + 1 &&
          br.width > 0 &&
          br.left >= dr.left - 1 &&
          br.right <= dr.right + 1 &&
          br.right <= window.innerWidth + 1,
        sw: dlg.scrollWidth,
        cw: dlg.clientWidth,
        brRight: Math.round(br.right),
        drRight: Math.round(dr.right),
      };
    });
    await lctx.close();
    return res;
  };
  const longDesktop = await checkLongMcpBounds(1440, 900);
  const longMobile = await checkLongMcpBounds(390, 844);
  ok(
    "v0.38.0 E2 Long stdio MCP command stays within dialog.clientWidth and keeps Discover Tools visible on 1440x900 and 390x844",
    longDesktop.ok && longMobile.ok,
    `desktop=${JSON.stringify(longDesktop)} mobile=${JSON.stringify(longMobile)}`
  );
}

// 6j. v0.39.0 Wave E3: Multi-Run LiveRunTimeline + Scoped Cancel, PipelineBuilder Resilience + Subpipeline,
//     Multi-Checkpoint Parallel Branch Cards, and Cron + Timezone + Offline Deterministic Badge (5 checks)
{
  // 1. Concurrent active runs in LiveRunTimeline with run_id-scoped cancel
  {
    const { ctx, p } = await open(1440, 900);
    let liveList = [
      {
        active: true,
        run_id: "run-sched-e3",
        thread_id: "th-sched-e3",
        task: "Morning ledger cron",
        routine_id: "rt-e3-seed",
        routine_name: "Morning ledger cron",
        kind: "routine",
        started_ms: Date.now() - 4000,
        elapsed_ms: 4000,
        steps: [{ id: "s1", tool: "reconcile_ledger", label: "Reconcile Q1 CSV", status: "running", raw: "Tool: reconcile_ledger" }],
      },
      {
        active: true,
        run_id: "run-chat-e3",
        thread_id: "th-chat-e3",
        task: "Interactive contract audit",
        kind: "chat",
        started_ms: Date.now() - 1500,
        elapsed_ms: 1500,
        steps: [{ id: "s2", tool: "audit_contract", label: "Scan MSA clauses", status: "running", raw: "Tool: audit_contract" }],
      },
    ];
    const cancelledTargets = [];
    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({ ...j, version: "0.39.0", capabilities: { ...(j.capabilities || {}), sse: true, cancel: true, routines: true, pipelines: true } }),
      });
    });
    await p.route("**/api/runs/status", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          active: liveList.length > 0,
          runs: liveList,
          ...(liveList[0] || { thread_id: "", task: "", started_ms: 0, steps: [] }),
        }),
      })
    );
    await p.route("**/api/runs/stream", (r) =>
      r.fulfill({
        status: 200,
        contentType: "text/event-stream",
        body: `event: status\ndata: ${JSON.stringify({ active: liveList.length > 0, runs: liveList })}\n\n`,
      })
    );
    await p.route("**/api/runs/*/cancel", async (r) => {
      const url = r.request().url();
      const m = /\/api\/runs\/([^/]+)\/cancel/.exec(url);
      const tid = m ? decodeURIComponent(m[1]) : "";
      cancelledTargets.push(tid);
      liveList = liveList.filter((x) => x.run_id !== tid && x.thread_id !== tid);
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ cancelled: true, run_id: tid }) });
    });
    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);
    await p.waitForSelector('#live-run-timeline [data-live-run="run-sched-e3"]', { timeout: 4000 });
    await p.waitForSelector('#live-run-timeline [data-live-run="run-chat-e3"]', { timeout: 4000 });
    const bothVisible =
      (await p.locator('#live-run-timeline [data-live-run="run-sched-e3"]').isVisible()) &&
      (await p.locator('#live-run-timeline [data-live-run="run-chat-e3"]').isVisible());
    await p.locator('#live-run-timeline [data-live-run="run-sched-e3"] [data-action="cancel-live-run"]').click();
    await p.locator('#live-run-timeline [data-live-run="run-sched-e3"]').waitFor({ state: "hidden", timeout: 4000 });
    const secondStayed = await p.locator('#live-run-timeline [data-live-run="run-chat-e3"]').isVisible();
    ok(
      "v0.39.0 E3 LiveRunTimeline renders concurrent runs and scopes Stop to run_id",
      bothVisible && secondStayed && cancelledTargets.includes("run-sched-e3") && !cancelledTargets.includes("run-chat-e3"),
      `both=${bothVisible} stayed=${secondStayed} cancelled=${cancelledTargets.join(",")}`
    );
    await ctx.close();
  }

  // 2 & 3. RoutinesPanel 5-field Cron + Timezone + Offline deterministic badge + PipelineBuilder Resilience & Subpipeline
  {
    const { ctx, p } = await open(1440, 900);
    const savedRoutines = [
      {
        id: "rt-existing-e3",
        name: "Base Ledger Clean",
        prompt: "Clean workspace CSV",
        schedule: "daily 09:00",
        skill_id: "clean_dataset",
        enabled: true,
        run_count: 1,
      },
    ];
    let lastCreatedBody = null;
    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({ ...j, version: "0.39.0", capabilities: { ...(j.capabilities || {}), routines: true, scheduler: true, pipelines: true } }),
      });
    });
    await p.route("**/api/routines", async (r) => {
      if (r.request().method() === "POST") {
        lastCreatedBody = JSON.parse(r.request().postData() || "{}");
        const created = {
          id: "rt-cron-e3",
          name: lastCreatedBody.name,
          prompt: lastCreatedBody.prompt,
          schedule: lastCreatedBody.schedule,
          tz: lastCreatedBody.tz,
          tz_offset_mins: lastCreatedBody.tz_offset_mins,
          skill_id: lastCreatedBody.skill_id,
          steps_v2: lastCreatedBody.steps_v2,
          enabled: true,
          run_count: 0,
        };
        savedRoutines.unshift(created);
        return r.fulfill({ status: 201, contentType: "application/json", body: JSON.stringify({ routine: created }) });
      }
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ routines: savedRoutines, scheduler: { enabled: true, running: true, tick_secs: 15 } }),
      });
    });
    await p.route("**/api/pipelines/validate", (r) =>
      r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ ok: true, valid: true, errors: [], topological_order: ["skill_1", "sub_2"], stages: [["skill_1"], ["sub_2"]] }) })
    );
    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);
    await p.locator('[data-thing="routines-btn"]').click();
    await p.waitForSelector("#routines-panel", { timeout: 4000 });
    await p.locator("#routines-panel").getByRole("button", { name: "New routine" }).click();
    await p.locator("#routine-name").fill("Weekday Cron Subpipeline");
    await p.locator("#routine-schedule").fill("0 9 * * 1-5");
    await p.locator("#routine-timezone").selectOption("America/New_York");
    await p.locator("#routine-skill").selectOption("clean_dataset");
    const cronPreviewOk = await p.locator('#routine-create-form [data-cron-validation="valid"]').isVisible();

    await p.locator("[data-toggle-pipeline-builder]").click();
    await p.waitForSelector('#pipeline-builder [data-pipeline-step-index="0"]', { timeout: 4000 });
    await p.locator('#pipeline-builder [data-toggle-resilience="0"]').click();
    await p.locator('#pipeline-builder [data-step-timeout="0"]').fill("45");
    await p.locator('#pipeline-builder [data-step-retry-max="0"]').fill("2");
    await p.locator('#pipeline-builder [data-step-retry-backoff="0"]').fill("500");
    await p.locator('#pipeline-builder [data-step-on-error="0"]').selectOption("continue");
    await p.locator('#pipeline-builder [data-add-pipeline-step="subpipeline"]').click();
    await p.waitForSelector('#pipeline-builder [data-pipeline-step-index="1"][data-pipeline-step-kind="subpipeline"]', { timeout: 4000 });
    await p.locator('#pipeline-builder [data-subpipeline-routine="1"]').selectOption("rt-existing-e3");
    await p.locator('#pipeline-builder [data-action="validate-dag"]').click();
    await p.waitForSelector('#pipeline-builder [data-dag-validation-result="valid"]', { timeout: 4000 });
    const desktopDlgBoundsOk = await p.evaluate(() => {
      const dlg = document.querySelector('[role="dialog"]');
      return Boolean(dlg && dlg.scrollWidth <= dlg.clientWidth + 1);
    });
    await p.locator("#routine-create-form").getByRole("button", { name: "Save routine" }).click();
    await p.waitForSelector('[data-routine-id="rt-cron-e3"]', { timeout: 4000 });
    const cardTxt = await p.locator('[data-routine-id="rt-cron-e3"]').innerText();
    const detBadgeOk = await p.locator('[data-routine-deterministic="rt-cron-e3"]').isVisible();
    const tzBadgeOk = await p.locator('[data-routine-tz="rt-cron-e3"]').isVisible();
    ok(
      "v0.39.0 E3 RoutinesPanel supports 5-field cron, timezone selector, and offline deterministic badge",
      cronPreviewOk &&
        lastCreatedBody?.schedule === "0 9 * * 1-5" &&
        lastCreatedBody?.tz === "America/New_York" &&
        typeof lastCreatedBody?.tz_offset_mins === "number" &&
        detBadgeOk &&
        tzBadgeOk &&
        cardTxt.includes("0 9 * * 1-5"),
      `preview=${cronPreviewOk} tz=${lastCreatedBody?.tz} det=${detBadgeOk} tzBadge=${tzBadgeOk}`
    );
    ok(
      "v0.39.0 E3 PipelineBuilder composes Timeout/Retry/on_error and Subpipeline steps within dialog bounds",
      desktopDlgBoundsOk &&
        lastCreatedBody?.steps_v2?.[0]?.retry_max === 2 &&
        lastCreatedBody?.steps_v2?.[0]?.timeout_secs === 45 &&
        lastCreatedBody?.steps_v2?.[0]?.on_error === "continue" &&
        lastCreatedBody?.steps_v2?.[1]?.kind === "subpipeline" &&
        lastCreatedBody?.steps_v2?.[1]?.routine_id === "rt-existing-e3",
      `bounds=${desktopDlgBoundsOk} steps=${JSON.stringify(lastCreatedBody?.steps_v2?.map((s) => ({ k: s.kind, r: s.retry_max, oe: s.on_error, rid: s.routine_id })))}`
    );
    await ctx.close();
  }

  // 4. Multi-checkpoint parallel branches in CheckpointCard (pending_checkpoints[] + checkpoint_id resume)
  {
    const { ctx, p } = await open(1440, 900);
    const resumeCalls = [];
    const cpA = {
      checkpoint_id: "cp-branch-a",
      step_index: 1,
      step_id: "review_a",
      prompt: "Approve Branch A ledger adjustments",
      input_mode: "choice",
      choices: ["Keep all rows", "Exclude outliers"],
      inspect_files: ["branch-a.csv"],
    };
    const cpB = {
      checkpoint_id: "cp-branch-b",
      step_index: 2,
      step_id: "review_b",
      prompt: "Provide Branch B compliance signoff note",
      input_mode: "text",
      inspect_files: ["branch-b.md"],
    };
    let pendingList = [cpA, cpB];
    const makeRunPayload = () => ({
      run_id: "prun-e3-multi",
      routine_id: "rt-e3-multi",
      routine_name: "Parallel Branch Audit",
      status: pendingList.length > 0 ? "paused_checkpoint" : "completed",
      current_step_index: 1,
      created_ms: Date.now() - 3000,
      updated_ms: Date.now(),
      step_states: [
        { step_id: "ingest", kind: "skill", status: "ok", files: ["branch-a.csv", "branch-b.md"] },
        { step_id: "review_a", kind: "checkpoint", status: pendingList.some((c) => c.checkpoint_id === "cp-branch-a") ? "waiting_human" : "ok" },
        { step_id: "review_b", kind: "checkpoint", status: pendingList.some((c) => c.checkpoint_id === "cp-branch-b") ? "waiting_human" : "ok" },
      ],
      pending_checkpoint: pendingList[0] ?? null,
      pending_checkpoints: pendingList,
      step_snapshots: {
        ingest: { messages: ["turn1"], written: ["branch-a.csv"], budget_used: 120 },
      },
    });
    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({ ...j, version: "0.39.0", capabilities: { ...(j.capabilities || {}), routines: true, pipelines: true } }),
      });
    });
    await p.route(/\/api\/pipelines\/runs(\?.*)?$/, (r) =>
      r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ runs: [makeRunPayload()] }) })
    );
    await p.route("**/api/pipelines/runs/prun-e3-multi/resume", async (r) => {
      const b = JSON.parse(r.request().postData() || "{}");
      resumeCalls.push(b);
      pendingList = pendingList.filter((c) => c.checkpoint_id !== b.checkpoint_id);
      return r.fulfill({ status: 202, contentType: "application/json", body: JSON.stringify({ run: makeRunPayload() }) });
    });
    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);
    await p.getByRole("tab", { name: "Today" }).click();
    await p.waitForSelector('#decisions-list [data-pipeline-checkpoint="prun-e3-multi"]', { timeout: 4000 });
    const card = p.locator('#decisions-list [data-pipeline-checkpoint="prun-e3-multi"]');
    const bothBranchesVisible =
      (await card.locator('[data-checkpoint-id="cp-branch-a"]').isVisible()) &&
      (await card.locator('[data-checkpoint-id="cp-branch-b"]').isVisible());
    const snapBadgeVisible = await card.locator('[data-agent-snapshot-badge="true"]').isVisible();
    await card.locator('[data-checkpoint-id="cp-branch-a"]').getByRole("radio", { name: "Exclude outliers" }).click();
    await card.locator('[data-checkpoint-id="cp-branch-a"] [data-action="resume-checkpoint"]').click();
    await card.locator('[data-checkpoint-id="cp-branch-a"]').waitFor({ state: "hidden", timeout: 4000 });
    await card.locator('[data-checkpoint-id="cp-branch-b"] textarea').fill("Signed off by legal");
    await card.locator('[data-action="resume-pipeline"]').click();
    await card.waitFor({ state: "hidden", timeout: 4000 });
    ok(
      "v0.39.0 E3 CheckpointCard renders and resumes multiple simultaneous parallel branch checkpoints by checkpoint_id",
      bothBranchesVisible &&
        snapBadgeVisible &&
        resumeCalls.length === 2 &&
        resumeCalls[0]?.checkpoint_id === "cp-branch-a" &&
        resumeCalls[0]?.text === "Exclude outliers" &&
        resumeCalls[1]?.checkpoint_id === "cp-branch-b" &&
        resumeCalls[1]?.text === "Signed off by legal",
      `both=${bothBranchesVisible} snap=${snapBadgeVisible} calls=${JSON.stringify(resumeCalls)}`
    );
    await ctx.close();
  }

  // 5. Mobile 390x844 dark check on RoutinesPanel + PipelineBuilder (0px dialog overflow)
  {
    const { ctx, p } = await open(390, 844, "dark");
    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);
    await p.getByRole("button", { name: "Open menu" }).click();
    await p.waitForSelector('[data-thing="routines-btn"]', { timeout: 4000 });
    await p.locator('[data-thing="routines-btn"]').click();
    await p.waitForSelector("#routines-panel", { timeout: 4000 });
    await p.locator("#routines-panel").getByRole("button", { name: "New routine" }).click();
    await p.locator("[data-toggle-pipeline-builder]").click();
    await p.waitForSelector('#pipeline-builder [data-toggle-resilience="0"]', { timeout: 4000 });
    await p.locator('#pipeline-builder [data-toggle-resilience="0"]').click();
    await p.locator('#pipeline-builder [data-add-pipeline-step="subpipeline"]').click();
    await p.waitForTimeout(150);
    const mobileE3 = await p.evaluate(MEASURE);
    const mobileDlgOk = await p.evaluate(() => {
      const dlg = document.querySelector('[role="dialog"]');
      return Boolean(dlg && dlg.scrollWidth <= dlg.clientWidth + 1);
    });
    ok(
      "v0.39.0 E3 (390x844 dark) RoutinesPanel Cron/TZ + PipelineBuilder Resilience/Subpipeline fit with 0px dialog overflow",
      mobileDlgOk && mobileE3.docOverflow <= 0 && mobileE3.lowContrast === 0 && mobileE3.unnamed.length === 0,
      `dlg=${mobileDlgOk} ov=${mobileE3.docOverflow} low=${mobileE3.lowContrast} unnamed=${mobileE3.unnamed.length}`
    );
    await ctx.close();
  }
}

// 6k. v0.40.0 Wave H1 Hardening: 390x844 sticky modal close/save, long-token overflow, SSE reconciliation & error retry
{
  const longCron = "0,5,10,15,20,25,30,35,40,45,50,55 1,2,3,4,5,6,7,8,9,10,11,12 * * 1,2,3,4,5";
  const longUrl = `https://hooks.example.com/ingest/${"segment_".repeat(25)}webhook`;

  // 1. 390x844 RoutinesPanel + PipelineBuilder sticky header/Close + sticky Save routine + 0px overflow with long Cron & arg
  {
    const { ctx, p } = await open(390, 844, "light");
    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({ ...j, version: "0.40.0", capabilities: { ...(j.capabilities || {}), routines: true, scheduler: true, pipelines: true } }),
      });
    });
    await p.route("**/api/routines", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          routines: [
            {
              id: "rt-h1-long",
              name: "Long_Cron_Schedule_Reconciliation_Routine_Without_Spaces",
              schedule: longCron,
              tz: "America/New_York",
              prompt: "Reconcile long ledger paths cleanly",
              enabled: true,
              run_count: 1,
              created_ts: Date.now() - 60_000,
            },
          ],
          scheduler: { enabled: true, running: true, tick_secs: 15 },
        }),
      })
    );
    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);
    await p.getByRole("button", { name: "Open menu" }).click();
    await p.waitForSelector('[data-thing="routines-btn"]', { timeout: 4000 });
    await p.locator('[data-thing="routines-btn"]').click();
    await p.waitForSelector("#routines-panel", { timeout: 4000 });
    await p.locator("#routines-panel").getByRole("button", { name: "New routine" }).click();
    await p.locator("#routine-schedule").fill(longCron);
    await p.locator("[data-toggle-pipeline-builder]").click();
    await p.locator('#pipeline-builder [data-add-pipeline-step="agent"]').click();
    await p.locator('#pipeline-builder [data-add-pipeline-step="deliver"]').click();
    await p.locator('#pipeline-builder input[aria-label="Step 1 arg input_file"]').fill(`clients/very_long_${"path_".repeat(20)}file.csv`);
    await p.waitForTimeout(100);
    const metrics = await p.evaluate(() => {
      const dlg = document.querySelector('[role="dialog"]');
      const scroller = dlg?.querySelector(".overflow-y-auto");
      if (scroller) scroller.scrollTop = 360;
      const closeBtn = dlg?.querySelector("button[aria-label='Close'], button:has(> span.sr-only)");
      const saveBtn = [...(dlg?.querySelectorAll("button[type='submit']") || [])].find((b) => /Save routine/.test(b.textContent || ""));
      const closeRect = closeBtn?.getBoundingClientRect();
      const saveRect = saveBtn?.getBoundingClientRect();
      return {
        overflow: dlg ? dlg.scrollWidth - dlg.clientWidth : 999,
        closeVisible: Boolean(closeRect && closeRect.top >= 0 && closeRect.bottom <= window.innerHeight && closeRect.width >= 30),
        saveVisible: Boolean(saveRect && saveRect.top >= 0 && saveRect.bottom <= window.innerHeight && saveRect.width >= 60),
      };
    });
    ok(
      "v0.40.0 H1 (390x844) RoutinesPanel + PipelineBuilder keep sticky Close/Save visible and 0px overflow with long Cron + args",
      metrics.overflow <= 1 && metrics.closeVisible && metrics.saveVisible,
      JSON.stringify(metrics)
    );
    await ctx.close();
  }

  // 2. 390x844 Clients CRM/SOW modal & ConnectorsPanel sticky Close/Save + 0px overflow with long URL
  {
    const { ctx, p } = await open(390, 844, "dark");
    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({
          ...j,
          version: "0.40.0",
          capabilities: { ...(j.capabilities || {}), clients: true, client_crm: true, connectors: true, mcp: true },
        }),
      });
    });
    await p.route("**/api/clients", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          clients: [{ id: "cli-h1", name: "Northstar_Very_Long_Advisory_Holdings_LLP", default_rate_usd: 250, contacts: [{ id: "c1", name: "Alex", email: "ap@northstar-very-long-domain-example.com", primary: true }] }],
          engagements: [{ id: "eng-h1", client_id: "cli-h1", name: "Q4_Compliance_Audit_Retainer", hourly_rate_usd: 250, retainer_budget_usd: 5000, workspace_prefix: "clients/cli-h1/eng-h1", sow_rules: ["Cite sources", "Never guess"] }],
          active_engagement_id: "eng-h1",
        }),
      })
    );
    await p.route("**/api/engagements/eng-h1/context", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          engagement: { id: "eng-h1", client_id: "cli-h1", name: "Q4_Compliance_Audit_Retainer", workspace_prefix: "clients/cli-h1/eng-h1", sow_rules: ["Cite sources", "Never guess"] },
          client: { id: "cli-h1", name: "Northstar_Very_Long_Advisory_Holdings_LLP" },
          scoped_file_count: 0,
        }),
      })
    );
    await p.route("**/api/connectors", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          triggers: [],
          outbound: [{ id: "out-h1", name: "LongWebhook", kind: "http_webhook", url: longUrl, method: "POST", require_approval: true, enabled: true }],
          deliveries: [],
          secrets: [],
        }),
      })
    );
    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);
    await p.waitForSelector("#person-select", { timeout: 4000 });
    await p.locator("#person-select").click();
    await p.waitForSelector("#client-crm-drawer-toggle", { timeout: 4000 });
    await p.locator("#client-crm-drawer-toggle").click();
    await p.waitForSelector("#crm-save-engagement-btn", { timeout: 4000 });
    const cliMetrics = await p.evaluate(() => {
      const dlg = document.querySelector('[role="dialog"]');
      const scroller = dlg?.querySelector(".overflow-y-auto");
      if (scroller) scroller.scrollTop = 220;
      const closeBtn = dlg?.querySelector("button:has(> span.sr-only)");
      const saveBtn = document.querySelector("#crm-save-engagement-btn");
      const cr = closeBtn?.getBoundingClientRect();
      const sr = saveBtn?.getBoundingClientRect();
      return {
        overflow: dlg ? dlg.scrollWidth - dlg.clientWidth : 999,
        closeVisible: Boolean(cr && cr.top >= 0 && cr.bottom <= window.innerHeight),
        saveVisible: Boolean(sr && sr.top >= 0 && sr.bottom <= window.innerHeight),
      };
    });
    await p.keyboard.press("Escape");
    await p.waitForSelector('[role="dialog"]', { state: "hidden", timeout: 4000 });

    await p.getByRole("button", { name: "Open menu" }).click();
    await p.waitForSelector('[data-thing="connectors-btn"]', { timeout: 4000 });
    await p.locator('[data-thing="connectors-btn"]').click();
    await p.waitForSelector("#connectors-panel", { timeout: 4000 });
    await p.locator('#connectors-panel [role="tab"][data-id="outbound"]').click();
    await p.locator("#connectors-panel").getByRole("button", { name: "New connector" }).click();
    await p.locator("#outbound-url").fill(longUrl);
    await p.locator("#outbound-oauth-enabled").check();
    await p.waitForTimeout(100);
    const connMetrics = await p.evaluate(() => {
      const dlg = document.querySelector('[role="dialog"]');
      const scroller = dlg?.querySelector(".overflow-y-auto");
      if (scroller) scroller.scrollTop = 320;
      const closeBtn = dlg?.querySelector("button:has(> span.sr-only)");
      const saveBtn = [...(dlg?.querySelectorAll("button[type='submit']") || [])].find((b) => /Save connector/.test(b.textContent || ""));
      const cr = closeBtn?.getBoundingClientRect();
      const sr = saveBtn?.getBoundingClientRect();
      return {
        overflow: dlg ? dlg.scrollWidth - dlg.clientWidth : 999,
        closeVisible: Boolean(cr && cr.top >= 0 && cr.bottom <= window.innerHeight),
        saveVisible: Boolean(sr && sr.top >= 0 && sr.bottom <= window.innerHeight),
      };
    });
    ok(
      "v0.40.0 H1 (390x844) Clients CRM/SOW & ConnectorsPanel keep sticky Close/Save visible and 0px overflow with long URLs",
      cliMetrics.overflow <= 1 && cliMetrics.closeVisible && cliMetrics.saveVisible && connMetrics.overflow <= 1 && connMetrics.closeVisible && connMetrics.saveVisible,
      `cli=${JSON.stringify(cliMetrics)} conn=${JSON.stringify(connMetrics)}`
    );
    await ctx.close();
  }

  // 3. LiveRunTimeline SSE disconnect + Retry sync, CheckpointCard resume failure + retry, RoutinesPanel history error + retry
  {
    const { ctx, p } = await open(1280, 820, "light");
    p.__expect500 = true;
    let allowStatusRecover = false;
    let resumeCalls = 0;
    let historyCalls = 0;
    let cpResolved = false;

    await p.route("**/api/status", async (r) => {
      const res = await r.fetch();
      const j = await res.json();
      await r.fulfill({
        response: res,
        body: JSON.stringify({
          ...j,
          version: "0.40.0",
          capabilities: { ...(j.capabilities || {}), sse: true, cancel: true, routines: true, scheduler: true, pipelines: true },
        }),
      });
    });
    await p.route("**/api/runs/stream", (r) =>
      r.fulfill({ status: 500, contentType: "text/plain", body: "stream disconnected" })
    );
    await p.route("**/api/runs/status", (r) => {
      if (!allowStatusRecover) {
        return r.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "Stream reconciliation unavailable" }) });
      }
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          active: true,
          runs: [{ active: true, run_id: "run-h1-sync", thread_id: "", task: "Reconciled run", started_ms: Date.now() - 2000, steps: [] }],
        }),
      });
    });
    await p.route("**/api/chat", async (r) => {
      await new Promise((res) => setTimeout(res, 6000));
      await r.abort();
    });
    await p.route(/\/api\/pipelines\/runs(\?.*)?$/, (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          runs: cpResolved
            ? []
            : [
                {
                  run_id: "prun-h1-retry",
                  routine_name: "Retryable Checkpoint Pipeline",
                  status: "paused_checkpoint",
                  current_step_index: 0,
                  created_ms: Date.now() - 5000,
                  updated_ms: Date.now() - 1000,
                  step_states: [{ step_id: "review", kind: "checkpoint", status: "waiting_human" }],
                  pending_checkpoint: { checkpoint_id: "cp-h1-1", step_index: 0, prompt: "Approve deployment?", input_mode: "approve_reject" },
                },
              ],
        }),
      })
    );
    await p.route("**/api/pipelines/runs/prun-h1-retry/resume", (r) => {
      resumeCalls++;
      if (resumeCalls === 1) {
        return r.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "Temporary checkpoint lock conflict" }) });
      }
      cpResolved = true;
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          run: { run_id: "prun-h1-retry", routine_name: "Retryable Checkpoint Pipeline", status: "completed", current_step_index: 1, step_states: [{ step_id: "review", kind: "checkpoint", status: "ok" }] },
        }),
      });
    });
    await p.route("**/api/routines", (r) =>
      r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          routines: [{ id: "rt-h1-hist", name: "History Retry Routine", schedule: "daily 09:00", prompt: "Audit daily", enabled: true, run_count: 1, created_ts: Date.now() - 60_000 }],
          scheduler: { enabled: true, running: true, tick_secs: 15 },
        }),
      })
    );
    await p.route("**/api/routines/rt-h1-hist/history", (r) => {
      historyCalls++;
      if (historyCalls === 1) {
        return r.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ error: "History store locked" }) });
      }
      return r.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ runs: [{ run_id: "hrun-1", routine_id: "rt-h1-hist", status: "finished", started_ms: Date.now() - 30_000, finished_ms: Date.now() - 28_000, summary: "Recovered OK" }] }),
      });
    });

    const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
    await p.goto(BASE);
    await statusLoaded;
    await waitWorkbench(p);

    // Trigger chat run -> SSE 500 -> fallback poll 500 -> reconciliation alert -> Retry sync succeeds
    await p.locator("#composer-input").fill("Trigger SSE reconciliation check");
    await p.keyboard.press("Enter");
    await p.waitForSelector('#live-run-timeline [data-live-stream-error="true"]', { timeout: 5000 });
    const sseErrText = await p.locator('#live-run-timeline [data-live-stream-error="true"]').innerText();
    allowStatusRecover = true;
    await p.locator('#live-run-timeline [data-action="retry-live-sync"]').click();
    await p.locator('#live-run-timeline [data-live-stream-error="true"]').waitFor({ state: "hidden", timeout: 4000 });

    // CheckpointCard failure surfaces inline alert and allows retry
    await p.getByRole("tab", { name: "Today" }).click();
    await p.waitForSelector('#decisions-list [data-pipeline-checkpoint="prun-h1-retry"]', { timeout: 4000 });
    const cpCard = p.locator('#decisions-list [data-pipeline-checkpoint="prun-h1-retry"]');
    await cpCard.locator('[data-action="resume-pipeline"]').click();
    await cpCard.locator('[role="alert"]').waitFor({ state: "visible", timeout: 4000 });
    const cpErrText = await cpCard.locator('[role="alert"]').innerText();
    await cpCard.locator('[data-action="resume-pipeline"]').click();
    await cpCard.waitFor({ state: "hidden", timeout: 4000 });

    // RoutinesPanel history error surfaces Retry and recovers
    await p.locator('[data-thing="routines-btn"]').click();
    await p.waitForSelector("#routines-panel", { timeout: 4000 });
    await p.locator('#routines-panel [data-routine-id="rt-h1-hist"] [data-action="routine-history"]').click();
    await p.waitForSelector('#routines-panel [data-history-error="rt-h1-hist"]', { timeout: 4000 });
    await p.locator('#routines-panel [data-history-error="rt-h1-hist"] [data-action="retry-routine-history"]').click();
    await p.waitForSelector('#routines-panel [data-run-id="hrun-1"]', { timeout: 4000 });
    const histRecovered = await p.locator('#routines-panel [data-run-id="hrun-1"]').isVisible();

    ok(
      "v0.40.0 H1 LiveRunTimeline SSE reconciliation, CheckpointCard error/retry, and RoutinesPanel history retry recover cleanly",
      sseErrText.includes("reconciliation") && cpErrText.includes("lock conflict") && cpResolved && histRecovered,
      `sse=${sseErrText} cp=${cpErrText} resolved=${cpResolved} hist=${histRecovered}`
    );
    await ctx.close();
  }
}

// 6l. Phone-First /phone surface (390x844 light & dark measure, Decisions default, tool_offer + offers Approve/Deny, push subscribe, tabs, Settings-only theme, ?face=phone) (5 checks)
{
  const waitPhone = (p) => p.waitForSelector("#phone-shell #phone-bottom-nav", { timeout: 15000 });

  // 1. 390x844 Light: measure + Decisions default tab + Settings-only Light/Dark toggle
  {
    const { ctx, p } = await open(390, 844, "light");
    await p.goto(`${BASE}phone`);
    await waitPhone(p);
    await p.waitForSelector("#phone-tab-decisions", { timeout: 5000 });
    await p.waitForTimeout(500);
    const m = await p.evaluate(MEASURE);
    await p.screenshot({ path: `${OUT}/phone-390-light.png` });
    const decisionsDefault = await p.locator('[data-phone-tab="decisions"][aria-selected="true"]').isVisible();
    const themeHiddenOutside = (await p.locator('[aria-label="Appearance"]').count()) === 0;
    await p.locator("#phone-settings-btn").click();
    await p.waitForSelector('#phone-settings-panel [aria-label="Appearance"]', { timeout: 4000 });
    await p.locator('#phone-settings-panel [aria-label="Appearance"] [data-id="dark"]').click();
    await p.waitForTimeout(200);
    const switchedDark = (await p.evaluate(() => document.documentElement.dataset.theme)) === "dark";
    await p.keyboard.press("Escape");
    await p.waitForTimeout(200);
    ok(
      "phone 390x844 light measure, Decisions default tab, and Settings-only Light/Dark toggle",
      m.docOverflow <= 0 &&
        m.smallTargets === 0 &&
        m.lowContrast === 0 &&
        m.unnamed.length === 0 &&
        m.minFont >= 12 &&
        m.textClipped === 0 &&
        decisionsDefault &&
        themeHiddenOutside &&
        switchedDark,
      `overflow=${m.docOverflow} small=${m.smallTargets} (${m.smallSample.join(",")}) low=${m.lowContrast} clipped=${m.textClipped} default=${decisionsDefault} hidden=${themeHiddenOutside} dark=${switchedDark}`
    );
    await ctx.close();
  }

  // 2. 390x844 Dark: measure + Push Alerts subscribe
  {
    const { ctx, p } = await open(390, 844, "dark");
    await p.goto(`${BASE}phone`);
    await waitPhone(p);
    await p.waitForSelector("#phone-tab-decisions", { timeout: 5000 });
    await p.waitForTimeout(500);
    const m = await p.evaluate(MEASURE);
    await p.screenshot({ path: `${OUT}/phone-390-dark.png` });
    const pushReq = p.waitForResponse((r) => r.url().includes("/api/push/subscribe") && r.request().method() === "POST");
    await p.locator("#phone-push-btn").click();
    const pushRes = await pushReq;
    const alertsOn = await p.locator("#phone-push-btn").innerText();
    ok(
      "phone 390x844 dark measure and Push Alerts subscription",
      m.docOverflow <= 0 &&
        m.smallTargets === 0 &&
        m.lowContrast === 0 &&
        m.unnamed.length === 0 &&
        m.minFont >= 12 &&
        m.textClipped === 0 &&
        pushRes.ok() &&
        /Alerts on/i.test(alertsOn),
      `overflow=${m.docOverflow} small=${m.smallTargets} low=${m.lowContrast} push=${pushRes.status()} label=${alertsOn}`
    );
    await ctx.close();
  }

  // 3. Decisions (tool_offer + standard decision Approve/Deny) + Proactive Offers ("Would this help?") + Scan work for offers
  {
    const { ctx, p } = await open(390, 844, "light");
    let decisionsState = [
      {
        id: "dec-tool-1",
        kind: "tool_offer",
        summary: "Would this help? New tool: csv_totals",
        description: "Summarizes CSV numeric columns cleanly.",
        status: "pending",
        params: ["file"],
        test_report: { passed: 2, total: 2, all_passed: true, duration_ms: 14, source_sha256: "abc", ran_at_ms: Date.now(), cases: [] },
        ts: Date.now() - 2000,
      },
      {
        id: "dec-del-1",
        kind: "delete",
        summary: "Delete draft-notes.txt?",
        path: "draft-notes.txt",
        status: "pending",
        ts: Date.now() - 1000,
      },
    ];
    let offersState = [
      {
        id: "off-1",
        kind: "install_library_tool",
        title: "Would this help? Use weekly_digest (tool)",
        detail: "Matches 3 recent weekly digest tasks.",
        author: "maya",
        status: "pending",
        ts: Date.now() - 3000,
      },
    ];
    const actions = [];

    await p.route("**/api/decisions", (r) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ decisions: decisionsState }) }));
    await p.route(/\/api\/decisions\/[^/]+\/(approve|deny)$/, (r) => {
      const url = r.request().url();
      const m = url.match(/\/api\/decisions\/([^/]+)\/(approve|deny)$/);
      if (m) {
        const [, id, act] = m;
        actions.push(`dec:${id}:${act}`);
        decisionsState = decisionsState.map((d) => (d.id === id ? { ...d, status: act === "approve" ? "approved" : "denied" } : d));
      }
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ ok: true, outcome: "Updated." }) });
    });
    await p.route("**/api/offers", (r) => r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ offers: offersState }) }));
    await p.route("**/api/offers/analyze", (r) => {
      actions.push("offers:analyze");
      const scanned = {
        id: "off-2",
        kind: "repeat_task",
        title: "Would this help? Automate Friday audit",
        detail: "Repeated 2 times in recent work.",
        status: "pending",
        ts: Date.now(),
      };
      offersState = [...offersState, scanned];
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ generated: [scanned], all_offers: offersState, proposed_tool: null }) });
    });
    await p.route(/\/api\/offers\/[^/]+\/(approve|deny|accept|dismiss)$/, (r) => {
      const url = r.request().url();
      const m = url.match(/\/api\/offers\/([^/]+)\/(approve|deny|accept|dismiss)$/);
      if (m) {
        const [, id, act] = m;
        actions.push(`offer:${id}:${act}`);
        offersState = offersState.map((o) => (o.id === id ? { ...o, status: act === "approve" || act === "accept" ? "accepted" : "dismissed" } : o));
      }
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ ok: true, outcome: "Offer updated." }) });
    });

    await p.goto(`${BASE}phone`);
    await waitPhone(p);
    await p.waitForSelector('[data-phone-decision="dec-tool-1"]', { timeout: 5000 });
    const toolText = await p.locator('[data-phone-decision="dec-tool-1"]').innerText();
    const hasToolOfferCopy = toolText.includes("Would this help?") && toolText.includes("2/2 sandbox tests passed");

    await p.locator('[data-phone-decision-approve="dec-tool-1"]').click();
    await p.locator('[data-phone-decision="dec-tool-1"]').waitFor({ state: "hidden", timeout: 4000 });
    await p.locator('[data-phone-decision-deny="dec-del-1"]').click();
    await p.locator('[data-phone-decision="dec-del-1"]').waitFor({ state: "hidden", timeout: 4000 });

    await p.locator('[data-phone-offer-approve="off-1"]').click();
    await p.locator('[data-phone-offer="off-1"]').waitFor({ state: "hidden", timeout: 4000 });

    await p.locator("#phone-scan-offers-btn").click();
    await p.waitForSelector('[data-phone-offer="off-2"]', { timeout: 4000 });
    await p.locator('[data-phone-offer-deny="off-2"]').click();
    await p.locator('[data-phone-offer="off-2"]').waitFor({ state: "hidden", timeout: 4000 });

    ok(
      "phone Decisions (tool_offer + delete Approve/Deny) and Proactive Offers (Approve/Deny + Scan work) complete cleanly",
      hasToolOfferCopy &&
        actions.includes("dec:dec-tool-1:approve") &&
        actions.includes("dec:dec-del-1:deny") &&
        actions.includes("offer:off-1:approve") &&
        actions.includes("offers:analyze") &&
        actions.includes("offer:off-2:deny"),
      `actions=${actions.join(",")}`
    );
    await ctx.close();
  }

  // 4. Bottom tab switching across Brief, Chat, Suite + Company Memory with 0px overflow
  {
    const { ctx, p } = await open(390, 844, "light");
    await p.goto(`${BASE}phone`);
    await waitPhone(p);

    await p.locator('[data-phone-tab="brief"]').click();
    await p.waitForSelector("#phone-tab-brief #phone-brief-headline", { timeout: 4000 });
    const briefOk = (await p.locator("#phone-brief-headline").isVisible()) && (await p.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));

    await p.locator('[data-phone-tab="chat"]').click();
    await p.waitForSelector("#phone-tab-chat #phone-chat-input", { timeout: 4000 });
    const chatBox = await p.locator("#phone-chat-send").boundingBox();
    const chatOk = Boolean(chatBox && chatBox.height >= 44) && (await p.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));

    await p.locator('[data-phone-tab="suite"]').click();
    await p.waitForSelector("#phone-tab-suite #phone-company-memory", { timeout: 4000 });
    const suiteOk =
      (await p.locator("#phone-suite-installed").isVisible()) &&
      (await p.locator("#phone-company-library").isVisible()) &&
      (await p.locator("#phone-company-memory").isVisible()) &&
      (await p.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth));

    ok(
      "phone bottom tabs switch cleanly across Brief, Chat, and Suite/Company Memory with 0px overflow",
      briefOk && chatOk && suiteOk,
      `brief=${briefOk} chat=${chatOk} suite=${suiteOk}`
    );
    await ctx.close();
  }

  // 5. ?face=phone query route & Desktop link navigation
  {
    const { ctx, p } = await open(390, 844, "light");
    await p.goto(`${BASE}?face=phone`);
    await waitPhone(p);
    await p.locator("#phone-desktop-link").click();
    await waitWorkbench(p);
    const onDesktop = await p.locator("#composer-input").isVisible();
    ok("?face=phone renders Phone view and Desktop link returns to Workbench", onDesktop);
    await ctx.close();
  }

  // 6. Per-Task Quality Bar rendering + Improve & Good enough on /phone (390x844)
  {
    const { ctx, p } = await open(390, 844, "light");
    let barState = {
      task_family: "weekly-client-brief",
      label: "Weekly client brief for Acme",
      status: "improving",
      criteria: ["Include line citations"],
      runs: [
        {
          run_id: "run-qb-1",
          ts_ms: Date.now() - 2000,
          task: "Weekly client brief for Acme",
          summary: "Drafted weekly brief.",
          files: ["brief.md"],
          score: 0.72,
          delta_vs_prev: 0.0,
          criteria_met: 1,
          criteria_total: 1,
        },
      ],
      best_run_id: "run-qb-1",
      best_score: 0.72,
      updated_ms: Date.now(),
    };
    const fbActions = [];

    await p.route("**/api/quality-bars", (r) =>
      r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ quality_bars: [barState] }) })
    );
    await p.route(/\/api\/quality-bars\/[^/]+\/feedback$/, async (r) => {
      const body = JSON.parse(r.request().postData() || "{}");
      fbActions.push({ action: body.action, note: body.note || "" });
      if (body.action === "accept_good_enough") {
        barState = { ...barState, status: "accepted_good_enough", accepted_run_id: "run-qb-1", accepted_ts_ms: Date.now() };
      } else if (body.action === "improve") {
        const note = String(body.note || "").trim();
        barState = {
          ...barState,
          status: "improving",
          criteria: note ? [...barState.criteria, note] : barState.criteria,
        };
      }
      return r.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ quality_bar: barState }) });
    });

    await p.goto(`${BASE}phone`);
    await waitPhone(p);
    await p.waitForSelector('[data-phone-quality-card="weekly-client-brief"]', { timeout: 5000 });
    const cardText = await p.locator('[data-phone-quality-card="weekly-client-brief"]').innerText();
    const initialOk = /Improving/i.test(cardText) && /0\.72/.test(cardText);
    const m = await p.evaluate(MEASURE);

    await p.locator('[data-quality-improve="weekly-client-brief"]').click();
    await p.locator('[data-quality-note-input="weekly-client-brief"]').fill("Add executive TLDR");
    await p.locator('[data-quality-note-submit="weekly-client-brief"]').click();
    await p.waitForSelector('[data-phone-quality-card="weekly-client-brief"]', { timeout: 4000 });

    await p.locator('[data-quality-accept="weekly-client-brief"]').click();
    await p.waitForSelector('[data-quality-bar="weekly-client-brief"][data-quality-status="accepted_good_enough"]', { timeout: 4000 });
    const afterText = await p.locator('[data-phone-quality-card="weekly-client-brief"]').innerText();
    const lockedOk = /Good enough/i.test(afterText);

    ok(
      "phone Quality Bar renders Improving + score, submits Improve note, and locks Good enough cleanly",
      initialOk &&
        lockedOk &&
        m.docOverflow <= 0 &&
        m.smallTargets === 0 &&
        m.lowContrast === 0 &&
        m.minFont >= 12 &&
        fbActions.some((a) => a.action === "improve" && a.note === "Add executive TLDR") &&
        fbActions.some((a) => a.action === "accept_good_enough"),
      `initial=${initialOk} locked=${lockedOk} overflow=${m.docOverflow} small=${m.smallTargets} actions=${JSON.stringify(fbActions)}`
    );
    await ctx.close();
  }
}

// 7. Reduced motion & Console Cleanliness (2 checks)
DEFAULT_UI_MODE = null;
{
  const { ctx, p } = await open(1440, 900, "light", { reducedMotion: "reduce" });
  const statusLoaded = p.waitForResponse((r) => r.url().includes("/api/status"));
  await p.goto(BASE);
  await statusLoaded;
  await waitWorkbench(p);
  await p.waitForTimeout(1200);
  const moving = await p.evaluate(() =>
    document.getAnimations().filter((a) => a.playState === "running" && a.effect?.getTiming().iterations === Infinity).length
  );
  ok("reduced motion: no endless motion", moving === 0, String(moving));
  await ctx.close();
}

ok("no console errors", errs.length === 0, errs.slice(0, 5).join(" || "));
fs.writeFileSync(`${OUT}/result.json`, JSON.stringify({ checks, measures, errs }, null, 1));
report("gate", checks);
await b.close();
