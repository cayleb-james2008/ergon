// admin.mjs: the office manager gets the company ready on the box, then invites one employee by mail.
// lab.py device RUN office-manager node admin.mjs: a computer on the company's private network, joined with the code the installer printed.
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { chromium, CHROME, RUN, SHOTS, BASE, company, control } from "./office.mjs";

const log = fs.readFileSync(path.join(RUN, "install.log"), "utf8");
const inside = JSON.parse(Buffer.from((process.argv[2] || log).match(/ergonpair1\.(\S+)/)[1], "base64url")); // or a newer code as the argument
const ts = (...a) => execFileSync("tailscale", [`--socket=${process.env.LAB_SOCK}`, ...a], { encoding: "utf8" });
if (JSON.parse(ts("status", "--json")).BackendState !== "Running") ts("up", `--login-server=${inside.net.server}`, `--auth-key=${inside.net.key}`, "--hostname=office-manager", "--timeout=60s");
const b = await chromium.launch({ executablePath: CHROME });
const p = await (await b.newContext({ viewport: { width: 1440, height: 900 }, ignoreHTTPSErrors: true })).newPage();
await p.goto(BASE + "/manage");
await p.fill("#auth-user", "admin");
await p.fill("#auth-pass", log.match(/sign in as admin, password: (\S+)/)[1]);
await p.keyboard.press("Enter");
await p.locator("#auth-user").waitFor({ state: "detached" });

const api = async (url, method, body) => {
  const r = await p.evaluate(async ([url, method, body]) => { const r = await fetch(url, { method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }); return [r.status, await r.text()]; }, [url, method, body]);
  if (r[0] >= 300) throw new Error(`${url}: ${r}`);
  return JSON.parse(r[1]);
};
// Company settings: the model (the lab's world answers for the provider) and the Microsoft 365 app registration.
await api("/api/config", "POST", { model_base_url: "https://opencode.ai/zen/go/v1", model_id: company.model || "deepseek-v4.1-flash", api_key: "lab-" + company.m365.client_id });
await api("/api/plugins/oauth/apps", "PUT", { provider: "microsoft", client_id: company.m365.client_id, client_secret: company.m365.client_secret, tenant: company.m365.tenant });

// People: everyone in one go, the way the page offers it.
const me = company.people.find((x) => x.email === company.me), boss = company.people.find((x) => x.title === "Office manager");
await p.getByRole("button", { name: /^People/ }).or(p.getByRole("link", { name: /^People/ })).first().click();
const manage = async (what) => {
  await p.getByRole("button", { name: `Manage ${me.name}` }).click();
  await p.getByRole("button", { name: `${what} for ${me.name}` }).click();
};
await p.getByRole("button", { name: "Manage admin" }).waitFor();
if (!(await p.getByText("has not signed in yet").count())) {
  await p.locator("#people-lines").fill(company.people.map((x) => `${x.name}, ${x.email}`).join("\n"));
  await p.getByRole("button", { name: /^Review/ }).click();
  await p.getByRole("button", { name: "Yes, do it" }).click({ timeout: 60000 });
}
let pass = p.locator("tr", { hasText: me.email }).locator("td").nth(2);
if (!(await pass.waitFor({ timeout: 60000 }).then(() => 1, () => 0))) {
  await manage("Set a new password");
  await pass.waitFor();
}
pass = await pass.innerText();
await p.screenshot({ path: path.join(SHOTS, "people.png"), fullPage: true });
await manage("Add a device");
await p.getByRole("button", { name: "Make a code" }).click();
const code = await p.getByLabel(`Computer code for ${me.name}`).inputValue();
await p.screenshot({ path: path.join(SHOTS, "add-device.png") });
const first = (x) => x.name.split(" ")[0];
await control("/mail", { from: boss.email, from_name: boss.name, to: [me.email], subject: "Your new assistant, Ergon", body: `Hi ${first(me)},

We are starting with Ergon, an assistant that helps with mail, quotes, files and your calendar. You are one of the first to get it. It takes about five minutes to set up on your computer:

1. Download and open https://mail.${company.zone}/files/Ergon-Setup.exe
2. Paste this code and press Install. It works once, today only:

${code}

3. Sign in with
Username: ${me.email}
Password: ${pass}

Try it on your real work and tell me what you think.

${first(boss)}` });
console.log(`${me.name} is invited`);
await b.close();
process.exit(0);
