// work.mjs: the employee asks Ergon for each piece of work waiting in the company, and the answers are checked against the facts.
// lab.py device RUN office-manager node work.mjs [NUMBER...]   results land in RUN/work.jsonl, one line per job
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { RUN, BASE, company, sleep } from "./office.mjs";

const { request } = createRequire(new URL("../../frontend/package.json", import.meta.url))("playwright-core");
const http = await request.newContext({ baseURL: BASE, ignoreHTTPSErrors: true, timeout: 1200000, extraHTTPHeaders: { Origin: BASE } });
const api = async (method, url, data) => {
  const r = await http.fetch(url, { method, data }).catch((e) => e);
  if (r instanceof Error) return { status: 0, text: r.message.split("\n")[0] };
  const t = await r.text();
  try { return { ...JSON.parse(t), status: r.status() }; } catch { return { status: r.status(), text: t }; }
};
// The sign-in from the newest invitation in the employee's mailbox.
const [, username, password] = [...fs.readFileSync(path.join(RUN, "m365.json"), "utf8").matchAll(/Username: (.+?)\\nPassword: (.+?)\\n/g)].at(-1);
for (let n = 0, hi; (hi = await api("POST", "/api/auth/login", { username, password })).status !== 200; await sleep(2000)) {
  if (++n > 20) throw new Error(`sign-in: ${JSON.stringify(hi)}`); // refused until the private network is up
}
// Their Microsoft account, connected the way the sign-in page does it.
{
  const go = await api("POST", "/api/plugins/oauth/start", { provider: "microsoft", return_to: "/" });
  const me = company.people.find((p) => p.email === company.me);
  const r = await http.post(go.authorization_url, { form: { loginfmt: me.email, passwd: me.m365_password } });
  if (!r.url().includes("plugin_connected=microsoft")) throw new Error(`Microsoft sign-in ended at ${r.url().split("?")[0]} ${r.status()}`);
}

const months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
/** The ways a person would write a fact. */
const ways = (v) => {
  if (Array.isArray(v)) return v.map(ways).flat();
  if (typeof v === "number") return [[...new Set([String(v), v.toFixed(2), v.toLocaleString("en-US"), v.toLocaleString("en-US", { minimumFractionDigits: 2 })])]];
  const d = /^(\d{4})-(\d\d)-(\d\d)$/.exec(v);
  if (d) return [[v, ...[months[d[2] - 1], months[d[2] - 1].slice(0, 3)].flatMap((m) => [`${m} ${+d[3]}`, `${m}. ${+d[3]}`, `${+d[3]} ${m}`]), `${+d[2]}/${+d[3]}`]];
  return [[v]];
};
const files = async () => Object.fromEntries(((await api("GET", "/api/files")).files ?? []).map((f) => [f.path ?? f.name, JSON.stringify(f)]));

const pick = process.argv.slice(2).map(Number);
for (const [i, job] of company.work.entries()) {
  if (pick.length && !pick.includes(i)) continue;
  const before = await files(), t = Date.now();
  let r = await api("POST", "/api/chat", { thread_id: "", message: job.ask, utc_offset_minutes: -new Date().getTimezoneOffset() });
  // The connection broke (the lab breaks things on purpose): the person waits and looks at the same chat again.
  for (let n = 0; [0, 502, 503, 504].includes(r.status) && n < 60; n++) {
    await sleep(10000);
    const list = await api("GET", "/api/threads");
    const mine = list.threads?.find((x) => (x.title ?? "").startsWith(job.ask.slice(0, 20)));
    const seen = mine && await api("GET", `/api/threads/${mine.id}`);
    const end = seen?.messages?.findLast((m) => ["user", "assistant", "error"].includes(m.role))?.role;
    if (end && end !== "user") r = { ...seen, broke: r.text, status: end === "error" ? 500 : 200 };
    else if (n === 59) r.messages = seen?.messages;
  }
  const secs = Math.round((Date.now() - t) / 1000);
  const last = r.messages?.findLast((m) => ["assistant", "error"].includes(m.role));
  // What Ergon itself added under the answer; the person reads it too.
  const notes = last ? r.messages.slice(r.messages.indexOf(last) + 1).map((m) => m.content) : [];
  const made = Object.entries(await files()).filter(([p, v]) => before[p] !== v && !p.startsWith("From my computer/")).map(([p]) => p);
  let all = last?.content ?? JSON.stringify(r);
  for (const p of made) all += "\n" + JSON.stringify(await api("GET", `/api/files/content?path=${encodeURIComponent(p)}`));
  const said = all.toLowerCase().replace(/(\d):00\b/g, "$1");
  // A sentence may be reworded, so most of its longer words are enough.
  const told = (x) => {
    const words = x.toLowerCase().match(/[a-z]{4,}/g) ?? [];
    return said.includes(x.toLowerCase()) || (words.length > 3 && words.filter((w) => said.includes(w)).length >= words.length * 0.6);
  };
  const missing = Object.entries(job.facts).flatMap(([k, v]) => ways(v).filter((w) => !w.some(told)).map((w) => `${k}: ${w[0]}`));
  const steps = r.messages?.filter((m) => m.role === "step").length;
  const row = { job: i, title: job.title, status: r.status, secs, steps, broke: r.broke, made, missing, notes, answer: last?.content ?? r };
  fs.appendFileSync(path.join(RUN, "work.jsonl"), JSON.stringify(row) + "\n");
  console.log(`${r.status === 200 && !missing.length ? "OK  " : "LOOK"} ${i} ${job.title} | ${secs}s ${steps} steps | made ${made.join(", ") || "nothing"}${missing.length ? " | not found: " + missing.join("; ") : ""}`);
}
process.exit(0);
