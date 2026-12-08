// officeday.mjs: a third simulated day at a made-up dealer (Cedar & Row), all on desktop computers, with
// account execs and an office manager doing most of the work: quotes, a weekly brief, customer mail landing in
// the wrong inbox, change requests priced for the office manager, and new customer jobs. Screenshots: .out/officeday.
import { signIns } from "./sheet.mjs";
import { report } from "./fixture.mjs";
import { company, JARGON } from "./company.mjs";
import { MEASURE } from "./measure.mjs";
import { registerDesk, openDesk } from "./deskapp.mjs";

const { BASE, stop, errs, step, checks, open, shot, signIn } = await company("officeday");
try {
  const nav = (p, name) => p.locator('nav[aria-label="Management operations"] button').filter({ hasText: name }).first().click();
  const tidy = async (p) => {
    const m = await p.evaluate(MEASURE);
    const fine = m.docOverflow <= 0 && m.smallTargets === 0 && m.lowContrast === 0 && m.unnamed.length === 0 && m.textClipped === 0;
    return { fine, detail: `overflow ${m.docOverflow} small ${m.smallTargets} ${m.smallSample.join("|")} low ${m.lowContrast} ${m.lowSample.join("|")} unnamed ${m.unnamed.join("|")} clipped ${m.textClipped}` };
  };
  const send = (p, mail) => p.evaluate((m) => fetch("/api/desk/inbound", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(m) }).then((r) => r.status), mail);

  // ---- The owner at the office computer ----
  const { ctx: octx, p } = await open();
  const lib = (q) => () => q.getByRole("button", { name: "Library", exact: true }).first().click();
  let sheet = [];
  await step("the owner creates the box and sets up three account execs, an office manager and a project manager", async () => {
    await p.goto(BASE);
    await p.waitForSelector("#auth-display", { timeout: 15000 });
    await p.fill("#auth-display", "Grace Lin");
    await p.fill("#auth-user", "grace");
    await p.fill("#auth-pass", "Cedar-Owner-2026!");
    await p.getByRole("button", { name: "Create workspace" }).click();
    await p.waitForSelector("#manage-app-view", { timeout: 15000 });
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
    await setUp("Theo Grant, theo@cedarrow.example\nNina Patel, nina@cedarrow.example\nOmar Haddad, omar@cedarrow.example", "Account executive");
    await setUp("Ruth Kim, ruth@cedarrow.example", "Office");
    await setUp("Lena Ortiz, lena@cedarrow.example", "Project manager");
    await p.getByTestId("people-created").waitFor({ timeout: 15000 });
    sheet = await signIns(p);
    await shot(p, "01-people-set-up");
    return { pass: sheet.length === 5, detail: `sheet ${sheet.length}` };
  });
  const login = (email) => (sheet.find((r) => r[1] === email) || ["", email, ""]).slice(1, 3);

  await step("the owner sets up the office desk: Ruth prices change requests, billing mail goes to Ruth, new business to Theo", async () => {
    await registerDesk(octx, BASE);
    await openDesk(p, () => nav(p, "Library"));
    const setup = p.getByTestId("desk-setup");
    await setup.waitFor({ timeout: 10000 });
    await setup.getByLabel("Who prices change requests").selectOption({ label: "Ruth Kim" });
    await setup.getByLabel("Signature on replies").fill("Ruth Kim\nOffice manager, Cedar & Row");
    await setup.getByLabel(/^Price list/).fill("Task chair\t$390\t$45\toffice chair / chair\nStanding desk\t$1,180\t$95\tdesk / sit-stand desk\nFiling cabinet\t$420\t$0\tcabinet");
    await setup.getByRole("button", { name: "Save estimating" }).click();
    await p.getByText("Estimating is set up.").waitFor({ timeout: 10000 });
    const handles = async (who, area, words) => {
      const row = setup.locator("li").filter({ hasText: who });
      await row.getByLabel("Area").fill(area);
      await row.getByLabel("Words that mean it's theirs").fill(words);
      await row.getByRole("button", { name: "Save" }).click();
      await p.getByText("Saved.").last().waitFor({ timeout: 8000 });
    };
    await handles("Ruth Kim", "Billing", "invoice, payment, billing, purchase order, remittance");
    await handles("Theo Grant", "New business", "new project, bid, proposal, site visit");
    await setup.getByLabel("Customer", { exact: true }).fill("Northwind Legal");
    await setup.getByLabel("Contact email").fill("ops@northwindlegal.example");
    await setup.getByLabel("What they bought").fill("20 task chairs, 6 standing desks");
    await setup.getByRole("button", { name: "Add job" }).click();
    await setup.getByText(/Northwind Legal · \$16,350\.00/).waitFor({ timeout: 10000 });
    await shot(p, "02-desk-set-up");
    const m = await tidy(p);
    return { pass: m.fine, detail: m.detail };
  });

  await step("mail lands: Northwind's change request is priced for Ruth, and an invoice question sent to Theo goes to Ruth", async () => {
    const a = await send(p, { from: "ops@northwindlegal.example", to: "ruth@cedarrow.example", subject: "Two more desks", body: "Hi Ruth, please add 2 more standing desks to our order." });
    const b = await send(p, { from: "ap@northwindlegal.example", to: "theo@cedarrow.example", subject: "Invoice 1042 payment", body: "Hi Theo, which remittance address should the payment for invoice 1042 go to?" });
    return { pass: a === 201 && b === 201, detail: `${a} ${b}` };
  });

  // ---- Theo, an account exec ----
  const [theoUser, theoPass] = login("theo@cedarrow.example");
  const { ctx: tctx, p: theo } = await open();
  await step("Theo reads his weekly brief, asks for a quote (the chat asks in plain words) and approves it at his desk", async () => {
    await signIn(theo, theoUser, theoPass);
    await theo.waitForSelector("#today-view h1", { timeout: 15000 });
    await theo.getByRole("button", { name: "Chat", exact: true }).first().click();
    await theo.locator("#composer-input").fill("Give me my brief for this week");
    await theo.locator("#composer-input").press("Enter");
    await theo.getByText(/Three installs this week/).waitFor({ timeout: 30000 });
    // The follow-up goes in the chat he is already in.
    await theo.getByPlaceholder(/for anything/).fill("Put together the quote for Harbor Dental, 12 task chairs");
    await theo.getByRole("button", { name: "Send task" }).click();
    await theo.getByText(/left it for your yes/).waitFor({ timeout: 30000 });
    const chat = await theo.locator("#chat-spine-view").innerText();
    const plainChat = /Send Harbor Dental the quote/.test(chat) && /Yes, go ahead/.test(chat) && !/raised as decision|decisions inbox|impact|pending/i.test(chat);
    // Asked in his own chat, the yes stays in the chat: Today does not repeat it.
    await shot(theo, "03-theo-chat-waiting");
    await theo.getByRole("button", { name: "Yes, go ahead" }).first().click();
    await theo.getByRole("button", { name: "Today", exact: true }).first().click();
    await theo.getByText("You're all caught up").waitFor({ timeout: 15000 });
    const m = await tidy(theo);
    return { pass: m.fine && plainChat, detail: `plain chat=${plainChat} ${m.detail}` };
  });
  await step("Theo's office desk shows only his own mail: the invoice question has left for Ruth, and no estimates", async () => {
    await openDesk(theo, lib(theo));
    const desk = theo.getByTestId("desk-view");
    await desk.waitFor({ timeout: 10000 });
    await theo.waitForTimeout(600);
    await shot(theo, "04-theo-desk");
    const t = await desk.innerText();
    await theo.keyboard.press("Escape");
    return { pass: /Invoice 1042/.test(t) && /Handed over/.test(t) && !/Estimates|Two more desks/.test(t), detail: t.slice(0, 160).replace(/\n/g, " / ") };
  });
  await tctx.close();

  // ---- Ruth, the office manager, in dark mode ----
  const [ruthUser, ruthPass] = login("ruth@cedarrow.example");
  const { ctx: rctx, p: ruth } = await open({ dark: true });
  await step("Ruth opens her office desk: the priced change request and the invoice question are both hers", async () => {
    await signIn(ruth, ruthUser, ruthPass);
    await ruth.waitForSelector("#today-view h1", { timeout: 15000 });
    await openDesk(ruth, lib(ruth));
    const desk = ruth.getByTestId("desk-view");
    await desk.getByText("Two more desks").first().waitFor({ timeout: 10000 });
    await ruth.waitForTimeout(600);
    await shot(ruth, "05-ruth-desk-dark");
    const t = await desk.innerText();
    const m = await tidy(ruth);
    const priced = /\$2,550\.00/.test(t) && !/handling fee: \$0\.00/.test(t) && /Waiting on you\s*1/.test(t);
    return { pass: priced && /Invoice 1042/.test(t) && /Passed on to you/.test(t) && m.fine, detail: `priced=${priced} ${m.detail}` };
  });
  await step("Ruth adds a new customer job herself, without asking the owner", async () => {
    const desk = ruth.getByTestId("desk-view");
    await desk.getByLabel("Customer", { exact: true }).fill("Bayside Clinic");
    await desk.getByLabel("Contact email").fill("frontdesk@baysideclinic.example");
    await desk.getByLabel("What they bought").fill("4 filing cabinets");
    await desk.getByRole("button", { name: "Add job" }).click();
    await desk.getByText(/Bayside Clinic · \$1,680\.00/).waitFor({ timeout: 10000 });
    await shot(ruth, "06-ruth-adds-job");
    return true;
  });
  await rctx.close();

  // ---- Back to the owner ----
  await step("the owner audits all company mail and sees who signed in today", async () => {
    await p.reload();
    await p.waitForSelector("#manage-app-view", { timeout: 15000 });
    await openDesk(p, () => nav(p, "Library"));
    const desk = p.getByTestId("desk-view");
    await desk.getByLabel("Audit everything").check();
    await desk.getByText("Invoice 1042 payment").first().waitFor({ timeout: 10000 });
    await shot(p, "07-owner-audit");
    await nav(p, "Company");
    await p.waitForTimeout(800);
    await shot(p, "08-owner-company");
    const t = await p.locator("#manage-app-view").innerText();
    const m = await tidy(p);
    return { pass: /Theo Grant[\s\S]{0,40}Signed in/.test(t) && /Nina Patel[\s\S]{0,40}Not signed in yet/.test(t) && !JARGON.test(t) && m.fine, detail: (t.match(JARGON)?.[0] || "") + m.detail };
  });
  await octx.close();
  await step("no page errors and no unexpected 4xx/5xx during the whole day", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
} finally {
  await stop();
}
report("officeday", checks);
