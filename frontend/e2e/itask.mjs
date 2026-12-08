// itask.mjs: an IT-desk request asked in chat shows its own question and checklist, never the tool's internal note.
import { signIns } from "./sheet.mjs";
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
const { BASE, stop, checks, step, open, shot } = await company("itask", "it-model.mjs");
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
  await p.locator("#composer-input").fill("Keep chat for 90 days only");
  await p.locator("#composer-input").press("Enter");
  await p.getByText("Delete old chat?").first().waitFor({ timeout: 20000 }).catch(() => {});
  await p.getByText("Queued behind your yes").first().waitFor({ timeout: 20000 }).catch(() => {});
  await p.waitForTimeout(800);
  await shot(p, "it-ask");
  await step("the IT-desk ask in chat reads clean, with its own question and checklist", async () => {
    const t = await p.locator("#chat-spine-view").innerText();
    const raw = /decision d|taps yes or no|Checklist they see|waiting for your approval/i.exec(t)?.[0];
    return { pass: /Delete old chat\?/.test(t) && /Queued behind your yes/.test(t) && !raw, detail: raw || t.replace(/\s+/g, " ").slice(0, 200) };
  });
  await p.locator("#composer-input").fill("Please run a check on my computer");
  await p.locator("#composer-input").press("Enter");
  await step("a command waits folded behind one click, not spread over the card", async () => {
    const more = p.getByText("Show exactly what will run").first();
    await more.waitFor({ timeout: 20000 });
    const code = p.getByText("python -c import os,glob").first();
    const hidden = !(await code.isVisible());
    await more.click();
    return { pass: hidden && (await code.isVisible()), detail: `hidden first: ${hidden}` };
  });
} finally { await stop(); }
report("itask", checks);
