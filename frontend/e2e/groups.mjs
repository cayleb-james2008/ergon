// groups.mjs: five rows for one web app come as ONE card, in the chat and on the phone's Today; a row can be skipped,
// one yes sends the rest in order, and nothing reaches the app before it. With E2E_MODEL_KEY_FILE set, the real AI queues the rows.
import http from "node:http";
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";

const posts = [];
const app = http.createServer((req, res) => {
  let body = "";
  req.on("data", (d) => (body += d));
  req.on("end", () => {
    if (req.method === "POST") posts.push(body); // a page read by the agent is not a send
    res.writeHead(200, { "content-type": "application/json" });
    res.end('{"ok":true}');
  });
});
await new Promise((r) => app.listen(0, "127.0.0.1", r));
const route = `http://127.0.0.1:${app.address().port}/api/receive`;
const { BASE, stop, checks, step, open, shot, signIn } = await company("groups", "groups-model.mjs", { ERGON_ALLOW_LOCAL_CONNECTORS: "1" });
const LONG = process.env.E2E_MODEL_KEY_FILE ? 480000 : 60000;
const lines = (n) => `PO-${n}01 chairs 3, PO-${n}02 desks 4, PO-${n}03 lamps 5, PO-${n}04 shelves 6, PO-${n}05 mats 7`;
const ask = (which, n) => `Please log ${which} delivery in our receiving app. Its address is ${route} and each line is posted with the fields po, item and qty: ${lines(n)}.`;
const got = () => posts.map((b) => /PO-\d+/.exec(b)?.[0]);
try {
  const { p } = await open();
  await p.goto(BASE);
  await p.waitForSelector("#auth-display", { timeout: 15000 });
  await p.fill("#auth-display", "Dana Whitfield"); await p.fill("#auth-user", "dana"); await p.fill("#auth-pass", "Oakline-Owner-2026!");
  await p.getByRole("button", { name: "Create workspace" }).click();
  await p.waitForSelector("#manage-app-view", { timeout: 15000 });
  await p.getByRole("button", { name: "My desk" }).first().click(); await p.waitForTimeout(1200);
  await p.getByRole("button", { name: "Chat", exact: true }).first().click();
  await p.locator("#composer-input").fill(ask("this", 1));
  await p.locator("#composer-input").press("Enter");

  await step("five rows wait as one card in the chat, and nothing has gone to the app", async () => {
    // The real AI queues the rows one by one: look once the card names all five.
    await p.getByTestId("approval-group").locator("h3").filter({ hasText: "Send 5 rows" }).waitFor({ timeout: LONG });
    await shot(p, "chat-group");
    const alone = await p.locator('section[aria-label^="Approval request"]').count();
    const title = await p.getByTestId("approval-group").locator("h3").innerText();
    return { pass: (await p.getByTestId("approval-group").count()) === 1 && alone === 0 && /^Send 5 rows to 127\.0\.0\.1:\d+\?$/.test(title) && posts.length === 0, detail: `${title}; single cards ${alone}; posts ${posts.length}` };
  });
  await step("the rows sit one click behind: closed at first, five rows when opened", async () => {
    const closed = !(await p.getByTestId("group-rows").isVisible());
    await p.getByText("See all 5 rows").click();
    const items = await p.getByTestId("group-rows").locator("li").allInnerTexts();
    await shot(p, "chat-group-open");
    return { pass: closed && items.length === 5 && items.every((t, i) => t.includes(`PO-10${i + 1}`)), detail: items.join(" | ") };
  });
  await step("skipping one row leaves four to send", async () => {
    await p.getByTestId("group-rows").locator("li").last().getByRole("button", { name: "Skip" }).click();
    await p.getByTestId("approval-group").locator("h3", { hasText: /^Send 4 rows/ }).waitFor({ timeout: 15000 });
    return posts.length === 0;
  });
  await step("one yes sends the four in the order they were queued, and the card settles into one line", async () => {
    await p.getByRole("button", { name: "Yes, send all 4" }).click();
    await p.getByTestId("approval-group-done").waitFor({ timeout: 30000 });
    await shot(p, "chat-group-done");
    const line = await p.getByTestId("approval-group-done").locator("summary").innerText();
    return { pass: JSON.stringify(got()) === JSON.stringify(["PO-101", "PO-102", "PO-103", "PO-104"]) && /^4 rows sent to 127\.0\.0\.1:\d+, 1 not sent$/.test(line), detail: `${got()}; ${line}` };
  });

  // The phone: the same five from a side chat wait on Today as one card, within the screen.
  const phone = await open({ phone: true, dark: true });
  await signIn(phone.p, "dana", "Oakline-Owner-2026!");
  await phone.p.waitForSelector("#manage-app-view", { timeout: 15000 });
  const headers = { Origin: BASE.slice(0, -1) };
  const side = await (await phone.ctx.request.post(BASE + "api/threads", { data: {}, headers })).json();
  const sent = await phone.ctx.request.post(BASE + "api/chat", { data: { message: ask("the second", 2), thread_id: side.id }, headers, timeout: 0 });
  await step("a side chat's five rows reach the phone's Today as one card inside the screen", async () => {
    await phone.p.getByRole("button", { name: "Open navigation menu" }).click();
    await phone.p.getByRole("dialog").getByRole("button").filter({ hasText: "My desk" }).first().click();
    await phone.p.getByRole("button", { name: "Today", exact: true }).first().click();
    await phone.p.getByTestId("approval-group").waitFor({ timeout: LONG });
    await shot(phone.p, "phone-today-group");
    const fits = await phone.p.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth);
    const title = await phone.p.getByTestId("approval-group").locator("h3").innerText();
    const needs = await phone.p.locator("#today-view [role=status]").innerText();
    return { pass: sent.ok() && fits && (await phone.p.getByTestId("approval-group").count()) === 1 && /^Send 5 rows/.test(title) && /^1 thing needs you/.test(needs), detail: `${title}; ${needs}; fits ${fits}; chat ${sent.status()}` };
  });
  await step("one tap on the phone sends all five, and Today is caught up", async () => {
    const before = posts.length;
    await phone.p.getByRole("button", { name: "Yes, send all 5" }).click();
    await phone.p.getByText("You're all caught up").waitFor({ timeout: 30000 });
    await shot(phone.p, "phone-today-done");
    const second = got().slice(before);
    return { pass: JSON.stringify(second) === JSON.stringify(["PO-201", "PO-202", "PO-203", "PO-204", "PO-205"]), detail: `${second}` };
  });
} finally { await stop(); app.close(); }
report("groups", checks);
