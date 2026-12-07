// fieldday.mjs: a second simulated day at a made-up furniture dealer (Birch & Co.), with a different mix:
// the owner never touches a computer (everything from a phone), the crew is mostly installers, and the
// office desk is set up from scratch with no demo data. Screenshots: .out/fieldday.
import { signIns } from "./sheet.mjs";
import { report } from "./fixture.mjs";
import { company, JARGON } from "./company.mjs";
import { registerDesk, openDesk } from "./deskapp.mjs";
import { MEASURE } from "./measure.mjs";

const { BASE, stop, errs, checks, step, open, shot, signIn } = await company("fieldday");
try {
  const OWNER = ["owen", "Birch-Owner-2026!"];
  // The manager's phone menu, then the section.
  const mnav = async (p, name) => {
    await p.getByRole("button", { name: "Open navigation menu" }).click();
    await p.getByRole("dialog").getByRole("button").filter({ hasText: name }).first().click();
  };
  const tidy = async (p) => {
    const m = await p.evaluate(MEASURE);
    const fine = m.docOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.textClipped === 0;
    return { fine, detail: `overflow ${m.docOverflow} small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} ${m.lowSample.join("|")} unnamed ${m.unnamed.join("|")} clipped ${m.textClipped}` };
  };

  // ---- The owner, phone only ----
  const { ctx: octx, p } = await open({ phone: true });
  // A trace of focus and typing on the owner's page, printed only if the help-request note goes missing.
  const dbg = [];
  p.on("console", (m) => { if (m.text().startsWith("[dbg]")) dbg.push(m.text()); });
  await p.addInitScript(() => {
    document.addEventListener("focusin", (e) => console.log("[dbg] focus " + (e.target.getAttribute?.("aria-label") || e.target.tagName) + " " + performance.now()), true);
    document.addEventListener("input", (e) => console.log("[dbg] input " + (e.target.getAttribute?.("aria-label") || e.target.tagName) + "=" + JSON.stringify(e.target.value) + " " + performance.now()), true);
  });
  await step("the owner creates the company box from a phone", async () => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-display", { timeout: 15000 });
    await p.fill("#auth-display", "Owen Birch");
    await p.fill("#auth-user", OWNER[0]);
    await p.fill("#auth-pass", OWNER[1]);
    await p.getByRole("button", { name: "Create workspace" }).click();
    await p.waitForSelector("#manage-app-view", { timeout: 15000 });
    await p.waitForTimeout(800);
    await shot(p, "01-owner-phone-day-one");
    const t = await p.locator("#manage-app-view").innerText();
    const m = await tidy(p);
    return { pass: !JARGON.test(t) && m.fine, detail: (t.match(JARGON)?.[0] || "") + m.detail };
  });

  let sheet = [];
  await step("on the phone the owner sets up four installers and an office estimator, and the sign-in sheet fits the screen", async () => {
    await mnav(p, "People");
    await p.getByTestId("people-panel").waitFor({ timeout: 8000 });
    const setUp = async (lines, role) => {
      await p.fill("#people-lines", lines);
      await p.getByTestId("people-panel").locator("select").last().selectOption({ label: role });
      await p.getByRole("button", { name: /^Review/ }).click();
      await p.getByTestId("people-pending").waitFor({ timeout: 15000 });
      await p.getByRole("button", { name: "Yes, do it" }).click();
      await p.getByTestId("people-pending").waitFor({ state: "detached", timeout: 30000 });
    };
    await setUp("Sam Okafor, sam@birch.example\nRico Vance, rico@birch.example\nJun Park, jun@birch.example\nTess Lund, tess@birch.example", "Installer");
    await setUp("Ana Cruz, ana@birch.example", "Office");
    await p.getByTestId("people-created").waitFor({ timeout: 15000 });
    sheet = await signIns(p);
    await shot(p, "02-owner-phone-sign-in-sheet");
    const m = await tidy(p);
    return { pass: sheet.length === 5 && m.fine, detail: `sheet ${sheet.length} ${m.detail}` };
  });
  const login = (email) => (sheet.find((r) => r[1] === email) || ["", email, ""]).slice(1, 3);

  await step("on the phone the owner sets up the office desk from scratch: estimator, price list, who handles installs, and a customer job", async () => {
    await registerDesk(octx, BASE);
    await openDesk(p, () => mnav(p, "Library"));
    const setup = p.getByTestId("desk-setup");
    await setup.waitFor({ timeout: 10000 });
    await p.waitForTimeout(700);
    await shot(p, "03-desk-setup-empty");
    await setup.getByLabel("Who prices change requests").selectOption({ label: "Ana Cruz" });
    await setup.getByLabel("Signature on replies").fill("Ana Cruz\nBirch & Co.");
    await setup.getByLabel(/^Price list/).fill("Task chair, $390, $45, office chair / chair\nReception sofa, $2,150, $120, sofa / couch");
    await setup.getByLabel("Change order fee (%)").fill("2");
    await setup.getByRole("button", { name: "Save estimating" }).click();
    await p.getByText("Estimating is set up.").waitFor({ timeout: 10000 });
    const sam = setup.locator("li").filter({ hasText: "Sam Okafor" });
    await sam.getByLabel("Area").fill("Installs");
    await sam.getByLabel("Words that mean it's theirs").fill("install, crew, delivery window, punch list");
    await sam.getByRole("button", { name: "Save" }).click();
    await setup.getByLabel("Customer", { exact: true }).fill("Harbor Dental");
    await setup.getByLabel("Contact email").fill("kim@harbordental.example");
    await setup.getByLabel("What they bought").fill("12 task chairs, 1 reception sofa");
    await setup.getByRole("button", { name: "Add job" }).click();
    await setup.getByText(/Harbor Dental · \$7,490\.00/).waitFor({ timeout: 10000 });
    await shot(p, "04-desk-setup-filled");
    const m = await tidy(p);
    return { pass: m.fine, detail: m.detail };
  });

  await step("mail lands: a customer's change request is priced for Ana, and a site question in Ana's inbox goes to Sam", async () => {
    const send = (mail) => p.evaluate((m) => fetch("/api/desk/inbound", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(m) }).then((r) => r.status), mail);
    const a = await send({ from: "kim@harbordental.example", to: "ana@birch.example", subject: "Lobby chairs", body: "Hi Ana, could we add 3 more task chairs?" });
    const b = await send({ from: "gc@harborbuild.example", to: "ana@birch.example", subject: "Install crew delivery window Thursday", body: "What time will the crew arrive? The loading dock closes at 3." });
    await p.reload();
    await p.waitForSelector("#manage-app-view", { timeout: 15000 });
    await openDesk(p, () => mnav(p, "Library"));
    await p.getByText("Reply drafted: send it from your mail").waitFor({ timeout: 10000 });
    await p.waitForTimeout(700);
    await shot(p, "05-desk-priced-on-phone");
    const t = await p.getByTestId("desk-view").innerText();
    return { pass: a === 201 && b === 201 && /\$1,331\.10/.test(t) && /change request on Harbor Dental\./.test(t), detail: `${a} ${b} ${t.match(/Change [^\n]*/)?.[0]}` };
  });

  // ---- Installers on their phones ----
  const [samUser, samPass] = login("sam@birch.example");
  const { ctx: sctx, p: sam } = await open({ phone: true, dark: true });
  await step("Sam, an installer, logs the day's install from his phone", async () => {
    await signIn(sam, samUser, samPass);
    await sam.waitForSelector("#today-view h1", { timeout: 15000 });
    await sam.getByRole("button", { name: "Chat", exact: true }).first().click();
    await sam.locator("#composer-input").fill("Log today's install at Harbor Dental: 12 chairs in, one arrived damaged");
    await sam.locator("#composer-input").press("Enter");
    await sam.getByText(/saved the notes/).waitFor({ timeout: 30000 });
    await shot(sam, "06-installer-logs-install");
    const m = await tidy(sam);
    return { pass: m.fine, detail: m.detail };
  });
  await step("Sam sees the site question passed on to him in plain words, no estimates, and the menu closes behind it", async () => {
    await sam.getByRole("button", { name: /menu|navigation/i }).first().click();
    await openDesk(sam, async () => { await sam.getByRole("button", { name: "Library", exact: true }).first().click(); });
    await sam.getByText("Install crew delivery window Thursday").first().waitFor({ timeout: 10000 });
    await sam.waitForTimeout(700);
    await shot(sam, "07-installer-sees-routed-mail");
    const t = await sam.getByTestId("desk-view").innerText();
    await sam.keyboard.press("Escape");
    await sam.waitForTimeout(700);
    const menu = await sam.getByRole("dialog", { name: "Workspace navigation" }).isVisible().catch(() => false);
    const plain = /Yours to handle/.test(t) && /Passed on to you/.test(t);
    return { pass: !menu && plain && !/Lobby chairs|Estimates/.test(t), detail: `menu open=${menu} plain=${plain}` };
  });
  await step("Sam asks for help from his phone: the sheet covers the screen and the menu is gone when he is done", async () => {
    await sam.getByRole("button", { name: /menu|navigation/i }).first().click();
    await sam.getByText("Need help", { exact: true }).first().click();
    await sam.fill("#help-summary", "Damaged chair at Harbor Dental, need a replacement ordered");
    await sam.getByRole("button", { name: "Send request" }).click();
    await sam.getByText("Your requests").waitFor({ timeout: 15000 });
    await sam.waitForTimeout(400);
    await shot(sam, "08-installer-help-sent");
    const sheetTop = await sam.locator("[data-vaul-drawer-direction='bottom']").last().evaluate((el) => el.getBoundingClientRect().top);
    await sam.keyboard.press("Escape");
    await sam.waitForTimeout(700);
    const menu = await sam.getByRole("dialog", { name: "Workspace navigation" }).isVisible().catch(() => false);
    await shot(sam, "09-installer-back-to-today");
    return { pass: !menu && sheetTop < 80, detail: `menu open=${menu} sheet top=${Math.round(sheetTop)}` };
  });
  await sctx.close();

  const [ricoUser, ricoPass] = login("rico@birch.example");
  const { ctx: rctx, p: rico } = await open({ phone: true });
  await step("Rico checks his settings from his phone: his job reads Installer, and he lands back on Today, not the menu", async () => {
    await signIn(rico, ricoUser, ricoPass);
    await rico.waitForSelector("#today-view h1", { timeout: 15000 });
    await rico.getByRole("button", { name: /menu|navigation/i }).first().click();
    await rico.getByText("Settings", { exact: true }).first().click();
    await rico.getByText("Account & device").first().waitFor({ timeout: 10000 });
    await shot(rico, "10-installer-settings");
    const role = await rico.getByText("Installer", { exact: true }).count();
    await rico.keyboard.press("Escape");
    await rico.waitForTimeout(700);
    const menu = await rico.getByRole("dialog", { name: "Workspace navigation" }).isVisible().catch(() => false);
    return { pass: !menu && role > 0, detail: `menu open=${menu} role shown=${role}` };
  });
  await rctx.close();

  await step("the owner, still on the phone, solves Sam's request with a note", async () => {
    await mnav(p, "Help requests");
    await p.getByText("Damaged chair at Harbor Dental").first().click();
    const note = p.getByLabel("Note for the person who asked");
    await note.fill("Replacement chair ordered, arrives Monday.");
    await p.waitForTimeout(300);
    const kept = await note.inputValue();
    await p.getByRole("button", { name: "Mark solved" }).click();
    if (!kept) throw new Error("the typed note vanished before Mark solved: " + dbg.slice(-12).join(" | "));
    await p.getByText(/^Solved: Replacement chair ordered/).waitFor({ timeout: 15000 });
    await shot(p, "11-owner-phone-help-solved");
    const t = await p.locator("main").innerText();
    const m = await tidy(p);
    return { pass: !JARGON.test(t) && m.fine, detail: (t.match(JARGON)?.[0] || "") + m.detail };
  });
  await octx.close();
  await step("no page errors and no unexpected 4xx/5xx during the whole day", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
} finally {
  await stop();
}
report("fieldday", checks);
