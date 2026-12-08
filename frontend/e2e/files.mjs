// files.mjs: the company files library sorts itself. A fresh box, the owner drops in files and an old
// table is already in the database; each lands under a category without anyone choosing, a pick
// by hand sticks, and the same screen works on a phone. Names decide here (the scripted model does
// not file), the real model is proven by tests/filing_real_model.rs. Screenshots: .out/files.
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
import { MEASURE } from "./measure.mjs";
import fs from "node:fs";
import path from "node:path";

const { BASE, stop, errs, checks, step, open, shot, dataDir } = await company("files");
try {
  const { ctx, p } = await open();
  const group = (name) => p.getByTestId("company-files-group").filter({ has: p.getByRole("heading", { name, exact: true }) });
  const inGroup = async (name, text) => (await group(name).count()) === 1 && (await group(name).innerText()).includes(text);
  // The move menu is a small popover list: open it from the row, pick a line.
  const moveTo = async (page, file, to) => {
    await page.getByRole("button", { name: `Move ${file} to another category` }).click();
    await page.locator("[data-radix-popper-content-wrapper] button", { hasText: to }).first().click();
  };

  await step("the owner creates the box and opens the Files part of the Library", async () => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-display", { timeout: 15000 });
    await p.fill("#auth-display", "Dana Whitfield");
    await p.fill("#auth-user", "dana");
    await p.fill("#auth-pass", "Oakline-Owner-2026!");
    await p.getByRole("button", { name: "Create workspace" }).click();
    await p.waitForSelector("#manage-app-view", { timeout: 15000 });
    await p.locator('nav[aria-label="Management operations"] button').filter({ hasText: "Library" }).first().click();
    await p.getByRole("tab", { name: "Files" }).click();
    await p.getByText("No company files yet").waitFor({ timeout: 8000 });
  });

  // An old export already brought into the database (as import_records leaves it), still without a category.
  const imports = path.join(dataDir, "company", "imports");
  fs.mkdirSync(imports, { recursive: true });
  fs.writeFileSync(path.join(imports, "old-invoices.jsonl"), '{"invoice no":"INV-1","customer":"Harbor Dental","total":"4680"}\n');
  fs.writeFileSync(path.join(imports, "old-invoices.json"), JSON.stringify({ source: "old-invoices", columns: ["invoice no", "customer", "total"], rows: 1, imported_ms: Date.now(), imported_by: "dana" }));

  await step("files dropped in land under categories by themselves, with the imported table beside them", async () => {
    const files = ["Lakeside-bleacher-quote.txt", "invoice-0042.txt", "employee-handbook.txt", "scan-0007.txt"];
    await p.getByTestId("company-files-input").setInputFiles(files.map((name) => ({ name, mimeType: "text/plain", buffer: Buffer.from(`${name}\nsample text`) })));
    await p.getByRole("heading", { name: "Quotes & estimates", exact: true }).waitFor({ timeout: 15000 });
    await p.waitForFunction(() => !document.body.innerText.includes("Just added"), null, { timeout: 15000 });
    await shot(p, "01-sorted");
    const heads = await p.getByTestId("company-files-group").getByRole("heading").allInnerTexts();
    const pass =
      (await inGroup("Quotes & estimates", "Lakeside-bleacher-quote.txt")) &&
      (await inGroup("Invoices & payments", "invoice-0042.txt")) &&
      (await inGroup("Invoices & payments", "old-invoices")) &&
      (await inGroup("People & HR", "employee-handbook.txt")) &&
      (await inGroup("Other", "scan-0007.txt"));
    return { pass, detail: heads.join(" | ").replace(/\s+/g, " ") };
  });

  await step("the desktop screen reads cleanly (sizes, contrast, names)", async () => {
    const m = await p.evaluate(MEASURE);
    const fine = m.docOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.textClipped === 0;
    return { pass: fine, detail: `small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} ${m.lowSample.join("|")} unnamed ${m.unnamed.join("|")} clipped ${m.textClipped}` };
  });

  await step("a table is plainly a table, with its rows", async () => {
    const t = await group("Invoices & payments").innerText();
    return /Table in the company database · 1 row/.test(t);
  });

  await step("picking another category moves the file there and it stays", async () => {
    await moveTo(p, "scan-0007.txt", "Contracts & legal");
    await p.getByRole("heading", { name: "Contracts & legal", exact: true }).waitFor({ timeout: 8000 });
    await p.waitForTimeout(1500);
    await p.reload();
    await p.locator('nav[aria-label="Management operations"] button').filter({ hasText: "Library" }).first().click();
    await p.getByRole("tab", { name: "Files" }).click();
    await p.getByRole("heading", { name: "Contracts & legal", exact: true }).waitFor({ timeout: 8000 });
    return { pass: (await inGroup("Contracts & legal", "scan-0007.txt")) && (await group("Other").count()) === 0 };
  });

  await step("'Let Ergon decide' hands a file back to be filed again", async () => {
    await moveTo(p, "scan-0007.txt", "Let Ergon decide");
    await p.getByRole("heading", { name: "Other", exact: true }).waitFor({ timeout: 15000 });
    return { pass: await inGroup("Other", "scan-0007.txt") };
  });

  await step("the move menu shows where a file is now and is reachable by keyboard", async () => {
    await p.waitForTimeout(900); // rows glide to their new places after the last move
    await p.getByRole("button", { name: "Move invoice-0042.txt to another category" }).click();
    const menu = p.locator("[data-radix-popper-content-wrapper]");
    await menu.waitFor();
    const now = await menu.locator("button", { hasText: "Invoices & payments" }).getByLabel("Current category").count();
    const rows = await menu.locator("button").count();
    const small = await menu.locator("button").evaluateAll((bs) => bs.filter((b) => b.getBoundingClientRect().height < 36).length);
    const hidden = await menu.evaluate((m) => m.scrollHeight - m.clientHeight);
    await shot(p, "04-move-menu");
    await p.keyboard.press("Escape");
    await menu.waitFor({ state: "detached" });
    // A row in the middle of a shorter window: the whole list must still show.
    await p.setViewportSize({ width: 1280, height: 640 });
    await p.getByRole("button", { name: "Move invoice-0042.txt to another category" }).evaluate((b) => b.scrollIntoView({ block: "center" }));
    await p.waitForTimeout(700);
    await p.getByRole("button", { name: "Move invoice-0042.txt to another category" }).click();
    await menu.waitFor();
    const hiddenMid = await menu.evaluate((m) => m.scrollHeight - m.clientHeight);
    await shot(p, "04b-move-menu-short-window");
    await p.keyboard.press("Escape");
    await menu.waitFor({ state: "detached" });
    await p.setViewportSize({ width: 1440, height: 900 });
    return { pass: now === 1 && rows === 13 && small === 0 && hidden <= 1 && hiddenMid <= 1, detail: `current mark ${now}, ${rows} lines, ${small} too short, ${hidden}px hidden (${hiddenMid}px in a 640 px window)` };
  });

  await step("a long group shows twelve rows, 'Show all' opens the rest, and no group closes on its own", async () => {
    const names = Array.from({ length: 14 }, (_, i) => `invoice-20${String(i).padStart(2, "0")}.txt`);
    names.push("Lakeside school district bleacher replacement phase 2 quote revision 7 FINAL approved.txt");
    await p.getByTestId("company-files-input").setInputFiles(names.map((name) => ({ name, mimeType: "text/plain", buffer: Buffer.from(`${name}\nsample text`) })));
    await p.getByRole("button", { name: /^Show all/ }).waitFor({ timeout: 15000 });
    await p.waitForFunction(() => !document.body.innerText.includes("Just added"), null, { timeout: 15000 });
    await p.waitForTimeout(4000);
    const rows = () => group("Invoices & payments").locator("li").count();
    const before = await rows();
    const label = await p.getByRole("button", { name: /^Show all/ }).innerText();
    await shot(p, "05-long-group");
    await p.getByRole("button", { name: /^Show all/ }).click();
    const after = await rows();
    const open = await p.getByTestId("company-files-group").evaluateAll((ds) => ds.every((d) => d.open));
    return { pass: before === 12 && after === 16 && open && label.includes("16"), detail: `${before} then ${after} rows, "${label}", all open ${open}` };
  });

  await step("moving a file by keyboard leaves the keyboard on that file's move button", async () => {
    await p.getByRole("button", { name: "Move scan-0007.txt to another category" }).focus();
    await p.keyboard.press("Enter");
    await p.locator("[data-radix-popper-content-wrapper]").waitFor();
    await p.keyboard.press("ArrowDown");
    await p.keyboard.press("Enter");
    await p.waitForFunction(() => !document.body.innerText.includes("Just added"), null, { timeout: 8000 });
    await p.waitForTimeout(600);
    const on = await p.evaluate(() => document.activeElement?.getAttribute("data-move"));
    const stillOther = await group("Other").count();
    await moveTo(p, "scan-0007.txt", "Let Ergon decide");
    await p.getByRole("heading", { name: "Other", exact: true }).waitFor({ timeout: 15000 });
    return { pass: on === "scan-0007.txt" && stillOther === 0, detail: `focus on ${on}, still under Other ${stillOther}` };
  });

  await step("removing a file asks nothing, is undone in one click, and waits in 'Recently removed'", async () => {
    await p.getByTestId("company-files-input").setInputFiles([{ name: "temp-price-list.txt", mimeType: "text/plain", buffer: Buffer.from("prices") }]);
    await group("Products & prices").waitFor({ timeout: 15000 });
    await p.waitForFunction(() => !document.body.innerText.includes("Just added"), null, { timeout: 15000 });
    await p.getByRole("button", { name: "Remove temp-price-list.txt" }).click();
    const asked = (await p.getByRole("alertdialog").count()) + (await p.getByRole("dialog").count());
    await p.getByRole("button", { name: "Undo" }).click();
    await group("Products & prices").waitFor({ timeout: 8000 });
    const undone = await inGroup("Products & prices", "temp-price-list.txt");
    await p.getByRole("button", { name: "Remove temp-price-list.txt" }).click();
    const section = p.getByTestId("company-files-removed");
    await section.waitFor({ timeout: 8000 });
    const closed = !(await section.evaluate((d) => d.open));
    await section.locator("summary").click();
    await p.getByRole("button", { name: "Put back temp-price-list.txt" }).waitFor();
    const m = await p.evaluate(MEASURE);
    await shot(p, "06-recently-removed");
    await p.getByRole("button", { name: "Put back temp-price-list.txt" }).click();
    await group("Products & prices").waitFor({ timeout: 8000 });
    const back = await inGroup("Products & prices", "temp-price-list.txt");
    const gone = await p.getByTestId("company-files-removed").count();
    const fine = m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0;
    return { pass: asked === 0 && undone && closed && back && gone === 0 && fine, detail: `questions ${asked}, undone ${undone}, list starts closed ${closed}, put back ${back}, list gone when empty ${gone === 0}, small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} unnamed ${m.unnamed.join("|")}` };
  });

  await step("removing by keyboard keeps the keyboard in the list", async () => {
    const names = ["tmp-note-a.txt", "tmp-note-b.txt"];
    await p.getByTestId("company-files-input").setInputFiles(names.map((name) => ({ name, mimeType: "text/plain", buffer: Buffer.from("x") })));
    await p.getByRole("button", { name: "Remove tmp-note-b.txt" }).waitFor({ timeout: 15000 });
    await p.waitForFunction(() => !document.body.innerText.includes("Just added"), null, { timeout: 15000 });
    const at = async () => p.evaluate(() => `${document.activeElement?.tagName}:${document.activeElement?.getAttribute("data-remove") ?? document.activeElement?.textContent?.trim().slice(0, 20)}`);
    // Focus must land on the row that slides up into the removed row's place, not the first row of its group.
    const order = await p.evaluate(() => [...document.querySelectorAll("[data-remove]")].map((b) => b.getAttribute("data-remove")));
    const ia = order.indexOf("tmp-note-a.txt");
    const expected = order[ia + 1] ?? order[ia - 1];
    await p.getByRole("button", { name: "Remove tmp-note-a.txt" }).focus();
    await p.keyboard.press("Enter");
    await p.waitForTimeout(900);
    const first = await at();
    await p.keyboard.press("Enter");
    await p.waitForTimeout(900);
    const second = await at();
    await p.getByTestId("company-files-removed").locator("summary").click();
    for (const n of ["tmp-note-a.txt", expected]) await p.getByRole("button", { name: `Put back ${n}` }).click(); // the second Enter removed the row focus moved to
    await p.getByRole("button", { name: "Remove tmp-note-a.txt" }).waitFor({ timeout: 8000 });
    return { pass: first === `BUTTON:${expected}` && !second.startsWith("BODY"), detail: `after removing a focus is on ${first} (wanted ${expected}; list ${order.join(" ")}), after the second removal on ${second}` };
  });

  await step("search narrows across the groups, also by a category's name", async () => {
    const box = p.getByRole("searchbox", { name: "Search the library" });
    await box.fill("invoice");
    await p.waitForFunction(() => document.querySelectorAll('[data-testid="company-files-group"]').length === 1, null, { timeout: 8000 }).catch(() => {});
    await p.getByRole("heading", { name: "Invoices & payments", exact: true }).waitFor({ timeout: 8000 });
    const n = await p.getByTestId("company-files-group").count();
    const falseEmpty = (await p.locator("body").innerText()).includes("Nothing matches");
    await box.fill("People");
    await p.waitForFunction(() => document.querySelectorAll('[data-testid="company-files-group"]').length === 1, null, { timeout: 8000 }).catch(() => {});
    await p.getByRole("heading", { name: "People & HR", exact: true }).waitFor({ timeout: 8000 });
    const byCategory = await inGroup("People & HR", "employee-handbook.txt");
    await box.fill("zzzzqq");
    await p.getByText("Nothing matches").first().waitFor({ timeout: 8000 });
    const boxes = (await p.getByText(/Nothing matches|No file matches/).count());
    const emptyHeading = await p.getByRole("heading", { name: "Company files" }).count();
    await box.fill("");
    return { pass: n === 1 && !falseEmpty && byCategory && boxes === 1 && emptyHeading === 0, detail: `${n} group(s), false empty ${falseEmpty}, by category ${byCategory}, "nothing found" lines ${boxes}, empty headings ${emptyHeading}` };
  });

  await step("a file kept to some roles says so, and its saver reads it as theirs", async () => {
    // How an agent leaves a new file until its person says who sees it: kept to admins, and the saver.
    const sent = await p.evaluate(async () => (await fetch("/api/company/files", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ path: "supplier-sheet.csv", content: btoa("supplier,price\nAcme,4"), encoding: "base64", roles: ["admin"] }) })).status);
    const box = p.getByRole("searchbox", { name: "Search the library" });
    await box.fill("supplier-sheet");
    await p.getByText("You and admin", { exact: true }).waitFor({ timeout: 8000 });
    await box.fill("");
    return { pass: sent === 201, detail: `saved ${sent}` };
  });

  await step("a phone shows the same groups, and the picker is reachable", async () => {
    const { ctx: pc, p: ph } = await open({ phone: true });
    await ph.goto(BASE);
    await ph.waitForSelector("#auth-user", { timeout: 15000 });
    await ph.fill("#auth-user", "dana");
    await ph.fill("#auth-pass", "Oakline-Owner-2026!");
    await ph.getByRole("button", { name: "Sign in", exact: true }).click();
    await ph.waitForSelector("#manage-app-view", { timeout: 15000 });
    await ph.getByRole("button", { name: "Open navigation menu" }).click();
    await ph.getByRole("dialog").getByRole("button").filter({ hasText: "Library" }).first().click();
    await ph.getByRole("tab", { name: "Files" }).click();
    await ph.getByRole("heading", { name: "Quotes & estimates", exact: true }).waitFor({ timeout: 8000 });
    await shot(ph, "02-phone");
    // A finger on a group heading folds that group; it never opens the file row above it.
    const tapped = [];
    for (const h of await ph.locator('[data-testid="company-files-group"] > summary, [data-testid="company-files-removed"] > summary').all()) {
      await h.scrollIntoViewIfNeeded();
      await ph.waitForTimeout(700); // the page scrolls smoothly
      const b = await h.boundingBox();
      const was = await h.evaluate((s) => s.parentElement.open);
      await ph.touchscreen.tap(b.x + b.width / 2, b.y + b.height / 2);
      await ph.waitForTimeout(250);
      const now = await h.evaluate((s) => s.parentElement.open);
      const sheet = await ph.getByRole("dialog").count();
      tapped.push(`${was}>${now}${sheet ? " DIALOG" : ""}`);
      if (sheet) await ph.keyboard.press("Escape");
      if (was !== now) await h.evaluate((s, open) => (s.parentElement.open = open), was);
    }
    const headingsOk = tapped.length > 0 && tapped.every((t) => /^(true>false|false>true)$/.test(t));
    const tail = await ph.getByText("FINAL approved.txt").first().boundingBox();
    const ending = !!tail && tail.x + tail.width <= ph.viewportSize().width;
    const box = await ph.getByRole("button", { name: "Move Lakeside-bleacher-quote.txt to another category" }).boundingBox();
    await ph.getByRole("button", { name: "Move Lakeside-bleacher-quote.txt to another category" }).click();
    const menuBox = await ph.locator("[data-radix-popper-content-wrapper]").locator("button").last().boundingBox();
    const view = ph.viewportSize();
    await shot(ph, "02b-phone-menu");
    await ph.keyboard.press("Escape");
    const m = await ph.evaluate(MEASURE);
    await pc.close();
    const fine = m.docOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.textClipped === 0;
    const reach = !!menuBox && menuBox.y >= 0 && menuBox.y + menuBox.height <= view.height + 1;
    return { pass: fine && !!box && box.width >= 40 && reach && ending && headingsOk, detail: `picker ${Math.round(box?.width)}x${Math.round(box?.height)}; "Let Ergon decide" on screen ${reach}; long name's ending visible ${ending}; heading taps ${tapped.join(" ")}; overflow ${m.docOverflow} small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} ${m.lowSample.join("|")} unnamed ${m.unnamed.join("|")} clipped ${m.textClipped} ${m.clipSample.join("|")}` };
  });

  await step("dark mode reads the same", async () => {
    const { ctx: dc, p: dk } = await open({ dark: true });
    await dk.goto(BASE);
    await dk.waitForSelector("#auth-user", { timeout: 15000 });
    await dk.fill("#auth-user", "dana");
    await dk.fill("#auth-pass", "Oakline-Owner-2026!");
    await dk.getByRole("button", { name: "Sign in", exact: true }).click();
    await dk.waitForSelector("#manage-app-view", { timeout: 15000 });
    await dk.locator('nav[aria-label="Management operations"] button').filter({ hasText: "Library" }).first().click();
    await dk.getByRole("tab", { name: "Files" }).click();
    await dk.getByRole("heading", { name: "Quotes & estimates", exact: true }).waitFor({ timeout: 8000 });
    await shot(dk, "03-dark");
    await dc.close();
  });

  await step("no page errors or failed requests", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 3).join(" | ") }));
  await ctx.close();
} finally {
  await stop();
}
report("files", checks);
