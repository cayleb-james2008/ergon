// workday.mjs: one simulated first week at a 25-person furniture dealer (Oakline Interiors, made up), driven
// through the shipped UI against the shipped binary and a scripted model (fixtures/workday-model.mjs).
// The owner sets the box up, sets the team up, hands out an AI key; an account exec asks for a quote, approves
// it on the phone, asks IT for help; the owner solves it and sees an installer out. Screenshots: .out/workday.
import { signIns } from "./sheet.mjs";
import { report } from "./fixture.mjs";
import { company, JARGON } from "./company.mjs";
import { MEASURE } from "./measure.mjs";

const { BASE, stop, errs, checks, step, open, shot, signIn } = await company("workday");
try {
  const nav = (p, name) => p.locator('nav[aria-label="Management operations"] button').filter({ hasText: name }).first().click();
  const manage = async (row, action) => { await row.getByRole("button", { name: /^Manage/ }).click(); await row.getByRole("button", { name: action, exact: true }).click(); };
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
    const more = p.getByRole("button", { name: "See details" }); // already open when a check is not fine
    if (await more.count()) await more.click();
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
    sheet = await signIns(p);
    await shot(p, "03-people-set-up");
    const where = (await p.getByTestId("people-created").innerText()).includes(BASE.slice(0, -1));
    const t = await words(p);
    return { pass: sheet.length === 5 && where && !JARGON.test(t), detail: `sheet=${sheet.map((r) => r[1]).join(",")} where=${where}` };
  });
  await step("People: the owner gives Marcus his AI key and it tests fine", async () => {
    const row = p.getByTestId("people-panel").locator("li").filter({ hasText: "Marcus Bell" });
    await manage(row, "AI key");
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
    return { pass: /^Good (morning|afternoon|evening), Dana$/.test(h1), detail: h1 };
  });

  // ---- Marcus, an account exec, at his desk ----
  const marcus = sheet.find((r) => r[1] === "marcus@oakline.example") || ["", "marcus@oakline.example", ""];
  const { ctx: mctx, p: m } = await open();
  await step("Marcus signs in with the sheet and asks his agent for a quote; it waits for his yes", async () => {
    await signIn(m, marcus[1], marcus[2]);
    await m.waitForSelector("#today-view h1", { timeout: 15000 });
    await m.getByRole("button", { name: "Chat", exact: true }).first().click();
    await m.locator("#composer-input").fill("Put together the quote for Harbor Dental, 12 task chairs");
    await m.locator("#composer-input").press("Enter");
    await m.waitForSelector("#chat-spine-view", { timeout: 10000 });
    await m.getByText(/left it for your yes/).waitFor({ timeout: 30000 });
    await shot(m, "04-marcus-asks-for-a-quote");
    return true;
  });
  await step("when Marcus asks again, the whole new answer comes into view by itself", async () => {
    const answers = m.getByText(/^Every open job:/);
    for (const n of [0, 1]) {
      await m.locator("#composer-input").fill("List every open job");
      await m.locator("#composer-input").press("Enter");
      await answers.nth(n).waitFor({ timeout: 30000 });
    }
    await m.waitForTimeout(1000);
    const box = await answers.last().boundingBox();
    const composer = await m.locator("#composer-input").boundingBox();
    return { pass: box.y > 0 && box.y + box.height < composer.y, detail: `answer ${Math.round(box.y)} to ${Math.round(box.y + box.height)}, composer at ${Math.round(composer.y)}` };
  });
  // His office screen stays open while he answers from the phone.

  // ---- Marcus on his phone at a job site, dark mode ----
  const { ctx: pctx, p: phone } = await open({ phone: true, dark: true });
  await step("on his phone Marcus sees the quote waiting and approves it with one tap", async () => {
    await signIn(phone, marcus[1], marcus[2]);
    await phone.waitForSelector("#today-view h1", { timeout: 15000 });
    // Asked in his own chat, the yes waits in that chat, not on Today.
    await phone.getByRole("button", { name: "Chat", exact: true }).first().click();
    await phone.getByText(/Harbor Dental/).first().waitFor({ timeout: 15000 });
    await shot(phone, "05-phone-approval-waiting");
    await phone.getByRole("button", { name: "Yes, go ahead" }).first().click();
    await phone.getByRole("button", { name: "Today", exact: true }).first().click();
    await phone.getByText("You're all caught up").waitFor({ timeout: 15000 });
    await shot(phone, "06-phone-approved");
    return true;
  });
  await step("the screen left open on his desk shows what happened, without a reload", async () => {
    await m.locator('[aria-label^="Approval request:"]').filter({ hasText: "Approved" }).first().waitFor({ timeout: 15000 });
    return (await m.getByRole("button", { name: "Yes, go ahead" }).count()) === 0;
  });
  await mctx.close();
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
  await step("signing out on a shared PC leaves nothing of Marcus's chat for the next person", async () => {
    await phone.reload();
    await phone.waitForSelector("#today-view h1", { timeout: 15000 });
    await phone.getByRole("button", { name: "Chat", exact: true }).first().click();
    await phone.waitForSelector("#composer-input", { timeout: 15000 });
    // A chat of his own beside the main one: the case where the next person used to see it.
    await phone.getByRole("button", { name: /menu|navigation/i }).first().click();
    await phone.getByRole("button", { name: "New chat", exact: true }).first().click();
    await phone.locator("#composer-input").fill("Private note about the Harbor Dental discount");
    await phone.locator("#composer-input").press("Enter");
    await phone.getByText(/Private note about/).first().waitFor({ timeout: 15000 });
    await phone.waitForTimeout(2500);
    await phone.getByRole("button", { name: /menu|navigation/i }).first().click();
    await phone.getByText("Settings", { exact: true }).first().click();
    for (const _ of [0, 1]) await phone.getByRole("button", { name: "Sign out" }).last().click();
    await phone.waitForSelector("#auth-user", { timeout: 15000 });
    const lena = sheet.find((r) => r[1].startsWith("lena"));
    await signIn(phone, lena[1], lena[2]);
    await phone.waitForSelector("#today-view h1", { timeout: 15000 });
    await phone.getByRole("button", { name: "Chat", exact: true }).first().click();
    await phone.waitForSelector("#composer-input", { timeout: 15000 });
    await phone.waitForTimeout(800);
    await shot(phone, "09b-next-person-chat");
    const t = await phone.locator("body").innerText();
    return { pass: !/Harbor Dental|Private note|Every open job|Marcus/.test(t), detail: t.match(/Harbor Dental|Private note|Every open job|Marcus/)?.[0] };
  });
  await pctx.close();

  await step("Rico leaves: the owner hands his work to Lena after one checklist, and Rico can no longer sign in", async () => {
    await nav(p, "People");
    const row = p.getByTestId("people-panel").locator("li").filter({ hasText: "Rico Vance" });
    await manage(row, "Leaving");
    await row.locator("select").selectOption({ label: "Lena Ortiz" });
    await row.getByRole("button", { name: "Review" }).click();
    await p.getByTestId("people-pending").waitFor({ timeout: 15000 });
    await p.waitForTimeout(300);
    const seen = await p.getByRole("button", { name: "Yes, do it" }).evaluate((el) => el.getBoundingClientRect().top >= 0 && el.getBoundingClientRect().bottom <= innerHeight);
    await shot(p, "10-leaver-checklist");
    await p.getByRole("button", { name: "Yes, do it" }).click();
    await row.getByRole("button", { name: "Bring back" }).waitFor({ timeout: 15000 });
    await shot(p, "11-leaver-done");
    const rico = sheet.find((r) => r[1] === "rico@oakline.example");
    const before = errs.length;
    const status = await p.evaluate(([u, pw]) => fetch("/api/auth/login", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ username: u, password: pw }) }).then((x) => x.status), [rico[1], rico[2]]);
    errs.length = before; // the refused login is the point of the check, not an error
    return { pass: seen && (status === 401 || status === 403), detail: `rico login status ${status}${seen ? "" : "; the question was off the screen"}` };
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
      await mm.getByRole("listitem").filter({ hasText: "Furniture estimator" }).getByRole("button", { name: "Open", exact: true }).click();
      const frame = mm.frameLocator('iframe[title="Furniture estimator"]');
      await frame.getByRole("heading", { name: "Furniture estimator" }).waitFor({ timeout: 10000 });
      await frame.getByRole("button", { name: "Get a quote" }).click();
      await frame.getByText("Quote ready: $1,240.00").waitFor({ timeout: 5000 });
      await shot(mm, "11-app-in-library");
      // Pinned to the sidebar, the app is one click away from anywhere.
      await mm.getByRole("button", { name: "Back to library" }).click();
      await mm.getByRole("button", { name: /^Pin Furniture estimator/ }).click();
      await mm.getByRole("searchbox", { name: "Search the library" }).fill("zzzz");
      await mm.getByText("Nothing matches").waitFor({ timeout: 5000 });
      await mm.getByRole("searchbox", { name: "Search the library" }).fill("estimator");
      await mm.getByRole("listitem").filter({ hasText: "Furniture estimator" }).first().waitFor({ timeout: 5000 });
      await mm.getByRole("button", { name: "Chat", exact: true }).first().click();
      await mm.getByRole("region", { name: "Pinned" }).getByRole("button", { name: "Furniture estimator" }).click();
      await mm.frameLocator('iframe[title="Furniture estimator"]').getByRole("heading", { name: "Furniture estimator" }).waitFor({ timeout: 10000 });
      // The same app opens in the desk's right-hand workspace, still without a new tab.
      await mm.getByRole("button", { name: "Chat", exact: true }).first().click();
      await mm.getByRole("button", { name: "Workspace" }).click();
      await mm.getByRole("tab", { name: "Apps" }).click();
      await mm.getByRole("button", { name: /Furniture estimator/ }).click();
      await mm.frameLocator('iframe[title="Furniture estimator"]').getByRole("heading", { name: "Furniture estimator" }).waitFor({ timeout: 10000 });
      await shot(mm, "11b-app-in-workspace");
      const tabs = ctx.pages().length;
      await ctx.close();
      return { pass: pub.ok() && tabs === 1, detail: `publish ${pub.status()} tabs ${tabs}` };
    } finally {
      app.close();
    }
  });
  await octx.close();
  await step("no page errors and no unexpected 4xx/5xx during the whole day", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
} finally {
  await stop();
}
report("workday", checks);
