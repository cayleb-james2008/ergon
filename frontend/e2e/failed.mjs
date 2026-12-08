// failed.mjs: a run that Ergon itself ended in an error keeps the question on screen and says why, never "check your connection".
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
const { BASE, stop, checks, step, open, shot } = await company("failed", "failed-model.mjs");
try {
  const { p } = await open();
  await p.goto(BASE);
  await p.waitForSelector("#auth-display", { timeout: 15000 });
  await p.fill("#auth-display", "Dana Whitfield"); await p.fill("#auth-user", "dana"); await p.fill("#auth-pass", "Oakline-Owner-2026!");
  await p.getByRole("button", { name: "Create workspace" }).click();
  await p.waitForSelector("#manage-app-view", { timeout: 15000 });
  await p.getByRole("button", { name: "My desk" }).first().click(); await p.waitForTimeout(1200);
  await p.getByRole("button", { name: "Chat", exact: true }).first().click();
  await p.getByRole("button", { name: "New chat", exact: true }).first().click(); await p.waitForTimeout(800); // a chat of its own is not reloaded for free
  // Toasts leave after a few seconds, so everything the page ever says is collected while it runs.
  await p.evaluate(() => { window.__said = ""; new MutationObserver(() => { window.__said += "\n" + document.body.innerText; }).observe(document.body, { subtree: true, childList: true, characterData: true }); });
  await p.locator("#composer-input").fill("List our vendor rates");
  await p.locator("#composer-input").press("Enter");
  await p.getByText(/refused the access key/).first().waitFor({ timeout: 40000 }).catch(() => {});
  await p.waitForTimeout(6000); // the send's own answer is looked up a few seconds after the run ends
  await shot(p, "after");
  const chat = await p.locator("#chat-spine-view").innerText();
  const page = await p.evaluate(() => window.__said);
  await step("a failed run keeps the question and says why, once", async () => ({
    pass: chat.includes("List our vendor rates") && (chat.match(/refused the access key/g) || []).length === 1,
    detail: chat.replace(/\s+/g, " ").slice(0, 200),
  }));
  const box = await p.locator("#composer-input").inputValue();
  await step("the words are back in the box when Ergon asks for a resend", async () => box === "List our vendor rates");
  await step("it does not blame the connection", async () => !/couldn't reach my AI/.test(page));
} finally { await stop(); }
report("failed", checks);
