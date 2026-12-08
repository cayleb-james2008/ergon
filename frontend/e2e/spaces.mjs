// spaces.mjs: shared spaces, driven through the shipped screens by four people in four separate browsers against the
// shipped binary (a scripted model: fixtures/spaces-model.mjs). Dana shares a folder; Marcus's agent edits it, Dana puts
// that back; Lena can only suggest and Dana accepts; a stale save is held beside the newer version and Dana picks;
// Priya joins by link, then Dana turns her to look-only; Marcus works from a phone. Screenshots: .out/spaces.
import fs from "node:fs";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { report, ROOT } from "./fixture.mjs";
import { company } from "./company.mjs";

const { BASE, stop, errs, checks, step, open, shot, signIn, modelPort, dataDir } = await company("spaces", "spaces-model.mjs");
const PASS = "Space-Proof-Pass-2026!";
const post = async (url, body, cookie) => {
  const r = await fetch(BASE.slice(0, -1) + url, { method: "POST", headers: { "content-type": "application/json", ...(cookie ? { cookie } : {}) }, body: JSON.stringify(body) });
  return { r, cookie: (r.headers.get("set-cookie") || "").split(";")[0], js: await r.json().catch(() => ({})) };
};
const until = async (fn, ms = 20000) => {
  for (const t = Date.now(); Date.now() - t < ms; ) {
    if (await fn()) return true;
    await new Promise((r) => setTimeout(r, 300));
  }
  return false;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let killPc = () => {};
try {
  const admin = await post("/api/auth/setup", { username: "admin", password: PASS, display_name: "Owner", email: "owner@x.example" });
  const ws = {};
  for (const [u, name] of [["dana", "Dana Whitfield"], ["marcus", "Marcus Bell"], ["lena", "Lena Ortiz"], ["priya", "Priya Shah"]]) {
    const { js } = await post("/api/auth/users", { username: u, password: PASS, role: "office", display_name: name, email: `${u}@x.example` }, admin.cookie);
    ws[u] = path.join(dataDir, "people", js.user.person_id, "workspace");
  }
  const plan = path.join(ws.dana, "Quotes", "plan.md");
  fs.mkdirSync(path.dirname(plan), { recursive: true });
  fs.writeFileSync(plan, "load plan v1");
  const text = () => fs.readFileSync(plan, "utf8");
  const room = (p) => p.locator("#space-view");
  const openSpace = async (p, user) => {
    await signIn(p, user, PASS);
    await p.getByRole("button", { name: /Quote 1042/ }).first().click();
    await p.getByRole("heading", { name: "Quote 1042", level: 1 }).waitFor({ timeout: 15000 });
  };
  const say = async (p, words) => {
    await p.getByLabel("Message", { exact: true }).fill(words);
    await p.keyboard.press("Enter");
  };

  const { p: dana } = await open();
  await step("Dana shares her Quotes folder: Marcus can edit, Lena can only suggest", async () => {
    await signIn(dana, "dana", PASS);
    await dana.getByRole("button", { name: "Share a folder" }).first().click();
    await dana.getByRole("heading", { name: "Share a folder", level: 1 }).waitFor({ timeout: 15000 });
    await dana.getByLabel("Name", { exact: true }).fill("Quote 1042");
    await dana.getByLabel("Folder in your workspace").fill("Quotes");
    await dana.getByLabel("What Marcus Bell can do").selectOption({ label: "Edit" });
    await dana.getByLabel("What Lena Ortiz can do").selectOption({ label: "Suggest" });
    await shot(dana, "01-share-a-folder");
    await dana.getByRole("button", { name: "Share", exact: true }).click();
    await room(dana).getByRole("heading", { name: "Quote 1042", level: 1 }).waitFor({ timeout: 15000 });
    return { pass: /Shared by you/.test(await room(dana).innerText()) };
  });

  const { p: marcus } = await open();
  await step("Marcus finds it in his sidebar; his own agent changes Dana's real file, and the change carries his name", async () => {
    await openSpace(marcus, "marcus");
    await say(marcus, "ASK:edit add the delivery line");
    const landed = await until(() => text() === "load plan v2 by marcus");
    const t0 = Date.now();
    await dana.getByText(/Marcus Bell changed plan\.md/).first().waitFor({ timeout: 20000 });
    const instant = Date.now() - t0;
    await marcus.getByText(/You changed plan\.md/).first().waitFor({ timeout: 20000 });
    // The file itself is on Dana's screen, live, with the new words marked, beside the chat.
    const canvas = dana.getByTestId("space-canvas");
    // Google Docs style: the new words are underlined, the old ones struck through, in place.
    await canvas.locator("ins").filter({ hasText: /marcus/ }).waitFor({ timeout: 15000 });
    const shown = (await canvas.getByRole("heading", { name: "plan.md" }).count()) + (await canvas.locator("del").filter({ hasText: "v1" }).count());
    await shot(dana, "02-dana-sees-marcus-change");
    return { pass: landed && instant < 4000 && shown > 0, detail: `${text()}; Dana's screen took ${instant} ms (no timer waited for); the canvas shows plan.md` };
  });

  const idle = (canvas) => canvas.getByTitle(/agent is (reading|writing|editing|working)/).waitFor({ state: "detached", timeout: 30000 });
  await step("Dana watches Marcus's agent work: a small avatar sits on the file it is on, no status text, then a new file opens clean", async () => {
    await say(marcus, "ASK:slow write the site notes");
    const canvas = dana.getByTestId("space-canvas");
    await canvas.getByTitle(/Marcus Bell's agent is (reading|working|writing)/).first().waitFor({ timeout: 20000 });
    const words = await canvas.innerText();
    await shot(dana, "02b-dana-watches-agent-work");
    await canvas.getByRole("heading", { name: "notes.md" }).waitFor({ timeout: 30000 });
    await canvas.getByText("site visit Tuesday").waitFor({ timeout: 15000 });
    const caption = await canvas.getByText(/Added by Marcus Bell/).count();
    const marks = await canvas.locator("[data-change]").count();
    await shot(dana, "02c-dana-sees-the-new-file");
    await idle(canvas);
    return { pass: !/Right now|Asked:/.test(words) && caption > 0 && marks === 0, detail: `no status text on the canvas; notes.md opened on its own, drawn clean with "Added by Marcus Bell" (marks: ${marks})` };
  });

  await step("a quick edit far down a long file is marked, brought into view, and named, even after the agent moves on", async () => {
    fs.writeFileSync(path.join(ws.dana, "Quotes", "long.md"), Array.from({ length: 160 }, (_, i) => `line ${i + 1}`).join("\n"));
    await say(marcus, "ASK:long edit the long file");
    const canvas = dana.getByTestId("space-canvas");
    await canvas.getByRole("heading", { name: "long.md" }).waitFor({ timeout: 30000 });
    const line = canvas.locator("[data-change]").first();
    await line.waitFor({ timeout: 15000 });
    await dana.waitForTimeout(700);
    const inView = await line.evaluate((el) => { const o = el.closest("[aria-label='File contents']").getBoundingClientRect(), r = el.getBoundingClientRect(); return r.top >= o.top && r.bottom <= o.bottom; });
    const words = await line.innerText();
    const named = await canvas.getByText(/Changed by Marcus Bell/).count();
    await shot(dana, "02e-long-file-marked");
    await idle(canvas);
    return { pass: inView && /line 120 EDITED by marcus/.test(words) && named > 0, detail: `marked line in view: ${inView}; "${words.replace(/\s+/g, " ")}"; named: ${named}` };
  });

  await step("a document with headings and a table shows as a page, the changed price marked inside the table, Show as lines one click away", async () => {
    fs.writeFileSync(path.join(ws.dana, "Quotes", "summary.md"), "# Quote summary\n\nHarbor Dental, panels and cables.\n\n| Item | Amount |\n|---|---|\n| Workstation panels | $900.00 |\n| Cable kit | $340.00 |\n\n## Delivery\n\nDelivery in two weeks.\n");
    await say(marcus, "ASK:doc raise the panel price");
    const canvas = dana.getByTestId("space-canvas");
    await canvas.getByRole("heading", { name: "summary.md" }).waitFor({ timeout: 30000 });
    await canvas.getByRole("heading", { name: "Quote summary" }).waitFor({ timeout: 15000 });
    await canvas.locator("td ins").filter({ hasText: "95" }).waitFor({ timeout: 15000 });
    const struck = await canvas.locator("td del").count();
    const pipes = await canvas.getByText("| Workstation panels |").count();
    await shot(dana, "02f-formatted-document");
    await canvas.getByRole("button", { name: "View" }).click();
    await canvas.getByRole("menuitemcheckbox", { name: /Show as lines/ }).click();
    await canvas.getByText("| Workstation panels |").first().waitFor({ timeout: 10000 });
    await canvas.getByRole("button", { name: "View" }).click();
    await canvas.getByRole("menuitemcheckbox", { name: /Show as lines/ }).click();
    await canvas.getByRole("heading", { name: "Quote summary" }).waitFor({ timeout: 10000 });
    await canvas.getByRole("button", { name: "Outline" }).click();
    const outline = await canvas.getByRole("menuitem", { name: "Quote summary" }).count();
    await dana.keyboard.press("Escape");
    await idle(canvas);
    return { pass: struck > 0 && pipes === 0 && outline > 0, detail: `the price edit sits inside the table (old struck: ${struck}), no raw pipes until Show as lines, Outline lists the heading (${outline})` };
  });

  await step("different kinds of work are treated as their own kind: a sheet, code, a picture, and a file that cannot be drawn", async () => {
    const q = (f) => path.join(ws.dana, "Quotes", f);
    fs.writeFileSync(q("rates.csv"), "Item,Amount\nWorkstation panels,900\nCable kit,340\n");
    fs.writeFileSync(q("config.json"), '{\n  "site": "Harbor Dental",\n  "docks": 3\n}\n');
    fs.writeFileSync(q("quote-1042.pdf"), "%PDF-1.4\n1 0 obj<<>>endobj\n%%EOF\n");
    const canvas = dana.getByTestId("space-canvas");
    await say(marcus, "ASK:sheet raise the cable kit rate");
    await canvas.getByRole("heading", { name: "rates.csv" }).waitFor({ timeout: 30000 });
    await canvas.getByRole("columnheader", { name: "A" }).waitFor({ timeout: 15000 });
    await canvas.locator("td ins").filter({ hasText: "65" }).waitFor({ timeout: 15000 });
    const sheet = (await canvas.locator("tr[data-change]").count()) === 1;
    await shot(dana, "03a-kind-sheet");
    await idle(canvas);
    await say(marcus, "ASK:code set four docks");
    await canvas.getByRole("heading", { name: "config.json" }).waitFor({ timeout: 30000 });
    await canvas.locator("li[data-change]").first().waitFor({ timeout: 15000 });
    const code = (await canvas.locator("li[data-change]").count()) >= 2; // the old line struck and the new one added
    await shot(dana, "03b-kind-code");
    await idle(canvas);
    await say(marcus, "ASK:picture draw a logo");
    await canvas.getByRole("heading", { name: "logo.svg" }).waitFor({ timeout: 30000 });
    const img = canvas.getByRole("img", { name: "logo.svg" });
    await img.waitFor({ timeout: 15000 });
    await dana.waitForFunction(() => [...document.querySelectorAll("img")].some((i) => i.alt === "logo.svg" && i.naturalWidth > 0), null, { timeout: 15000 });
    await shot(dana, "03c-kind-picture");
    await idle(canvas);
    await dana.getByRole("tab", { name: "Files" }).click();
    await dana.getByRole("button", { name: "quote-1042.pdf" }).first().click();
    await canvas.getByRole("heading", { name: "quote-1042.pdf" }).waitFor({ timeout: 10000 });
    await canvas.getByText(/is not drawn here/).waitFor({ timeout: 10000 });
    const download = await canvas.getByRole("link", { name: "Download" }).count();
    await shot(dana, "03d-kind-other");
    return { pass: sheet && code && download > 0, detail: `sheet: column letters + one marked row (${sheet}); code: old line struck, new added (${code}); picture shown; PDF is a card with Download (${download})` };
  });

  await step("Word and Excel files are drawn as a page and a sheet with their edits marked, and an older picture is shown as it was", async () => {
    const q = (f) => path.join(ws.dana, "Quotes", f);
    // Real zipped files, written the way Word and Excel write them.
    const office = (kind, file, a, b) => spawnSync("python3", ["-c", `
import sys, zipfile
import os
kind, file, a, b = sys.argv[1:5]
tmp = os.path.join(os.path.dirname(file), "." + os.path.basename(file) + ".part") # a hidden file is not shared; it moves in whole, as a real save does
with zipfile.ZipFile(tmp, "w", zipfile.ZIP_DEFLATED) as z:
    if kind == "docx":
        z.writestr("[Content_Types].xml", '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>')
        z.writestr("word/document.xml", '<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Harbor quote</w:t></w:r></w:p><w:p><w:r><w:rPr><w:b/></w:rPr><w:t>' + a + '</w:t></w:r></w:p></w:body></w:document>')
    else:
        z.writestr("[Content_Types].xml", '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>')
        z.writestr("xl/workbook.xml", '<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Rates" sheetId="1" r:id="rId1"/></sheets></workbook>')
        z.writestr("xl/_rels/workbook.xml.rels", '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>')
        z.writestr("xl/worksheets/sheet1.xml", '<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Amount</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Cable kit</t></is></c><c r="B2"><v>' + a + '</v></c></row></sheetData></worksheet>')
os.replace(tmp, file)
`, kind, file, a, b], { encoding: "utf8" });
    const canvas = dana.getByTestId("space-canvas");
    const recorded = async (words) => { await dana.getByRole("tab", { name: "Changes" }).click(); return until(async () => (await dana.getByText(words).count()) > 0, 45000); };
    office("docx", q("quote.docx"), "Panels cost 900.", "");
    office("xlsx", q("prices.xlsx"), "340", "");
    const first = await recorded(/added quote\.docx/) && (await recorded(/added prices\.xlsx/));
    await sleep(1200);
    office("docx", q("quote.docx"), "Panels cost 950.", "");
    office("xlsx", q("prices.xlsx"), "365", "");
    const second = await until(async () => (await dana.getByText(/changed quote\.docx/).count()) > 0 && (await dana.getByText(/changed prices\.xlsx/).count()) > 0, 45000);
    await dana.getByRole("button", { name: "quote.docx" }).first().click();
    await canvas.getByRole("heading", { name: "Harbor quote" }).waitFor({ timeout: 15000 });
    const docChange = await canvas.locator("ins").filter({ hasText: "950" }).count();
    const stray = (await canvas.innerText()).includes("**"); // the bold sentence was edited: no stray asterisks around it
    await shot(dana, "03f-kind-word");
    await dana.getByRole("tab", { name: "Changes" }).click();
    await dana.getByRole("button", { name: "prices.xlsx" }).first().click();
    await canvas.getByRole("columnheader", { name: "A" }).waitFor({ timeout: 15000 });
    await canvas.locator("td ins").filter({ hasText: "65" }).waitFor({ timeout: 15000 });
    const sheetChange = await canvas.locator("td ins").filter({ hasText: "65" }).count();
    await shot(dana, "03g-kind-excel");
    // The logo was drawn once; looking at the change in History shows it, and Before / After shows how it was.
    await dana.getByRole("button", { name: "logo.svg" }).first().click();
    const img = canvas.getByRole("img", { name: "logo.svg" });
    await img.waitFor({ timeout: 10000 });
    const fresh = await canvas.getByRole("group", { name: "Which picture" }).count(); // a picture made new has no before
    await canvas.getByRole("button", { name: "Back to now" }).click();
    await say(marcus, "ASK:repaint the logo green");
    const toggle = canvas.getByRole("group", { name: "Which picture" });
    await toggle.waitFor({ timeout: 30000 });
    await idle(canvas);
    await toggle.getByRole("button", { name: "Before" }).click();
    await dana.waitForFunction(() => [...document.querySelectorAll("img")].some((i) => i.alt === "logo.svg" && /side=before/.test(i.src) && i.naturalWidth > 0), null, { timeout: 15000 });
    await shot(dana, "03h-picture-before");
    // An older change opened from History shows that picture, not today's.
    await dana.getByRole("tab", { name: "Changes" }).click();
    await dana.getByRole("button", { name: "logo.svg", exact: true }).last().click();
    await canvas.getByText(/You are looking at the change/).waitFor({ timeout: 10000 });
    const older = await dana.waitForFunction(() => [...document.querySelectorAll("img")].some((i) => i.alt === "logo.svg" && /change=/.test(i.src) && !/side=before/.test(i.src) && i.naturalWidth > 0), null, { timeout: 15000 }).then(() => true, () => false);
    return { pass: first && second && docChange > 0 && !stray && sheetChange > 0 && fresh === 0 && older, detail: `Word page with its edit marked (${docChange}), Excel sheet with its cell marked (${sheetChange}), a new picture has no Before / After (${fresh}), Before shows the old picture, an old change in History shows that picture (${older})` };
  });

  await step("History opens a file at one of its changes, marked, with a way back and Put back", async () => {
    const canvas = dana.getByTestId("space-canvas");
    await dana.getByRole("tab", { name: "Changes" }).click();
    await dana.getByRole("button", { name: "summary.md" }).first().click();
    await canvas.getByRole("heading", { name: "summary.md" }).waitFor({ timeout: 10000 });
    const banner = await canvas.getByText(/You are looking at the change/).count();
    await canvas.getByRole("button", { name: "Put back summary.md" }).waitFor({ timeout: 10000 });
    await shot(dana, "03e-history-version");
    await canvas.getByRole("button", { name: "Back to now" }).click();
    const gone = (await canvas.getByText(/You are looking at the change/).count()) === 0;
    return { pass: banner > 0 && gone, detail: `the version banner shows (${banner}) and goes with Back to now (${gone})` };
  });

  await step("a file picked in Files or in Changes opens in the canvas", async () => {
    await dana.getByRole("tab", { name: "Files" }).click();
    await dana.getByRole("button", { name: "plan.md" }).first().click();
    const canvas = dana.getByTestId("space-canvas");
    await canvas.getByRole("heading", { name: "plan.md" }).waitFor({ timeout: 10000 });
    await dana.getByRole("tab", { name: "Changes" }).click();
    await dana.getByRole("button", { name: "notes.md" }).first().click();
    await canvas.getByRole("heading", { name: "notes.md" }).waitFor({ timeout: 10000 });
    const follow = canvas.getByRole("button", { name: "Follow the work" });
    const held = (await follow.getAttribute("aria-pressed")) === "false";
    await follow.click();
    const following = (await follow.getAttribute("aria-pressed")) === "true";
    return { pass: held && following, detail: `a file picked in Files or Changes stays open (${held}); Follow the work goes back to the agent's file (${following})` };
  });

  await step("the space screen reads like the rest of the app: nothing under 13 px, two weights, section headings in full ink with an icon, secondary text at 5.5:1", async () => {
    const r = await room(dana).evaluate(() => {
      const lum = (c) => { const [R, G, B] = c.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * R + 0.7152 * G + 0.0722 * B; };
      const rgb = (v) => (v.match(/[\d.]+/g) || []).slice(0, 4).map(Number);
      const bgOf = (e) => { for (; e; e = e.parentElement) { const c = rgb(getComputedStyle(e).backgroundColor); if (c.length === 3 || (c.length === 4 && c[3] > 0.9)) return c.slice(0, 3); } return [255, 255, 255]; };
      const seen = [];
      for (const e of document.querySelectorAll("#space-view *")) {
        const own = [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
        const box = e.getBoundingClientRect();
        if (!own || !box.width || !box.height || e.closest("svg") || e.textContent.trim().length <= 2) continue; // two letters = a person's initials on their tint
        const cs = getComputedStyle(e);
        const fg = rgb(cs.color).slice(0, 3), bg = bgOf(e);
        const [hi, lo] = [lum(fg), lum(bg)].sort((a, b) => b - a);
        seen.push({ t: e.textContent.trim().slice(0, 24), size: parseFloat(cs.fontSize), weight: +cs.fontWeight, mono: /mono/i.test(cs.fontFamily), ratio: (hi + 0.05) / (lo + 0.05) });
      }
      const heads = [...document.querySelectorAll("#space-view h2")].map((h) => ({ t: h.textContent.trim().slice(0, 20), size: parseFloat(getComputedStyle(h).fontSize), weight: +getComputedStyle(h).fontWeight, icon: !!h.querySelector("svg"), ratio: 0 }));
      return { smallest: Math.min(...seen.map((x) => x.size)), weights: [...new Set(seen.map((x) => x.weight))], worst: seen.reduce((a, b) => (b.ratio < a.ratio ? b : a)), mono: seen.filter((x) => x.mono).map((x) => x.t), heads };
    });
    const headsOk = r.heads.length > 0 && r.heads.every((h) => h.size >= 16 && h.weight === 500 && h.icon);
    return { pass: r.smallest >= 13 && r.weights.every((w) => w === 400 || w === 500) && r.worst.ratio >= 5.5 && r.mono.length === 0 && headsOk, detail: `smallest ${r.smallest} px; weights ${r.weights.join("/")}; faintest text ${r.worst.ratio.toFixed(1)}:1 ("${r.worst.t}"); mono: ${r.mono.join(",") || "none"}; headings ${r.heads.map((h) => `${h.t} ${h.size}px/${h.weight}${h.icon ? "" : " NO ICON"}`).join(", ")}` };
  });

  await step("the message box is one line tall until someone types, grows with the words, and the mode is one tap away", async () => {
    await dana.setViewportSize({ width: 1440, height: 900 });
    const box = dana.getByLabel("Message", { exact: true });
    const tall = () => box.evaluate((e) => Math.round(e.parentElement.getBoundingClientRect().height));
    const empty = await tall();
    await box.fill("one\ntwo\nthree\nfour\nfive");
    const grown = await tall();
    await box.fill("");
    const back = await tall();
    await dana.getByRole("button", { name: "What to do with this message" }).click();
    const items = await dana.getByRole("menuitemradio").allInnerTexts();
    await shot(dana, "02c2-mode-menu");
    await dana.keyboard.press("Escape");
    const closed = (await dana.getByRole("menu").count()) === 0;
    return { pass: empty <= 56 && grown > empty + 40 && back === empty && items.length === 3 && closed, detail: `empty ${empty} px, five lines ${grown} px, emptied ${back} px; modes: ${items.map((t) => t.split("\n")[0]).join(" | ")}` };
  });

  await step("the sidebar lists New chat once, and folded to its icons it still reaches Spaces", async () => {
    await dana.setViewportSize({ width: 1440, height: 900 });
    const twice = await dana.getByRole("button", { name: "New chat" }).count();
    await dana.getByRole("button", { name: "Collapse sidebar" }).click();
    const rail = dana.getByRole("button", { name: "Spaces", exact: true });
    await rail.waitFor({ timeout: 5000 });
    const here = (await rail.getAttribute("aria-current")) === "page";
    await dana.waitForTimeout(800); // the sidebar glides shut; the picture is of it at rest
    await shot(dana, "02c3-folded-sidebar");
    await dana.getByRole("button", { name: "Expand sidebar" }).click();
    return { pass: twice === 1 && here, detail: `New chat buttons: ${twice}; Spaces icon in the folded sidebar marks the open space: ${here}` };
  });

  await step("on a 1280 laptop all four panels still fit; on a smaller window the chat sits beside the canvas and the rest is one tap away", async () => {
    await dana.setViewportSize({ width: 1280, height: 800 });
    const canvas = dana.getByTestId("space-canvas");
    await canvas.waitFor({ timeout: 10000 });
    await dana.waitForTimeout(400);
    const four = (await dana.getByRole("tab", { name: "Live" }).count()) === 0;
    const rows = await dana.getByRole("tablist", { name: "Panels" }).getByRole("tab").evaluateAll((els) => new Set(els.map((e) => Math.round(e.getBoundingClientRect().top))).size);
    const room = (await canvas.boundingBox())?.width ?? 0;
    const chat = (await dana.locator('#space-view [aria-label="Chat"]').first().boundingBox())?.width ?? 0;
    await shot(dana, "02d-laptop-1280");
    const fitsAt1280 = await dana.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1);
    await dana.setViewportSize({ width: 1180, height: 800 });
    await dana.getByRole("tab", { name: "Live" }).waitFor({ timeout: 10000 });
    await dana.getByRole("tab", { name: "Live" }).click();
    await canvas.waitFor({ timeout: 10000 });
    const tabs = await dana.getByRole("tab").allInnerTexts();
    await shot(dana, "02d2-narrow-laptop");
    const fits = await dana.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1);
    await dana.setViewportSize({ width: 1440, height: 900 });
    return { pass: four && rows === 1 && room >= 440 && chat >= 280 && fitsAt1280 && fits && tabs.some((t) => /Live/.test(t)) && tabs.some((t) => /Changes/.test(t)), detail: `1280: four panels ${four}, one tab row ${rows === 1}, canvas ${Math.round(room)} px, chat ${Math.round(chat)} px; 1180: ${tabs.join(" | ")}` };
  });

  await step("Dana puts Marcus's change back with one button, and the file is the way it was", async () => {
    await dana.getByRole("button", { name: "Put back plan.md" }).first().click();
    const back = await until(() => text() === "load plan v1");
    await dana.getByText("Put back ·").first().waitFor({ timeout: 10000 });
    return { pass: back, detail: text() };
  });

  const { p: lena } = await open();
  await step("Lena's agent can only suggest: nothing changes until Dana taps once, and only Dana sees the button", async () => {
    await openSpace(lena, "lena");
    await lena.getByRole("button", { name: "What to do with this message" }).click();
    const modes = await lena.getByRole("menu", { name: "What to do with this message" }).innerText();
    await lena.keyboard.press("Escape");
    await say(lena, "ASK:suggest add dock 4");
    await lena.getByText(/Waiting for Dana Whitfield to make this change/).waitFor({ timeout: 30000 });
    await dana.getByRole("button", { name: "Make this change" }).waitFor({ timeout: 20000 });
    const untouched = text() === "load plan v1";
    await shot(dana, "03-suggestion-for-dana");
    await dana.getByRole("button", { name: "Make this change" }).click();
    const made = await until(() => fs.existsSync(path.join(ws.dana, "Quotes", "dock4.md")));
    return { pass: untouched && made && !/Ask agent/.test(modes) && /Suggest/.test(modes), detail: modes.replace(/\s+/g, " ") };
  });

  await step("a save over a newer version is held beside it, side by side, and Dana picks", async () => {
    await fetch(`http://127.0.0.1:${modelPort}/clobber`, { method: "POST", body: JSON.stringify({ path: plan }) });
    await say(marcus, "ASK:stale save my version");
    await dana.getByRole("heading", { name: /Needs a pick/ }).waitFor({ timeout: 40000 });
    const both = await dana.getByText("load plan v3 by dana").first().isVisible() && await dana.getByText("load plan v4 by marcus (stale)").first().isVisible();
    const kept = text() === "load plan v3 by dana";
    await shot(dana, "04-held-version");
    await dana.getByRole("button", { name: "Use the held version" }).click();
    const picked = await until(() => text() === "load plan v4 by marcus (stale)");
    await dana.getByRole("heading", { name: /Needs a pick/ }).waitFor({ state: "detached", timeout: 15000 });
    return { pass: both && kept && picked, detail: `both ${both} kept ${kept} picked ${picked}` };
  });

  const { p: priya } = await open();
  await step("Dana turns on a link; Priya opens it and joins as a suggester", async () => {
    await dana.getByRole("tab", { name: "People" }).click();
    await dana.getByLabel("What the link allows").selectOption({ label: "Suggest" });
    const link = await dana.getByLabel("Link to join").inputValue();
    await signIn(priya, "priya", PASS);
    await priya.getByRole("heading", { name: "Today", level: 1 }).waitFor({ timeout: 15000 }).catch(() => {});
    await priya.goto(link);
    await priya.getByRole("heading", { name: "Quote 1042", level: 1 }).waitFor({ timeout: 20000 });
    const t = await room(priya).innerText();
    const clean = !priya.url().includes("#space=");
    return { pass: /you can suggest/.test(t) && clean, detail: link.slice(0, 60) };
  });
  await step("Dana turns Priya to look-only and her screen follows without a reload", async () => {
    await dana.getByLabel("What Priya Shah can do").selectOption({ label: "Look" });
    await priya.getByText(/You can look at this space/).waitFor({ timeout: 20000 });
    await shot(dana, "05-people-and-link");
    return { pass: (await priya.getByLabel("Message", { exact: true }).count()) === 0 };
  });

  await step("on a phone Marcus reaches the chat, the composer and the tabs, with nothing clipped", async () => {
    const { p: ph } = await open({ phone: true });
    await signIn(ph, "marcus", PASS);
    await ph.getByRole("button", { name: "Open navigation menu" }).click();
    await ph.getByRole("button", { name: /Quote 1042/ }).first().click();
    await ph.getByRole("heading", { name: "Quote 1042", level: 1 }).waitFor({ timeout: 15000 });
    const box = await ph.getByLabel("Message", { exact: true }).boundingBox();
    const fits = await ph.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1);
    await shot(ph, "06-phone-chat");
    await ph.getByRole("tab", { name: "Live" }).click();
    await ph.getByTestId("space-canvas").getByRole("heading", { name: /plan\.md|notes\.md|dock4\.md|long\.md/ }).waitFor({ timeout: 10000 });
    await shot(ph, "06b-phone-live");
    const liveFits = await ph.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1);
    await ph.getByRole("tab", { name: "Changes" }).click();
    await ph.getByText(/Dana Whitfield|You/).first().waitFor({ timeout: 10000 });
    await shot(ph, "07-phone-changes");
    return { pass: Boolean(box) && box.y + box.height <= 844 && fits && liveFits, detail: JSON.stringify(box) };
  });


  // ---- a folder on Dana's own computer (a real node-agent connected to the box over the real tunnel) ----
  const BIN = path.join(process.env.CARGO_TARGET_DIR || path.join(ROOT, "target"), "debug/ergon");
  const RUN = path.dirname(dataDir);
  const home = path.join(RUN, "home");
  const pcFolder = path.join(home, "Jobs", "26142");
  fs.mkdirSync(pcFolder, { recursive: true });
  fs.writeFileSync(path.join(pcFolder, "plan.md"), "load plan v1");
  fs.writeFileSync(path.join(pcFolder, "price-list.md"), "list v1");
  const pcText = (f) => fs.readFileSync(path.join(pcFolder, f), "utf8");
  const danaCookie = (await post("/api/auth/login", { username: "dana", password: PASS })).cookie;
  let agent;
  const startPc = (token) => {
    const args = ["node-agent", "--hub", BASE.slice(0, -1), "--name", "Dana's PC", "--data", path.join(RUN, "pc-node"), ...(token ? ["--token", token] : [])];
    agent = spawn(BIN, args, { cwd: ROOT, detached: true, stdio: ["ignore", fs.openSync(path.join(RUN, "pc.log"), "a"), fs.openSync(path.join(RUN, "pc.log"), "a")], env: { PATH: "/usr/bin:/bin", HOME: home, LANG: "C.UTF-8" } });
  };
  const stopPc = () => { try { process.kill(-agent.pid, "SIGTERM"); } catch {} };
  killPc = stopPc;
  const pcUp = async () => (await fetch(BASE.slice(0, -1) + "/api/spaces/computer", { headers: { cookie: danaCookie } })).ok;
  await step("Dana's computer connects to the box the way it does for real", async () => {
    const t = await post("/api/desktop/pair-token", { label: "Dana's PC" }, danaCookie);
    startPc(t.js.token);
    return { pass: await until(pcUp, 40000), detail: String(t.js.token).slice(0, 8) };
  });
  const card = (p) => p.getByRole("button", { name: /Job 26142/ }).first();
  await step("Dana shares a folder from her own computer by opening folders: Marcus can edit it", async () => {
    await dana.getByRole("button", { name: "Share another folder" }).click();
    await dana.getByRole("heading", { name: "Share a folder", level: 1 }).waitFor({ timeout: 15000 });
    await dana.getByRole("button", { name: "On my computer" }).click();
    // Her whole user folder and the folder above it can be looked through, never shared.
    await dana.getByText("Open folders, then choose the one to share.").waitFor({ timeout: 10000 });
    await dana.getByRole("button", { name: "Up", exact: true }).click();
    await dana.getByText("That folder holds too much to share.").waitFor({ timeout: 10000 });
    if (await dana.getByRole("button", { name: "Use this folder" }).count()) throw new Error("a folder above her own could be chosen");
    await dana.getByRole("button", { name: path.basename(home), exact: true }).click(); // and back down to her own
    await dana.getByRole("button", { name: "Jobs", exact: true }).click();
    await dana.getByRole("button", { name: "26142", exact: true }).click();
    await dana.getByText("No folders inside.").waitFor({ timeout: 10000 }); // the folder has opened
    await dana.getByRole("button", { name: "Share", exact: true }).isDisabled().then((d) => { if (!d) throw new Error("Share was open before a folder was chosen"); });
    await dana.getByRole("button", { name: "Use this folder" }).click();
    await dana.getByText(/Sharing .*26142 on Dana's PC/).waitFor({ timeout: 10000 });
    await dana.getByLabel("Name", { exact: true }).fill("Job 26142");
    await dana.getByLabel("What Marcus Bell can do").selectOption({ label: "Edit" });
    await shot(dana, "08-share-from-my-computer");
    await dana.getByRole("button", { name: "Share", exact: true }).click();
    await room(dana).getByRole("heading", { name: "Job 26142", level: 1 }).waitFor({ timeout: 20000 });
    const badge = await dana.getByTestId("space-computer").innerText();
    await shot(dana, "09-space-kept-on-my-computer");
    return { pass: /Kept on Dana's PC/.test(badge) && /connected/.test(badge) && /price-list\.md/.test(await dana.getByRole("tab", { name: "Files" }).click().then(() => room(dana).innerText())), detail: badge.replace(/\s+/g, " ") };
  });
  await step("Marcus's agent edits it and the change is in the real folder on Dana's computer, in his name", async () => {
    await card(marcus).click();
    await marcus.getByRole("heading", { name: "Job 26142", level: 1 }).waitFor({ timeout: 15000 });
    await say(marcus, "ASK:edit add the delivery line");
    const landed = await until(() => pcText("plan.md") === "load plan v2 by marcus");
    await dana.getByRole("tab", { name: "Changes" }).click().catch(() => {});
    await dana.getByText(/Marcus Bell changed plan\.md/).first().waitFor({ timeout: 20000 });
    return { pass: landed, detail: pcText("plan.md") };
  });
  await step("a file saved on the computer shows up in the space on its own", async () => {
    fs.writeFileSync(path.join(pcFolder, "notes.md"), "Dana wrote this on her computer");
    await marcus.getByRole("tab", { name: "Files" }).click().catch(() => {});
    await marcus.getByText("notes.md").first().waitFor({ timeout: 30000 });
    await dana.getByText(/(You|Dana Whitfield) (added|changed) notes\.md|added notes\.md/).first().waitFor({ timeout: 30000 }).catch(() => {});
    return { pass: true };
  });
  await step("when the computer goes off both screens say so, the agent cannot save, and nothing is half-saved", async () => {
    stopPc();
    await marcus.getByText(/Dana's PC is off or not connected/).waitFor({ timeout: 30000 });
    await dana.getByText(/Dana's PC is off or not connected/).waitFor({ timeout: 30000 });
    const side = await marcus.getByRole("button", { name: /Job 26142/ }).first().innerText();
    await shot(marcus, "10-computer-off");
    await say(marcus, "ASK:offline try anyway");
    await marcus.getByText("Could not save: the computer is off.").first().waitFor({ timeout: 30000 });
    return { pass: pcText("plan.md") === "load plan v2 by marcus" && /off/.test(side), detail: side.replace(/\s+/g, " ") };
  });
  await step("when it is back both screens follow without a reload, and saving works again", async () => {
    startPc();
    await dana.getByText(/Dana's PC is off or not connected/).waitFor({ state: "detached", timeout: 60000 });
    await marcus.getByText(/Dana's PC is off or not connected/).waitFor({ state: "detached", timeout: 30000 });
    await say(marcus, "ASK:again save it now");
    return { pass: await until(() => pcText("plan.md") === "load plan v5 by marcus"), detail: pcText("plan.md") };
  });

  await step("a stale or looked-at screen never shows internal words", async () => {
    const t = await room(dana).innerText();
    return { pass: !/\b(drive|comment role|batch|undone_by|ui_cards)\b/i.test(t), detail: t.match(/\b(drive|comment role|batch|undone_by|ui_cards)\b/i)?.[0] };
  });
  await step("no page errors and no unexpected 4xx/5xx during the whole run", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
  await sleep(100);
} finally {
  killPc();
  await stop();
}
report("spaces", checks);
