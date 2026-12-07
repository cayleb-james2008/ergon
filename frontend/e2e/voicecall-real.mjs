// voicecall-real.mjs: a real voice round trip with nothing stubbed: spoken audio in (fake microphone playing
// "Hello, are you there?"), the real speech models, the real AI model, a spoken answer out.
//   ERGON_BIN=path/to/ergon MODEL_KEY_FILE=path/to/key E2E_CHROME=path/to/chrome node e2e/voicecall-real.mjs
// The first run downloads the voice (about 620 MB) into a temporary data folder; set VOICE_DATA to reuse one.
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const here = path.dirname(fileURLToPath(import.meta.url));
const wav = path.join(here, "fixtures/hello-there.wav");
const data = process.env.VOICE_DATA || fs.mkdtempSync(path.join(os.tmpdir(), "ergon-real-voice-"));
const port = 19000 + Math.floor(Math.random() * 900);
const base = `http://127.0.0.1:${port}`;
const app = spawn(process.env.ERGON_BIN, [], {
  env: { ...process.env, ERGON_PORT: String(port), ERGON_DATA_DIR: data, ERGON_MODEL_API_KEY: fs.readFileSync(process.env.MODEL_KEY_FILE, "utf8").trim(), ERGON_MODEL_ID: process.env.MODEL_ID || "hy4-flash", ERGON_UPDATE_MODE: "off", ERGON_NO_OPEN: "1" },
  stdio: "ignore",
});
const checks = [];
const ok = (name, pass, detail = "") => { checks.push(pass); console.log((pass ? "PASS " : "FAIL ") + name + (detail ? "  " + detail : "")); };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const status = async () => (await fetch(`${base}/api/voice/status`).then((r) => r.json()).catch(() => ({})));
let b;
try {
  for (let i = 0; i < 60 && !(await status()).ok; i++) await sleep(1000);
  if (!(await status()).installed) {
    await fetch(`${base}/api/voice/install`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ profile: "standard" }) });
    for (let i = 0; i < 1200; i++) {
      const s = await status();
      if (s.state === "ready" || s.state === "installed") break;
      if (s.state === "error") throw new Error("voice install failed: " + s.progress?.error);
      await sleep(2000);
    }
  }
  b = await chromium.launch({ executablePath: process.env.E2E_CHROME, args: ["--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", `--use-file-for-fake-audio-capture=${wav}`, "--autoplay-policy=no-user-gesture-required"] });
  const p = await (await b.newContext({ viewport: { width: 1440, height: 900 }, permissions: ["microphone"] })).newPage();
  let heard = "", spoken = 0;
  p.on("response", async (r) => {
    if (r.url().endsWith("/api/voice/stt") && !heard) heard = (await r.json().catch(() => ({}))).text || "";
    if (r.url().endsWith("/api/voice/tts") && r.status() === 200) spoken += Number(r.headers()["content-length"] || 0) || (await r.body().then((b) => b.length).catch(() => 0)) || 1;
  });
await p.addInitScript(() => {
    window.__played = 0;
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function (...a) { return play.apply(this, a).then((r) => { window.__played++; return r; }); };
  });
  const blocked = [];
  p.on("console", (m) => { if (/Content Security Policy/i.test(m.text())) blocked.push(m.text().slice(0, 120)); });
    await p.goto(base);
  await p.getByText("Chat", { exact: true }).first().click();
  const before = await p.locator("#chat-spine-view").innerText();
  await p.locator("[data-voice-call-trigger]").first().click();
  await p.locator("[data-voice-call-active]").waitFor({ timeout: 10000 });
  ok("the call starts", true);
  for (let i = 0; i < 120 && !(await p.evaluate(() => window.__played)); i++) await sleep(1000);
  const chat = await p.locator("#chat-spine-view").innerText();
  ok("what was said is written correctly", /hello/i.test(heard) && /there/i.test(heard), JSON.stringify(heard));
  const plain = (t) => t.toLowerCase().replace(/[^a-z0-9 ]/g, "").replace(/\s+/g, " ").trim();
  const at = plain(chat).indexOf(plain(heard));
  ok("it appears in the chat", !!heard && at >= 0, "");
  // The chat must hold something after what was said: the agent's own words (the welcome cards go away once you talk).
  ok("the agent's answer is in the chat", at >= 0 && plain(chat).slice(at + plain(heard).length).length > 20, chat.slice(-160).replace(/\n/g, " | "));
  const played = await p.evaluate(() => window.__played);
  ok("the answer is spoken aloud (real audio returned and played)", spoken > 0 && played > 0 && !blocked.length, `${spoken} bytes, plays=${played} ${blocked[0] || ""}`);
  await p.screenshot({ path: path.join(os.tmpdir(), "voicecall-real.png") });
} catch (e) {
  ok("round trip ran", false, String(e.message || e));
} finally {
  await b?.close();
  app.kill();
}
process.exit(checks.length && checks.every(Boolean) ? 0 : 1);
