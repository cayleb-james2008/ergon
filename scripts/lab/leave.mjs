// leave.mjs: the office manager says the employee has left; then nothing of theirs may still get in.
// lab.py device RUN office-manager node leave.mjs
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { chromium, CHROME, RUN, SHOTS, BASE, company } from "./office.mjs";

const log = fs.readFileSync(path.join(RUN, "install.log"), "utf8");
const [, username, password] = [...fs.readFileSync(path.join(RUN, "m365.json"), "utf8").matchAll(/Username: (.+?)\\nPassword: (.+?)\\n/g)].at(-1);
const me = company.people.find((x) => x.email === company.me), next = company.people.find((x) => x.email !== company.me);
const peers = () => Object.values(JSON.parse(execFileSync("tailscale", [`--socket=${process.env.LAB_SOCK}`, "status", "--json"], { encoding: "utf8" })).Peer ?? {}).map((x) => x.HostName);
const wrong = [];
const b = await chromium.launch({ executablePath: CHROME });
const page = async (at) => { const p = await (await b.newContext({ viewport: { width: 1440, height: 900 }, ignoreHTTPSErrors: true })).newPage(); await p.goto(BASE + at); return p; };
const signIn = async (p, u, w) => { await p.fill("#auth-user", u); await p.fill("#auth-pass", w); await p.keyboard.press("Enter"); };

const them = await page("/");
await signIn(them, username, password);
await them.locator("#auth-user").waitFor({ state: "detached" });
if (!peers().some((x) => /PC/.test(x))) wrong.push("their PC was not on the network to begin with");

const p = await page("/manage");
await signIn(p, "admin", log.match(/sign in as admin, password: (\S+)/)[1]);
await p.locator("#auth-user").waitFor({ state: "detached" });
await p.getByRole("button", { name: /^People/ }).or(p.getByRole("link", { name: /^People/ })).first().click();
await p.getByRole("button", { name: `Manage ${me.name}` }).click();
await p.getByRole("button", { name: "Leaving", exact: true }).click();
await p.getByLabel(/Who takes over/).selectOption({ label: next.name });
await p.getByRole("button", { name: "Review", exact: true }).first().click();
await p.getByTestId("people-pending").waitFor();
await p.waitForTimeout(500);
if (!(await p.getByRole("button", { name: "Yes, do it" }).evaluate((el) => el.getBoundingClientRect().bottom <= innerHeight))) wrong.push("the question is off the screen");
await p.screenshot({ path: path.join(SHOTS, "leave-1.png"), fullPage: true });
await p.getByRole("button", { name: "Yes, do it" }).click();
await p.getByTestId("people-pending").waitFor({ state: "detached", timeout: 120000 });
await p.waitForTimeout(2000);
await p.screenshot({ path: path.join(SHOTS, "leave-2.png"), fullPage: true });
wrong.push(...(await p.getByRole("alert").allInnerTexts()));
const open = await them.evaluate(async () => (await fetch("/api/threads")).status);
if (open !== 401) wrong.push(`their open page still answers: ${open}`);
const again = await (await b.newContext({ ignoreHTTPSErrors: true })).request.post(BASE + "/api/auth/login", { data: { username, password }, headers: { Origin: BASE } });
if (again.ok()) wrong.push("they can sign in again");
if (peers().some((x) => /PC/.test(x))) wrong.push("their PC is still on the company network");
if (wrong.length) throw new Error(`${me.name} left, but ${wrong.join("; ")}`);
console.log(`${me.name} left, and nothing of theirs gets in`);
process.exit(0);
