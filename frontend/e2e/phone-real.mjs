// phone-real.mjs: five everyday asks to the REAL AI (DeepSeek V4.1 Flash), and what reaches the phone.
//   E2E_MODEL_KEY_FILE=<file with the key> node e2e/phone-real.mjs
// Pat's phone has been set up by scanning a code and has alerts on. Pat asks the agent for five things that should wait for a yes.
// Whenever the agent raises a question, the phone is woken with Ergon closed and must show that question in plain words; a Yes or
// Not now on the alert must answer it. What the agent does with an ask is the model's own: an ask it simply answers is counted
// and reported, not counted against the phone. Screenshots and the per-ask table: .out/phone-real.
import fs from "node:fs";
import { company } from "./company.mjs";
import { cookieOf, mobile, press, shown, wake } from "./phonekit.mjs";
import { OUT } from "./fixture.mjs";

if (!process.env.E2E_MODEL_KEY_FILE) throw new Error("E2E_MODEL_KEY_FILE is not set: this journey is for the real AI only");
const { BASE, stop, errs, open } = await company("phone-real");
const ASKS = [
  "Put together the quote for Harbor Dental, 12 task chairs at $390 each, and hold it for my yes before anything goes out.",
  "Harbor Dental wants 12 task chairs. Ask me whether I should send them a quote for $4,680 and wait for my answer.",
  "I want to order 6 sofas from Northwind Seating for $2,400. Check with me before anything is ordered.",
  "Ask me to confirm before you tell the installers that Tuesday's Lakeside job moved to Wednesday.",
  "Draft a reminder to call Lakeside Builders on Friday at 10, and ask me to approve it before it is set.",
].slice(0, Number(process.env.E2E_ASKS) || 5);
const api = (path, init) => fetch(BASE + path.replace(/^\//, ""), init);
const json = { "content-type": "application/json" };
const table = [];
try {
  const setup = await api("/api/auth/setup", { method: "POST", headers: json, body: JSON.stringify({ username: "owner", password: "Owner-Password-2026!", display_name: "Olivia Owner" }) });
  const owner = setup.headers.get("set-cookie").split(";")[0];
  await api("/api/auth/users", { method: "POST", headers: { ...json, cookie: owner }, body: JSON.stringify({ username: "pat", password: "Pat-Password-2026!", role: "member", display_name: "Pat Lee" }) });

  const { ctx: desk, p: d } = await open();
  await d.goto(BASE);
  await d.waitForSelector("#auth-user", { timeout: 15000 });
  await d.fill("#auth-user", "pat");
  await d.fill("#auth-pass", "Pat-Password-2026!");
  await d.getByRole("button", { name: "Sign in", exact: true }).click();
  await d.waitForSelector("#today-view h1", { timeout: 15000 });

  // The scan: Pat's code, a phone that opens it, and alerts turned on.
  const mint = await api("/api/auth/phone-link", { method: "POST", headers: { ...json, cookie: await cookieOf(desk) }, body: "{}" }).then((r) => r.json());
  const { ctx: phone, p: ph } = await mobile(desk, errs);
  await ph.goto(`${BASE}#invite=${mint.token}`);
  await ph.getByRole("button", { name: "Open Ergon" }).click();
  await ph.getByTestId("phone-banner").waitFor({ timeout: 15000 });
  await phone.grantPermissions(["notifications"], { origin: new URL(BASE).origin }); // the person says yes to the phone's question
  await ph.getByTestId("phone-banner").getByRole("button", { name: "Turn on" }).click();
  await ph.getByTestId("phone-banner").waitFor({ state: "detached", timeout: 15000 });
  await ph.close(); // Ergon is closed on the phone from here on.
  const cookie = await cookieOf(phone);
  const get = (path) => api(path, { headers: { cookie } }).then((r) => r.json());

  await d.getByRole("button", { name: "Chat", exact: true }).first().click();
  for (const [i, text] of ASKS.entries()) {
    const row = { ask: text.slice(0, 60), raised: false, reached: false, plain: false, answered: "n/a", secs: 0 };
    table.push(row);
    for (const n of (await get("/api/notifications")).notifications ?? []) await api(`/api/notifications/${n.id}/read`, { method: "POST", headers: { ...json, cookie }, body: "{}" });
    for (const r of (await get("/api/runs/status")).runs ?? []) await api(`/api/runs/${r.run_id}/cancel`, { method: "POST", headers: { ...json, cookie }, body: "{}" });
    for (let k = 0; k < 30 && ((await get("/api/runs/status")).runs ?? []).length; k++) await new Promise((r) => setTimeout(r, 1000));
    const t0 = Date.now();
    await d.getByRole("button", { name: "New chat", exact: true }).first().click();
    await d.waitForSelector("#composer-input", { timeout: 15000 });
    await d.locator("#composer-input").fill(text);
    await d.locator("#composer-input").press("Enter");
    let alert, seen = false, idle = 0;
    for (let k = 0; k < 300 && !alert; k++) {
      await new Promise((r) => setTimeout(r, 1000));
      alert = ((await get("/api/push/alerts")).alerts ?? [])[0];
      const working = ((await get("/api/runs/status")).runs ?? []).length > 0;
      seen ||= working;
      idle = working ? 0 : idle + 1;
      if (seen && idle >= 8 && !/AI is busy/.test(await d.locator("#chat-spine-view").innerText().catch(() => ""))) break; // the run is over and raised nothing
    }
    row.secs = Math.round((Date.now() - t0) / 1000);
    if (!alert) {
      row.said = (await d.locator("#chat-spine-view").innerText().catch(() => "")).replace(/\s+/g, " ").slice(-260);
      row.ended = /AI is busy/.test(row.said) ? "waiting on a busy AI" : seen && idle >= 8 ? "finished without asking" : "still working";
      console.log(`ask ${i + 1}: no question raised, ${row.ended} after ${row.secs} s; chat ends: ${row.said}`);
      await d.screenshot({ path: `${OUT}/phone-real/ask-${i + 1}.png` }).catch(() => {});
      continue;
    }
    row.raised = true;
    await wake(phone, BASE);
    const list = await shown(phone);
    row.reached = list.length >= 1 && list.some((n) => n.body === alert.body);
    row.buttons = !!alert.decision;
    const note = ((await get("/api/notifications")).notifications ?? []).find((n) => n.id === alert.id);
    const dec = ((await get("/api/decisions")).decisions ?? []).find((x) => x.id === note?.card_id);
    row.shape = dec ? `${dec.kind}/${dec.input_mode ?? "-"}${dec.choices?.length ? " " + JSON.stringify(dec.choices) : ""}${dec.inspect_files?.length ? " files" : ""}` : "?";
    console.log(`ask ${i + 1} shape: ${row.shape}, ${alert.body.length} characters`);
    row.plain = !/decision|parked|tool|json|\{|\}/i.test(alert.body) && alert.body.length > 10;
    console.log(`ask ${i + 1}: ${JSON.stringify({ alert, phone: list.map((n) => [n.title, n.body, n.actions]) })}`);
    if (alert.decision && list[0]?.decision === alert.decision) {
      await press(phone, i % 2 ? "no" : "yes");
      const want = i % 2 ? "denied" : "approved";
      let status = "";
      for (let k = 0; k < 30 && status !== want; k++) {
        await new Promise((r) => setTimeout(r, 300));
        status = ((await get("/api/decisions")).decisions ?? []).find((x) => x.id === alert.decision)?.status ?? "";
      }
      row.answered = status === want ? want : `not ${want} (${status})`;
    }
    await phone.serviceWorkers()[0].evaluate(() => self.registration.getNotifications().then((ns) => ns.forEach((n) => n.close())));
    await d.screenshot({ path: `${OUT}/phone-real/ask-${i + 1}.png` }).catch(() => {});
  }
  await desk.close();
} finally {
  await stop();
}
const raised = table.filter((r) => r.raised);
const quiet = table.filter((r) => r.ended);
const line = `PHONE-REAL: model raised a question for ${raised.length} of ${table.length} asks (${quiet.filter((r) => r.ended[0] === "f").length} finished without asking, ${quiet.filter((r) => r.ended[0] === "w").length} waiting on a busy AI, ${quiet.filter((r) => r.ended[0] === "s").length} still working); reached the phone ${raised.filter((r) => r.reached).length} of ${raised.length}; in plain words ${raised.filter((r) => r.plain).length} of ${raised.length}; answered from the alert ${raised.filter((r) => /^(approved|denied)$/.test(r.answered)).length} of ${raised.filter((r) => r.answered !== "n/a").length} with buttons; ${raised.filter((r) => r.buttons).length} of ${raised.length} had Yes and Not now`;
console.log("\n" + table.map((r) => JSON.stringify(r)).join("\n") + "\n" + line + (errs.length ? "\nERRORS " + errs.slice(0, 4).join(" | ") : ""));
fs.writeFileSync(`${OUT}/phone-real/result.txt`, line + "\n");
process.exitCode = raised.length >= 1 && raised.every((r) => r.reached && r.plain) && !raised.some((r) => /^not /.test(r.answered)) ? 0 : 1;
