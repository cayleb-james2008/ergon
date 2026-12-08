// Company sign-in proved against a REAL Keycloak (Docker) and the real Ergon binary, driven in a real browser:
// the person's own click, the provider's own page, its one-time-code step, and what Ergon does afterwards.
//
//   scripts/sso-proof/run.sh            (starts Keycloak, builds nothing, runs this, writes evidence/company-sign-in/)
//
// Needs: the Keycloak container from run.sh on KC_URL, `ergon` at ERGON_BIN, node + playwright (NODE_PATH).
import fs from "node:fs";
import path from "node:path";
import { KC, OUT, checks, kc, launch, me, ok, shot, signIn, sleep, startErgon, totp } from "./lib.mjs";

const RECHECK_SECS = 3;
const ergon = await startErgon();
const { base: BASE, api } = ergon;
const stop = ergon.stop;

// The company's Ergon: the first administrator is Rita, whose company email is alice@acme.test.
const setup = await api("POST", "/api/auth/setup", { username: "rita", password: "Rita-local-pass-1", display_name: "Rita Root", email: "alice@acme.test" });
const admin = setup.cookie;
const cfg = await api("PUT", "/api/auth/oidc/config", {
  enabled: true, issuer: `${KC}/realms/acme`, client_id: "ergon", client_secret: "ergon-proof-secret",
  role_claim: "groups", role_map: { "ergon-admins": "admin", "ergon-office": "office" },
  auto_provision: true, allowed_email_domains: ["acme.test"],
}, admin);
ok("Ergon takes the company provider's settings", cfg.status === 200 && cfg.body.configured === true, JSON.stringify({ issuer: cfg.body.issuer, role_map: cfg.body.role_map }));

const browser = await launch();

// 1. The sign-in page offers the company button, with the password form one click behind it.
{
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 760 } });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/`);
  await page.getByRole("button", { name: "Sign in with your company account" }).waitFor({ timeout: 15000 });
  const formHidden = await page.locator("form").first().isHidden();
  ok("The sign-in page shows the company button and keeps the password form behind a link", formHidden && (await page.getByText("Use a username and password instead").count()) === 1);
  await shot(page, "01-sign-in-page");
  await ctx.close();
}

// 2. The provider's own page and its one-time code: a wrong code gets nowhere, the right one gets in.
{
  const ctx = await browser.newContext({ viewport: { width: 1100, height: 760 } });
  const page = await ctx.newPage();
  await page.goto(`${BASE}/`);
  await page.getByRole("button", { name: "Sign in with your company account" }).click();
  await page.waitForURL(`${KC}/**`, { timeout: 15000 });
  await shot(page, "02-provider-sign-in-page");
  await page.fill("#username", "alice");
  await page.fill("#password", "alice-pass");
  await page.click("#kc-login");
  await page.locator("#otp").waitFor({ timeout: 10000 });
  await shot(page, "03-provider-asks-for-a-code");
  const wrong = totp(0) === "000000" ? "111111" : "000000";
  await page.fill("#otp", wrong);
  await page.click("#kc-login");
  await page.getByText("Invalid authenticator code").waitFor({ timeout: 10000 });
  await shot(page, "04-wrong-code-gets-nowhere");
  ok("MFA: the provider will not let a wrong one-time code through, and Ergon has no session", page.url().startsWith(KC) && (await me(page).catch(() => ({ authenticated: false }))).authenticated !== true);
  await page.fill("#otp", totp(0));
  await page.click("#kc-login");
  await page.waitForURL(`${BASE}/**`, { timeout: 15000 });
  await sleep(1500);
  const who = await me(page);
  await shot(page, "05-alice-signed-in");
  ok("The right code signs the person in, as an administrator by the provider's group", who.authenticated === true && who.user.role === "admin" && who.user.auth_method === "oidc", JSON.stringify({ role: who.user?.role, method: who.user?.auth_method }));
  ok("Rita's existing account was matched by her confirmed company email (no second account)", who.user?.username === "rita" && who.user?.display_name === "Rita Root", who.user?.username);
  const pw = await api("POST", "/api/auth/login", { username: "rita", password: "Rita-local-pass-1" });
  ok("Her old password no longer works once she signs in through the company", pw.status === 401, `status ${pw.status}`);
  await ctx.close();
}

// 3. Roles follow the provider's groups, new people get accounts on first sign-in, and a promotion follows.
{
  const o = await signIn(browser, BASE, "olivia", "olivia-pass", { otpSteps: 0 });
  const wo = await me(o.page);
  ok("A person in the office group signs in with the office role and a new account", wo.user?.role === "office" && o.askedForCode, JSON.stringify({ role: wo.user?.role, username: wo.user?.username }));
  await o.ctx.close();
  const m = await signIn(browser, BASE, "mike", "mike-pass", { otpSteps: 0 });
  const wm = await me(m.page);
  ok("A person in no group signs in as a team member", wm.user?.role === "member", wm.user?.role);
  await m.ctx.close();
  const users = await kc("GET", "/users?username=mike&exact=true");
  const groups = await kc("GET", "/groups?search=ergon-office");
  await kc("PUT", `/users/${users[0].id}/groups/${groups[0].id}`);
  const m2 = await signIn(browser, BASE, "mike", "mike-pass", { otpSteps: 1, shots: "" });
  const wm2 = await me(m2.page);
  ok("Added to the office group at the provider, the next sign-in follows", wm2.user?.role === "office", wm2.user?.role);
  await m2.ctx.close();
}

// 4. An email the provider has not confirmed never gets in.
{
  const u = await signIn(browser, BASE, "ursula", "ursula-pass", { otpSteps: 0 });
  await u.page.waitForURL(`${BASE}/**`, { timeout: 15000 });
  await u.page.getByText("not confirmed").waitFor({ timeout: 10000 });
  await shot(u.page, "06-unconfirmed-email-refused");
  const w = await me(u.page);
  ok("An unconfirmed email is refused with a plain sentence on Ergon's sign-in page", w.authenticated !== true);
  const people = await api("GET", "/api/auth/users", null, admin);
  ok("And no account was made for it", !people.body.users.some((x) => x.email === "ursula@acme.test"));
  await u.ctx.close();
}

// 5. A leaver: turned off at the provider, signed out of Ergon within the check interval.
{
  const l = await signIn(browser, BASE, "leo", "leo-pass", { otpSteps: 0 });
  const w1 = await me(l.page);
  ok("Leo signs in", w1.authenticated === true && w1.user.username.startsWith("leo"));
  await shot(l.page, "07-leo-signed-in");
  const [leo] = await kc("GET", "/users?username=leo&exact=true");
  const t0 = Date.now();
  await kc("PUT", `/users/${leo.id}`, { ...leo, enabled: false });
  let gone = false;
  while (Date.now() - t0 < 60000) {
    if ((await me(l.page)).authenticated !== true) {
      gone = true;
      break;
    }
    await sleep(500);
  }
  const secs = ((Date.now() - t0) / 1000).toFixed(1);
  ok(`Leo is signed out of Ergon after being turned off at the provider (${secs} s with a ${RECHECK_SECS} s check; 5 minutes by default)`, gone, `${secs}s`);
  await l.page.reload();
  await l.page.getByRole("button", { name: "Sign in with your company account" }).waitFor({ timeout: 15000 });
  await shot(l.page, "08-leo-signed-out");
  await l.page.getByRole("button", { name: "Sign in with your company account" }).click();
  await l.page.waitForURL(`${KC}/**`, { timeout: 15000 });
  await l.page.fill("#username", "leo");
  await l.page.fill("#password", "leo-pass");
  await l.page.click("#kc-login");
  await l.page.getByText(/disabled/i).waitFor({ timeout: 10000 });
  await shot(l.page, "09-provider-refuses-leo");
  ok("The provider will not sign Leo in again", true);
  await l.ctx.close();
}

await browser.close();
stop();
const failed = checks.filter((c) => !c.pass);
fs.writeFileSync(path.join(OUT, "results.json"), JSON.stringify({ keycloak: "26.4.7 (docker.io/keycloak/keycloak:26.4)", checks }, null, 2));
console.log(`\n${checks.length - failed.length}/${checks.length} checks passed`);
fs.copyFileSync(ergon.logFile, path.join(OUT, "ergon-server.log"));
process.exit(failed.length ? 1 : 0);
