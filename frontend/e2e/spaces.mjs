// spaces.mjs: shared spaces, driven through the shipped screens by four people in four separate browsers against the
// shipped binary (a scripted model: fixtures/spaces-model.mjs). Dana shares a folder; Marcus's agent edits it, Dana puts
// that back; Lena can only suggest and Dana accepts; a stale save is held beside the newer version and Dana picks;
// Priya joins by link, then Dana turns her to look-only; Marcus works from a phone. Screenshots: .out/spaces.
import fs from "node:fs";
import path from "node:path";
import { report } from "./fixture.mjs";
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
    await dana.getByLabel("Folder", { exact: true }).fill("Quotes");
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
    await dana.getByText(/Marcus Bell changed plan\.md/).first().waitFor({ timeout: 20000 });
    await marcus.getByText(/You changed plan\.md/).first().waitFor({ timeout: 20000 });
    await shot(dana, "02-dana-sees-marcus-change");
    return { pass: landed, detail: text() };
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
    const modes = await lena.getByRole("radiogroup").innerText();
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
    await ph.getByRole("tab", { name: "Changes" }).click();
    await ph.getByText(/Dana Whitfield|You/).first().waitFor({ timeout: 10000 });
    await shot(ph, "07-phone-changes");
    return { pass: Boolean(box) && box.y + box.height <= 844 && fits, detail: JSON.stringify(box) };
  });

  await step("a stale or looked-at screen never shows internal words", async () => {
    const t = await room(dana).innerText();
    return { pass: !/\b(drive|comment role|batch|undone_by|ui_cards)\b/i.test(t), detail: t.match(/\b(drive|comment role|batch|undone_by|ui_cards)\b/i)?.[0] };
  });
  await step("no page errors and no unexpected 4xx/5xx during the whole run", async () => ({ pass: errs.length === 0, detail: errs.slice(0, 4).join(" | ") }));
  await sleep(100);
} finally {
  await stop();
}
report("spaces", checks);
