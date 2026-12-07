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
    await p.getByLabel("Move scan-0007.txt to another category").selectOption("Contracts & legal");
    await p.getByRole("heading", { name: "Contracts & legal", exact: true }).waitFor({ timeout: 8000 });
    await p.waitForTimeout(1500);
    await p.reload();
    await p.locator('nav[aria-label="Management operations"] button').filter({ hasText: "Library" }).first().click();
    await p.getByRole("tab", { name: "Files" }).click();
    await p.getByRole("heading", { name: "Contracts & legal", exact: true }).waitFor({ timeout: 8000 });
    return { pass: (await inGroup("Contracts & legal", "scan-0007.txt")) && (await group("Other").count()) === 0 };
  });

  await step("'Let Ergon decide' hands a file back to be filed again", async () => {
    await p.getByLabel("Move scan-0007.txt to another category").selectOption("Let Ergon decide");
    await p.getByRole("heading", { name: "Other", exact: true }).waitFor({ timeout: 15000 });
    return { pass: await inGroup("Other", "scan-0007.txt") };
  });

  await step("search narrows across the groups", async () => {
    await p.getByRole("searchbox", { name: "Search the library" }).fill("invoice");
    await p.getByRole("heading", { name: "Invoices & payments", exact: true }).waitFor({ timeout: 8000 });
    const n = await p.getByTestId("company-files-group").count();
    await p.getByRole("searchbox", { name: "Search the library" }).fill("");
    return { pass: n === 1, detail: `${n} group(s)` };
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
    const box = await ph.getByLabel("Move Lakeside-bleacher-quote.txt to another category").boundingBox();
    const m = await ph.evaluate(MEASURE);
    await pc.close();
    const fine = m.docOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.textClipped === 0;
    return { pass: fine && !!box && box.width >= 40, detail: `picker ${Math.round(box?.width)}x${Math.round(box?.height)}; overflow ${m.docOverflow} small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} ${m.lowSample.join("|")} unnamed ${m.unnamed.join("|")} clipped ${m.textClipped} ${m.clipSample.join("|")}` };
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
