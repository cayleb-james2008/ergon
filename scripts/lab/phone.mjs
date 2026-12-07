// phone.mjs: a phone-sized browser on a lab device, looked at by screenshot and used by touch, never by looking inside the page.
// lab.py phone RUN NAME join [CODE] | goto URL | shot FILE | tap X Y | type TEXT | key NAME | scroll DY | close
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, CHROME, RUN, sleep } from "./office.mjs";

const DIR = process.env.LAB_PHONE, SOCK = path.join(DIR, "phone.sock");
const [cmd, ...args] = process.argv.slice(2);

const ask = (message) => new Promise((resolve, reject) => {
  let said = "";
  const c = net.connect(SOCK, () => c.write(JSON.stringify(message) + "\n"));
  c.on("data", (d) => (said += d)).on("end", () => resolve(said)).on("error", reject);
});

if (cmd === "join") { // onto the company's private network, with the code the box install printed or a newer one
  const code = args[0] || fs.readFileSync(path.join(RUN, "install.log"), "utf8").match(/ergonpair1\S+/)[0];
  const { net: n } = JSON.parse(Buffer.from(code.split(".")[1], "base64url"));
  execFileSync("tailscale", [`--socket=${process.env.LAB_SOCK}`, "up", `--login-server=${n.server}`, `--auth-key=${n.key}`, `--hostname=${path.basename(DIR)}`, "--timeout=60s"], { stdio: "inherit" });
} else if (cmd === "serve") {
  const ctx = await chromium.launchPersistentContext(path.join(DIR, "browser"), { executablePath: CHROME, viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: true, hasTouch: true, ignoreHTTPSErrors: true });
  ctx.on("close", () => process.exit(0)); // stopping the lab closes the browser; without this the server stayed behind
  let page = ctx.pages()[0] || (await ctx.newPage());
  ctx.on("page", (p) => (page = p)); // a link that opens a new tab
  const act = {
    goto: (url) => page.goto(url, { timeout: 60000 }).then(() => page.url()),
    shot: (file) => page.screenshot({ path: file, scale: "css" }).then(() => file), // one pixel in the picture is one tap coordinate
    tap: async (x, y) => { // from picture coordinates: a page not made for phones is shown zoomed out
      const [zoom, left, top] = await page.evaluate(() => [visualViewport.scale, visualViewport.offsetLeft, visualViewport.offsetTop]);
      await page.touchscreen.tap(x / zoom + left, y / zoom + top);
    },
    type: (text) => page.keyboard.type(text, { delay: 15 }),
    key: (name) => page.keyboard.press(name),
    scroll: async (dy) => { await page.mouse.move(195, 422); await page.mouse.wheel(0, Number(dy)); },
    close: () => setTimeout(() => ctx.close().then(() => process.exit(0)), 50),
  };
  fs.rmSync(SOCK, { force: true });
  net.createServer((c) => {
    let heard = "";
    c.on("data", async (d) => {
      heard += d;
      if (!heard.endsWith("\n")) return;
      const [name, ...a] = JSON.parse(heard);
      try { c.end(String((await act[name](...a)) || "ok")); } catch (e) { c.end(`error: ${e.message.split("\n")[0]}`); }
    });
  }).listen(SOCK);
  fs.writeFileSync(path.join(DIR, "phone.pid"), String(process.pid));
} else {
  const message = [cmd, ...(cmd === "shot" ? [path.resolve(args[0])] : args)];
  let said = await ask(message).catch(() => null);
  if (said === null) { // first use: the browser starts and stays
    spawn(process.execPath, [fileURLToPath(import.meta.url), "serve"], { detached: true, stdio: ["ignore", "ignore", fs.openSync(path.join(DIR, "phone.log"), "a")] }).unref();
    for (let i = 0; said === null && i < 60; i++, await sleep(500)) said = await ask(message).catch(() => null);
  }
  console.log(said ?? `the phone's browser did not start; see ${path.join(DIR, "phone.log")}`);
  process.exit(said === null || said.startsWith("error:") ? 1 : 0);
}
