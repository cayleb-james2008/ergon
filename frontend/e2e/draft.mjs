// draft.mjs: a made-up first reply is shown while it streams, then turned down; it must not stay on screen while the AI is busy.
import { signIns } from "./sheet.mjs";
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
const { BASE, stop, checks, step, open, shot } = await company("draft", "draft-model.mjs");
try {
  const { p } = await open();
  await p.goto(BASE);
  await p.waitForSelector("#auth-display", { timeout: 15000 });
  await p.fill("#auth-display", "Dana Whitfield"); await p.fill("#auth-user", "dana"); await p.fill("#auth-pass", "Oakline-Owner-2026!");
  await p.getByRole("button", { name: "Create workspace" }).click();
  await p.waitForSelector("#manage-app-view", { timeout: 15000 });
  await p.locator('nav[aria-label="Management operations"] button').filter({ hasText: "People" }).first().click();
  await p.fill("#people-lines", "Marcus Bell, marcus@oakline.example");
  await p.getByTestId("people-panel").locator("select").last().selectOption({ label: "Account executive" });
  await p.getByRole("button", { name: /^Review/ }).click();
  await p.getByTestId("people-pending").waitFor({ timeout: 15000 });
  await p.getByRole("button", { name: "Yes, do it" }).click();
  await p.getByTestId("people-created").waitFor({ timeout: 15000 });
  const sheet = await signIns(p);
  await shot(p, "a-owner-manage");
  await p.getByRole("button", { name: "My desk" }).first().click(); await p.waitForTimeout(1200);
  await p.getByRole("button", { name: "Chat", exact: true }).first().click();
  await p.locator("#composer-input").fill("List our vendor rates");
  await p.locator("#composer-input").press("Enter");
  const seen = [];
  let flash = false;
  for (let t = 0; t < 140; t++) {
    await p.waitForTimeout(100);
    const text = await p.locator("#chat-spine-view").innerText();
    if (/Acme|Corner Metals|12\.40/.test(text) && !flash) { flash = true; console.log("FLASH at", t * 100, "ms:", text.replace(/\s+/g, " ").slice(0, 300)); await shot(p, "flash"); }
    if (t % 10 === 9) seen.push(/Acme/.test(text));
    if (t === 49) await shot(p, "busy-wait");
  }
  await step("a made-up reply that was turned down is gone from the screen while the AI is busy", async () => {
    const late = seen.slice(4, 8);
    return { pass: late.every((x) => !x) && !flash, detail: (flash ? "flashed on screen; " : "") + "Acme on screen by second: " + seen.map((x) => (x ? "1" : "0")).join("") };
  });
  await step("the honest answer arrives in its place", async () => {
    await p.getByText(/could not find any vendor rates/).first().waitFor({ timeout: 40000 });
    await shot(p, "final");
    return !(await p.locator("#chat-spine-view").innerText()).includes("Acme");
  });
} finally { await stop(); }
report("draft", checks);
