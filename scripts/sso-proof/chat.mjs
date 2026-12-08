// An administrator sets up company sign-in by TALKING to the agent, and it then works against a real Keycloak.
//
//   node scripts/sso-proof/chat.mjs --key-file PATH [--reps 3]     the real AI (DeepSeek V4.1 Flash via OpenCode)
//   node scripts/sso-proof/chat.mjs --scripted                      a scripted stand-in model: plumbing only, not proof
//
// Each repetition is a fresh Ergon: the admin asks, gets the setup steps, comes back with the three values
// from the provider, the agent parks one approval card, the admin says yes, and two people sign in through
// Keycloak's own pages (one-time code and all). Run it through scripts/sso-proof/run.sh's Keycloak.
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { KC, OUT, checks, launch, me, ok, signIn, startErgon } from "./lib.mjs";

const arg = (n) => process.argv.includes(n) && process.argv[process.argv.indexOf(n) + 1];
const SCRIPTED = process.argv.includes("--scripted");
const REPS = Number(arg("--reps") || 3);
const MODEL = arg("--model") || "deepseek-v4.1-flash";
const BASE_URL = arg("--base-url") || "https://opencode.ai/inference/go/openai/v1";
const key = SCRIPTED ? "stub" : fs.readFileSync(arg("--key-file"), "utf8").trim();

const ASK1 = "I want everyone here to sign in with our company accounts instead of separate passwords. We use Keycloak. How do I set that up?";
const ASK2 = `Okay, I did that in Keycloak. The realm address is ${KC}/realms/acme, the client ID is ergon and the client secret is ergon-proof-secret. People in the group ergon-admins should be administrators and people in ergon-office should be office and billing. Anyone with an @acme.test email can get an account the first time they sign in.`;
const NUDGE = "Yes, that is everything you need. Please go ahead.";

// A stand-in model for checking the plumbing without the real AI: it says what a good agent would do.
function scriptedModel() {
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      const msgs = JSON.parse(body).messages || [];
      const text = (m) => (typeof m.content === "string" ? m.content : JSON.stringify(m.content));
      if (process.env.DEBUG_MODEL) console.log(msgs.slice(-3).map((m) => `${m.role}: ${text(m).slice(0, 140).replace(/\s+/g, " ")}`).join("\n  "));
      const asked = text([...msgs].reverse().find((m) => m.role === "user" && text(m).includes("realm address")) || { content: "" });
      let reply;
      if (body.includes("waiting for your approval")) reply = { done: true, summary: "I asked for your yes on one card." };
      else if (body.includes("Company sign-in is off now")) reply = { done: true, summary: "Steps: register /api/auth/oidc/callback as the return address in Keycloak, then send me the realm address, client ID and secret." };
      else if (asked) reply = { tool: "request_it_change", args: { kind: "sign_in", provider: "keycloak", issuer: `${KC}/realms/acme`, client_id: "ergon", client_secret: "ergon-proof-secret", roles: { "ergon-admins": "admin", "ergon-office": "office" }, create_accounts: true, domains: ["acme.test"] } };
      else reply = { tool: "request_it_change", args: { kind: "sign_in_guide", provider: "keycloak" } };
      const payload = JSON.stringify({ model: "stub", choices: [{ index: 0, message: { role: "assistant", content: JSON.stringify(reply) }, finish_reason: "stop" }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } });
      res.writeHead(200, { "content-type": "application/json" });
      res.end(payload);
    });
  });
  return new Promise((r) => server.listen(0, "127.0.0.1", () => r({ url: `http://127.0.0.1:${server.address().port}/v1`, close: () => server.close() })));
}

const results = [];
const stand = SCRIPTED ? await scriptedModel() : null;
const browser = await launch();
for (let rep = 1; rep <= REPS; rep++) {
  const t0 = Date.now();
  const ergon = await startErgon({
    ERGON_MODEL_BASE_URL: stand ? stand.url : BASE_URL,
    ERGON_MODEL_ID: MODEL,
    ERGON_MODEL_API_KEY: key,
    ERGON_NO_AUTO_MODEL: "1",
    ERGON_LOG_STDERR: "0",
  });
  const { api } = ergon;
  const r = { rep, steps: {} };
  const step = (name, pass, detail = "") => {
    r.steps[name] = Boolean(pass);
    ok(`rep ${rep}: ${name}`, pass, detail);
  };
  try {
    const setup = await api("POST", "/api/auth/setup", { username: "rita", password: "Rita-local-pass-1", display_name: "Rita Root", email: "alice@acme.test" });
    const admin = setup.cookie;
    const chat = async (message) => {
      const c = await api("POST", "/api/chat", { message, thread_id: "main" }, admin);
      const said = [...(c.body.messages || [])].reverse().find((m) => m.role === "assistant");
      return String(said?.content || JSON.stringify(c.body).slice(0, 400));
    };
    const pending = async () => ((await api("GET", "/api/decisions", null, admin)).body.decisions || []).filter((d) => d.kind === "it_change" && d.status === "pending");

    const said1 = await chat(ASK1);
    step("the agent gives the setup steps (return address and what to send back)", said1.includes("/api/auth/oidc/callback") && /secret/i.test(said1), said1.replace(/\s+/g, " ").slice(0, 160));

    let said2 = await chat(ASK2);
    let nudges = 0;
    while (!(await pending()).length && nudges < 2) {
      nudges++;
      said2 = await chat(NUDGE);
    }
    const card = (await pending())[0];
    step("one approval card is waiting", Boolean(card), `${nudges} extra nudge(s)`);
    const body = JSON.stringify(card || {});
    const p = card?.payload || {};
    step("the card holds the right provider, client, roles and account rule", p.issuer === `${KC}/realms/acme` && p.client_id === "ergon" && p.roles?.["ergon-admins"] === "admin" && p.roles?.["ergon-office"] === "office" && p.create_accounts === true && (p.domains || []).includes("acme.test"), JSON.stringify({ issuer: p.issuer, client_id: p.client_id, roles: p.roles, domains: p.domains }));
    step("the secret is not on the card", !body.includes("ergon-proof-secret") && p.has_secret === true);
    step("nothing is on until the yes", (await api("GET", "/api/auth/oidc/config", null, admin)).body.enabled === false);

    const yes = await api("POST", `/api/decisions/${card.id}/approve`, null, admin);
    step("one yes turns it on", yes.status === 200 && JSON.stringify(yes.body).includes("Done."), JSON.stringify(yes.body).slice(0, 120));
    const cfg = (await api("GET", "/api/auth/oidc/config", null, admin)).body;
    step("the saved settings are the ones asked for", cfg.configured === true && cfg.has_client_secret === true && cfg.role_map?.["ergon-admins"] === "admin" && cfg.auto_provision === true, JSON.stringify({ issuer: cfg.issuer, role_claim: cfg.role_claim }));

    // Rep numbers pick different one-time-code time steps so the provider's replay guard does not refuse a repeat.
    const alice = await signIn(browser, ergon.base, "alice", "alice-pass", { otpSteps: rep % 2 });
    const wa = await me(alice.page);
    step("alice signs in through Keycloak's own pages and is the administrator", wa.authenticated === true && wa.user.role === "admin" && wa.user.username === "rita", JSON.stringify({ role: wa.user?.role, username: wa.user?.username }));
    await alice.ctx.close();
    const olivia = await signIn(browser, ergon.base, "olivia", "olivia-pass", { otpSteps: rep % 2 });
    const wo = await me(olivia.page);
    step("olivia signs in and gets the office role", wo.authenticated === true && wo.user.role === "office", wo.user?.role);
    await olivia.ctx.close();
  } catch (e) {
    step("the run finished without an error", false, String(e).slice(0, 200));
  }
  r.seconds = Math.round((Date.now() - t0) / 1000);
  results.push(r);
  ergon.stop();
}
await browser.close();
stand?.close();
const passed = results.filter((r) => Object.values(r.steps).every(Boolean)).length;
console.log(`\n${passed}/${results.length} repetitions passed every step (${SCRIPTED ? "scripted stand-in model" : MODEL})`);
fs.writeFileSync(path.join(OUT, SCRIPTED ? "chat-setup-scripted.json" : "chat-setup-real-model.json"), JSON.stringify({ model: SCRIPTED ? "scripted stand-in" : MODEL, reps: REPS, passed, results }, null, 2));
process.exit(passed === results.length ? 0 : 1);
