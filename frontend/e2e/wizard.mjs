// wizard.mjs: the Windows setup window's own page, told what the installer tells it when it finishes.
import { launch, report, ROOT } from "./fixture.mjs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const browser = await launch();
const page = await browser.newPage({ viewport: { width: 640, height: 660 } });
const finish = async (connected) => {
  await page.goto(pathToFileURL(path.join(ROOT, "windows-installer/src/wizard.html")).href);
  await page.evaluate((connected) => {
    document.getElementById("progressBox").style.display = "flex";
    window.onSetupEvent({ type: "done", mode: "install", edition: "employee", connected });
  }, connected);
  return page.locator("#progressBox").innerText();
};
const checks = [];
try {
  const joined = await finish(true);
  checks.push({ pass: /Ergon is ready/.test(joined) && !/not connected/i.test(joined) });
  // An empty code box still installs; the window must not call that "ready".
  const alone = await finish(false);
  checks.push({ pass: /not connected to your company/i.test(alone) && !/Ergon is ready/.test(alone) && /code/i.test(alone) });
} finally {
  await browser.close();
}
report("wizard", checks);
