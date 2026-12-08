// apps.mjs: company apps in the real Ergon window. A fresh company box (the shipped binary) with an administrator, an office person and
// two members; apps open in the Library inside a locked frame and get who is using them, their own tables and notes from the window around them.
//   node e2e/apps.mjs      (needs a built binary and frontend: npm run build, cargo build)
import fs from "node:fs";
import path from "node:path";
import { company } from "./company.mjs";
import { ROOT } from "./fixture.mjs";

const { BASE, stop, checks, errs, step, open, shot, signIn, dataDir } = await company("apps");
const PASS = "Passw0rd-long-1";
const post = (p, body, cookie = "") => fetch(BASE + p, { method: "POST", headers: { "content-type": "application/json", cookie }, body: JSON.stringify(body) });
const cookieOf = (r) => (r.headers.get("set-cookie") || "").split(";")[0];
const example = fs.readFileSync(path.join(ROOT, "src/appkit/example.html"), "utf8");
const ids = {};
let adminCookie = "";

// The page a hostile app would be: it tries every way out of its frame and reports what happened.
const probe = `<!doctype html><html><head><meta charset="utf-8"><title>Probe</title>
<link rel="stylesheet" href="/api/company/appkit/house.css"><script src="/api/company/appkit/kit.js"></script></head>
<body><main class="page"><h1>Probe</h1><div id="app"></div><p id="msg" class="msg" role="status"></p><pre id="out"></pre></main><script>
const out = {}; const tried = async (k, f) => { try { out[k] = await f(); } catch (e) { out[k] = "blocked: " + (e && e.name || e); } };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
(async () => {
  await tried("fetch another app", () => fetch("/api/company/apps/job-board/t/jobs").then((r) => r.text()));
  await tried("fetch its own tables", () => fetch("/api/company/apps/probe/t/notes").then((r) => r.text()));
  await tried("fetch anything", () => fetch("/api/decisions").then((r) => r.text()));
  await tried("xhr", () => new Promise((ok, no) => { const x = new XMLHttpRequest(); x.open("GET", "/api/brief"); x.onload = () => ok(x.responseText); x.onerror = () => no(new Error("NetworkError")); x.send(); }));
  await tried("cookie", () => document.cookie || "empty");
  await tried("storage", () => { localStorage.setItem("a", "b"); return "stored"; });
  await tried("the window around it", () => parent.document.body.innerHTML.slice(0, 20));
  await tried("the top window", () => top.location.href);
  // Asking the window for another app's rows: the window only ever answers for this frame's own app.
  const ask = (args, op = "list") => new Promise((ok) => { const id = Math.floor(Math.random() * 1e9); const on = (e) => { if (e.data && e.data.id === id) { removeEventListener("message", on); ok(e.data); } }; addEventListener("message", on); parent.postMessage({ ergonApp: 1, id, op, args }, "*"); setTimeout(() => ok({ ok: false, error: "no answer" }), 6000); });
  const mine = await ask({ table: "jobs" });
  out["forged slug"] = JSON.stringify((await ask({ table: "jobs", slug: "job-board", app: "job-board", path: "/api/company/apps/job-board/t/jobs" })).data?.rows?.map((r) => r.title) ?? []);
  out["table as a path"] = (await ask({ table: "../../job-board/t/jobs" })).ok ? "answered" : "refused";
  out["another route"] = (await ask({ path: "/api/decisions" }, "get")).error || "answered";
  out["its own rows"] = JSON.stringify(mine.data?.rows?.map((r) => r.title) ?? mine.error);
  document.getElementById("out").textContent = JSON.stringify(out);
  document.body.dataset.done = "1";
})();
</script></body></html>`;

await step("a company box with an owner, an office person and two members", async () => {
  const setup = await post("api/auth/setup", { username: "owner", password: PASS, display_name: "Ada Owner", email: "ada@demo.example" });
  adminCookie = cookieOf(setup);
  for (const [u, n, role] of [["lena", "Lena Ruiz", "office"], ["sam", "Sam Hall", "member"], ["bob", "Bob Ames", "member"]]) {
    const r = await post("api/auth/users", { username: u, password: PASS, role, display_name: n, email: `${u}@demo.example` }, adminCookie);
    ids[u] = (await r.json()).user?.person_id;
  }
  return { pass: setup.status === 201 && ids.lena && ids.sam && ids.bob, detail: `setup ${setup.status}` };
});

// Apps as the build step leaves them once the person said yes (the build itself is proven in cargo test and with the real model).
const place = async (slug, name, html, scope, tables, author) => {
  const d = path.join(dataDir, "company/apps", slug);
  fs.mkdirSync(path.join(d, "tables"), { recursive: true });
  fs.writeFileSync(path.join(d, "index.html"), html);
  fs.writeFileSync(path.join(d, "meta.json"), JSON.stringify({ name, description: `${name} for the e2e.`, author, version: 1, status: "approved", scope }));
  for (const [t, rows] of Object.entries(tables)) fs.writeFileSync(path.join(d, "tables", `${t}.json`), JSON.stringify({ rev: 1, rows: rows.map((r, i) => ({ id: `s${i}`, ...r, _by: author, _at: Date.now(), ...(r.line ? { _example: true } : {}) })) }));
  const r = await post("api/library/apps", { name, description: `${name} for the e2e.`, url: `/api/company/apps/${slug}/`, auto_install: true }, adminCookie);
  return r.status;
};
await step("three apps are in the library", async () => {
  const s = [
    await place("job-board", "Job board", example, { rows: "everyone", roles: [] }, { jobs: [{ title: "Pour slab", line: "A", status: "open" }, { title: "Cut rebar", line: "B", status: "ready" }] }, ids.lena),
    await place("timesheets", "Timesheets", example.replaceAll("Job board", "Timesheets"), { rows: "own", roles: [] }, { jobs: [] }, ids.lena),
    await place("probe", "Probe", probe, { rows: "everyone", roles: [] }, { jobs: [{ title: "probe-only row", line: "A", status: "open" }] }, ids.lena),
  ];
  return { pass: s.every((x) => x === 200 || x === 201), detail: s.join(",") };
});

const openApp = async (p, name) => {
  await p.getByRole("button", { name: "Back to library" }).click({ timeout: 1500 }).catch(() => {});
  await p.getByRole("button", { name: /menu|navigation/i }).first().click().catch(() => {});
  await p.getByRole("button", { name: "Library", exact: true }).first().click();
  await p.getByRole("listitem").filter({ hasText: name }).getByRole("button", { name: "Open", exact: true }).click();
  const frame = p.frameLocator(`iframe[title="${name}"]`);
  await frame.getByRole("heading", { name, level: 1 }).waitFor({ timeout: 15000 });
  return frame;
};
const session = async (user, opts) => {
  const c = await open(opts);
  await signIn(c.p, user, PASS);
  await c.p.waitForSelector("#today-view h1", { timeout: 20000 });
  return c;
};

let lena;
await step("Lena opens the Job board in the Library: it is locked in, knows her, shows the seed rows and who added them", async () => {
  lena = await session("lena");
  const frame = await openApp(lena.p, "Job board");
  await frame.getByText("Pour slab").waitFor({ timeout: 10000 });
  const sandbox = await lena.p.locator('iframe[title="Job board"]').getAttribute("sandbox");
  const by = await frame.getByText(/Added by Lena Ruiz/).count();
  await shot(lena.p, "01-job-board-lena");
  return { pass: sandbox === "allow-scripts allow-forms" && by >= 2, detail: `sandbox=${sandbox} addedByLena=${by}` };
});
await step("her new job saves to the company's table, survives a reload and is there for Sam within seconds", async () => {
  const frame = lena.p.frameLocator('iframe[title="Job board"]');
  await frame.getByLabel("Line", { exact: true }).selectOption("C");
  await frame.getByLabel("New job", { exact: true }).fill("Hang doors");
  await frame.getByLabel("New job", { exact: true }).press("Enter");
  await frame.getByText("Hang doors").waitFor({ timeout: 10000 });
  await lena.p.reload();
  await lena.p.waitForSelector("#today-view h1");
  const again = await openApp(lena.p, "Job board");
  await again.getByText("Hang doors").waitFor({ timeout: 10000 });
  const sam = await session("sam");
  const f2 = await openApp(sam.p, "Job board");
  await f2.getByText("Hang doors").waitFor({ timeout: 15000 });
  const row = (await f2.getByText("Added by Lena Ruiz").count()) >= 3;
  await sam.ctx.close();
  return { pass: row, detail: `rows by Lena seen by Sam: ${row}` };
});
await step("Sam puts a job on hold: Lena gets a note on Today and her phone is told", async () => {
  const sam = await session("sam");
  const f = await openApp(sam.p, "Job board");
  await f.getByLabel("Status of Cut rebar").selectOption("hold");
  await sam.p.waitForTimeout(800);
  await sam.ctx.close();
  await lena.p.getByRole("button", { name: "Today", exact: true }).first().click().catch(() => lena.p.reload());
  await lena.p.reload();
  const note = lena.p.getByRole("region", { name: "Your day" }).getByText("Cut rebar on line B is on hold.");
  await note.waitFor({ timeout: 15000 });
  await shot(lena.p, "02-today-note");
  const alerts = await (await fetch(BASE + "api/push/alerts", { headers: { cookie: "" } })).status; // signed out: refused
  const own = await lena.p.evaluate(() => fetch("/api/push/alerts").then((r) => r.json()));
  return { pass: alerts === 401 && own.alerts?.some((a) => a.body === "Cut rebar on line B is on hold." && a.title === "Job board"), detail: JSON.stringify(own.alerts?.[0]) };
});
await step("Timesheets keeps each person's rows apart: Sam sees none of Lena's", async () => {
  const f = await openApp(lena.p, "Timesheets");
  await f.getByLabel("New job", { exact: true }).fill("Mon 8h");
  await f.getByLabel("New job", { exact: true }).press("Enter");
  await f.getByText("Mon 8h").waitFor({ timeout: 10000 });
  const sam = await session("sam");
  const fs2 = await openApp(sam.p, "Timesheets");
  await fs2.getByText("No jobs").first().waitFor({ timeout: 10000 });
  const seen = await fs2.getByText("Mon 8h").count();
  await shot(sam.p, "03-timesheets-sam");
  await sam.ctx.close();
  return { pass: seen === 0, detail: `Sam sees ${seen} of Lena's rows` };
});
await step("a page that tries to get out of its frame gets nothing: no network, no cookies, no other app, no other route", async () => {
  const sam = await session("sam");
  const f = await openApp(sam.p, "Probe");
  await sam.p.frameLocator('iframe[title="Probe"]').locator("body[data-done]").waitFor({ state: "attached", timeout: 30000 });
  const out = JSON.parse(await f.locator("#out").innerText());
  const blocked = ["fetch another app", "fetch its own tables", "fetch anything", "xhr", "storage", "the window around it", "the top window"].every((k) => /^blocked/.test(out[k]));
  const noCookie = out.cookie === "empty" || /^blocked/.test(out.cookie);
  const own = out["its own rows"].includes("probe-only row") && !/Pour slab|Cut rebar|Hang doors/.test(out["its own rows"] + out["forged slug"]);
  const refused = out["forged slug"].includes("probe-only row") || out["forged slug"] === "[]";
  await shot(sam.p, "04-probe");
  await sam.ctx.close();
  return { pass: blocked && noCookie && own && refused && out["table as a path"] === "refused" && /does not do that/.test(out["another route"]), detail: JSON.stringify(out) };
});
await step("the same apps on a phone in dark mode read cleanly and fit", async () => {
  const ph = await session("lena", { phone: true, dark: true });
  const f = await openApp(ph.p, "Job board");
  await f.getByText("Pour slab").waitFor({ timeout: 10000 });
  // The add form is in view first, without scrolling.
  const form = await f.getByLabel("New job", { exact: true }).boundingBox();
  const sideways = await ph.p.evaluate(() => document.documentElement.scrollWidth > innerWidth + 1);
  const inner = await ph.p.locator('iframe[title="Job board"]').elementHandle().then((h) => h.contentFrame()).then((fr) => fr.evaluate(() => document.documentElement.scrollWidth > innerWidth + 1));
  await shot(ph.p, "05-job-board-phone-dark");
  await ph.ctx.close();
  return { pass: !sideways && !inner && form !== null && form.y < 844, detail: `page ${sideways} app ${inner} add form at ${form?.y}` };
});
await step("rows that came with an app are marked as examples, and one button clears only those", async () => {
  const f = lena.p.frameLocator('iframe[title="Job board"]');
  const frame = await openApp(lena.p, "Job board");
  await frame.getByText("These rows are examples").waitFor({ timeout: 10000 });
  await shot(lena.p, "06-examples-banner");
  await frame.getByRole("button", { name: "Clear examples" }).click();
  await f.getByText("Pour slab").waitFor({ state: "detached", timeout: 10000 });
  const mine = await f.getByText("Hang doors").count();
  const banner = await f.getByText("These rows are examples").count();
  return { pass: mine === 1 && banner === 0, detail: `her own row kept: ${mine}, banner left: ${banner}` };
});
await step("the first card for a new app reads at a glance: its name once, no \"tool\", Preview one press away, then one yes opens it for a colleague", async () => {
  // As the build step leaves it: staged page and a "Would this help?" card for Sam.
  const d = path.join(dataDir, "company/apps/roster");
  fs.mkdirSync(path.join(d, "tables"), { recursive: true });
  fs.writeFileSync(path.join(d, "pending.html"), example.replaceAll("Job board", "Crew roster"));
  fs.writeFileSync(path.join(d, "meta.json"), JSON.stringify({ name: "Crew roster", description: "Who works which line", author: ids.sam, version: 0, status: "pending", scope: { rows: "everyone", roles: [] }, pending_scope: { rows: "everyone", roles: [] } }));
  fs.writeFileSync(path.join(d, "tables/jobs.json"), JSON.stringify({ rev: 1, rows: [] }));
  const mine = path.join(dataDir, "people", ids.sam);
  fs.writeFileSync(path.join(mine, "decisions.json"), JSON.stringify({ decisions: [{ id: "d1-roster", ts: Date.now(), kind: "tool_offer", summary: "Would this help? Crew roster", status: "pending", thread_id: "", detail: "Who works which line. Say yes to share it with the company.", severity: "info", app_slug: "roster", tool_name: "Crew roster", description: "Who works which line", preview_url: "/api/company/apps/roster/?draft=1" }] }));
  const sam = await session("sam");
  const card = sam.p.getByRole("region", { name: "Needs your yes" });
  await card.getByText("Who works which line").waitFor({ timeout: 15000 });
  const text = await card.innerText();
  const loadedFirst = await sam.p.locator('iframe[title="Would this help? Crew roster"]').count();
  await card.getByRole("button", { name: "Preview" }).click();
  await sam.p.frameLocator('iframe[title="Would this help? Crew roster"]').getByRole("heading", { name: "Crew roster", level: 1 }).waitFor({ timeout: 15000 });
  await shot(sam.p, "07-first-card");
  await card.getByRole("button", { name: "Yes, use it" }).click();
  await sam.p.waitForTimeout(1500);
  await sam.ctx.close();
  const bob = await session("bob");
  const colleague = await openApp(bob.p, "Crew roster");
  const used = await bob.p.getByRole("button", { name: "Use this" }).count();
  const opened = await colleague.getByRole("heading", { name: "Crew roster", level: 1 }).count();
  await bob.ctx.close();
  return { pass: !/tool/i.test(text) && !/\/api\//.test(text) && (text.match(/Crew roster/g) || []).length === 1 && loadedFirst === 0 && used === 0 && opened === 1, detail: JSON.stringify({ text: text.slice(0, 200), loadedFirst, used }) };
});
await step("nothing in the browser console or the network went wrong", async () => ({ pass: errs.filter((e) => !/probe|job-board\/t\/jobs|api\/decisions|api\/brief|Refused to connect|CSP|Content Security/i.test(e)).length === 0, detail: errs.slice(0, 4).join(" | ") }));

await stop();
const bad = checks.filter((c) => !c.pass);
console.log(`\n${checks.length - bad.length}/${checks.length} apps checks pass`);
process.exit(bad.length ? 1 : 0);
