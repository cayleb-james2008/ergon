// switch.mjs: the spinner and Stop belong to the chat that is working, also after walking to another chat and back.
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
const { BASE, stop, checks, step, open, shot } = await company("switch", "slow-model.mjs");
try {
  const { p } = await open();
  await p.goto(BASE);
  await p.waitForSelector("#auth-display", { timeout: 15000 });
  await p.fill("#auth-display", "Dana Whitfield"); await p.fill("#auth-user", "dana"); await p.fill("#auth-pass", "Oakline-Owner-2026!");
  await p.getByRole("button", { name: "Create workspace" }).click();
  await p.waitForSelector("#manage-app-view", { timeout: 15000 });
  await p.getByRole("button", { name: "My desk" }).first().click(); await p.waitForTimeout(1200);
  await p.getByRole("button", { name: "Chat", exact: true }).first().click();
  const side = (name) => p.getByRole("button", { name }).filter({ visible: true }).first();
  const stopBtn = p.getByRole("button", { name: "Stop", exact: true });
  const list = p.getByRole("button", { name: "Show your chats" }).first();
  if ((await list.count()) && (await list.getAttribute("aria-expanded")) === "false") { await list.click(); await p.waitForTimeout(500); }
  await p.locator("#composer-input").fill("What meetings do I have");
  await p.locator("#composer-input").press("Enter");
  await stopBtn.first().waitFor({ timeout: 10000 });
  await side("New chat").click(); await p.waitForTimeout(1000); // walk off while the main chat is working
  await step("another chat is free to type in while the first one works", async () => (await stopBtn.count()) === 0);
  await side("Main chat").click(); await p.waitForTimeout(1000);
  await step("back in the working chat, Stop is there", async () => (await stopBtn.count()) > 0);
  await side("New chat").click();
  await p.waitForTimeout(14000); // the run ends while nobody is looking at its chat
  await side("Main chat").click(); await p.waitForTimeout(1500);
  await shot(p, "back");
  const chat = await p.locator("#chat-spine-view").innerText();
  await step("it shows the answer and no spinner left behind", async () => ({
    pass: chat.includes("Nothing is on your calendar") && (await stopBtn.count()) === 0,
    detail: chat.replace(/\s+/g, " ").slice(0, 200),
  }));
} finally { await stop(); }
report("switch", checks);
