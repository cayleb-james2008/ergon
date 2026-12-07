// voicecall.mjs: `node e2e/voicecall.mjs`. A call with a fake microphone playing "What kind of jobs are on hold?".
// Only the speech engine (/api/voice/*) is a stand-in; the chat, the pill and the audio capture are the real app.
import { start, stop, launch } from "./fixture.mjs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const wav = path.join(path.dirname(fileURLToPath(import.meta.url)), "fixtures/jobs-on-hold.wav");
const url = await start({ fresh: true });
const b = await launch({ args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", `--use-file-for-fake-audio-capture=${wav}`] });
const p = await (await b.newContext({ viewport: { width: 1440, height: 900 }, permissions: ["microphone"] })).newPage();
const said = [], tts = [], checks = [];
const ok = (name, pass, detail = "") => { checks.push(pass); console.log((pass ? "PASS " : "FAIL ") + name + (detail ? "  " + detail : "")); };
const json = (route, body) => route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(body) });
// 0.3 s of silence as a real WAV file, so the page can really play it.
const silentWav = Buffer.concat([Buffer.from("UklGRiQlAABXQVZFZm10IBAAAAABAAEAgD4AAAB9AAACABAAZGF0YQAlAAA=", "base64"), Buffer.alloc(9600)]);
await p.route("**/api/voice/status", async (r) => {
  const real = await (await r.fetch()).json();
  json(r, { ...real, ok: true, state: "ready", installed: true });
});
await p.route("**/api/voice/turn-check", (r) => json(r, { ok: true, complete: true }));
// The stand-in only "hears" a clip that really holds sound, so a silent recording fails the test.
await p.route("**/api/voice/stt", (r) => {
  const pcm = (r.request().postDataBuffer() || Buffer.alloc(44)).subarray(44);
  let peak = 0; for (let i = 0; i + 1 < pcm.length; i += 2) peak = Math.max(peak, Math.abs(pcm.readInt16LE(i)));
  said.push(peak);
  // First a clip with no speech in it, then the stray word a quiet room produces: neither was said to anyone.
  if (said.length === 1) return json(r, { ok: true, text: "", speech: false, latency_ms: 1, model: "stand-in" });
  if (said.length === 2) return json(r, { ok: true, text: "I'm", speech: true, latency_ms: 1, model: "stand-in" });
  json(r, { ok: true, text: peak > 500 ? "What kind of jobs are on hold?" : "", speech: true, latency_ms: 1, model: "stand-in" });
});
await p.route("**/api/voice/tts", (r) => { tts.push(r.request().postData()); r.fulfill({ status: 200, contentType: "audio/wav", body: silentWav }); });

await p.addInitScript(() => {
  new MutationObserver(() => { if (document.body?.innerText.includes("didn't catch that")) window.__nudged = true; }).observe(document, { subtree: true, childList: true, characterData: true });
  window.__played = 0;
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function (...a) { return play.apply(this, a).then((r) => { window.__played++; return r; }); };
});
const blocked = [];
p.on("console", (m) => { if (/Content Security Policy/i.test(m.text())) blocked.push(m.text().slice(0, 120)); });
await p.goto(url);
await p.getByRole("button", { name: "Chat", exact: true }).or(p.getByRole("link", { name: "Chat", exact: true })).first().click();
await p.locator("[data-voice-call-trigger]").first().click();
await p.locator("[data-voice-call-active]").waitFor({ timeout: 8000 });
ok("the call starts with no 'permission denied'", true);
await p.getByText("What kind of jobs are on hold?").first().waitFor({ timeout: 40000 }).then(() => ok("what was said lands in the main chat", true), () => ok("what was said lands in the main chat", false));
ok("noise and a stray word are left alone", said.length >= 3 && !(await p.evaluate(() => window.__nudged)) && !/^I'm$/m.test(await p.locator("#chat-spine-view").innerText()), `clips heard=${said.length}`);
await p.getByText("Library", { exact: true }).first().click();
ok("the pill stays while the rest of the app is used", await p.locator("[data-voice-call-active]").isVisible());
await p.waitForTimeout(6000);
await p.getByRole("button", { name: "Chat", exact: true }).or(p.getByRole("link", { name: "Chat", exact: true })).first().click();
await p.waitForTimeout(500);
console.log("chat:", (await p.locator("#chat-spine-view").innerText()).slice(-300).replace(/\n/g, " | "));
ok("the microphone audio sent for hearing holds real sound", said.some((x) => x > 500), `peaks=${said.join(",")}`);
ok("the spoken answer really plays (nothing blocked by the page rules)", (await p.evaluate(() => window.__played)) > 0 && !blocked.length, `plays=${await p.evaluate(() => window.__played)} ${blocked[0] || ""}`);
ok("the agent's answer is read aloud", tts.length > 0, `speech requests=${tts.length} first=${(tts[0] || "").slice(0, 80)}`);
await p.screenshot({ path: "/tmp/mic/call-chat.png" });
await p.getByRole("button", { name: "End call" }).click();
ok("ending the call brings back the Call button", await p.locator("[data-voice-call-trigger]").first().isVisible());
await b.close(); await stop();
process.exit(checks.every(Boolean) ? 0 : 1);
