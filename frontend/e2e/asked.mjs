// asked.mjs: one question raised three ways shows as one card, and answering it leaves one settled card.
import { signIns } from "./sheet.mjs";
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
const { BASE, stop, checks, step, open, shot } = await company("asked", "ask-model.mjs");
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
  await p.locator("#composer-input").fill("Harbor Dental wants 12 task chairs. Ask me whether to send a quote for $4,680.");
  await p.locator("#composer-input").press("Enter");
  await p.waitForTimeout(6000);
  await shot(p, "1-asked");
  const chat = () => p.locator("#chat-spine-view").innerText();
  await step("one question shows as one card in chat", async () => {
    const t = await chat();
    const times = (t.match(/Send Harbor Dental a quote/g) || []).length;
    return { pass: times === 1, detail: `question appears ${times} times: ` + t.replace(/\s+/g, " ").slice(0, 400) };
  });
  await p.getByRole("button", { name: /^Yes/ }).first().click().catch(() => {});
  await p.waitForTimeout(3000);
  await shot(p, "2-answered");
  await step("after the answer the chat has one settled card, no choices left, no bookkeeping lines", async () => {
    const t = await chat();
    const bad = /Checkpoint settled|resuming pipeline|Decision settled|Nothing happens until you say yes/.exec(t)?.[0];
    const stillAsks = await p.getByRole("button", { name: /^(Yes|No)/ }).count();
    return { pass: !bad && stillAsks === 0, detail: `${bad || ""} buttons=${stillAsks}: ` + t.replace(/\s+/g, " ").slice(0, 500) };
  });
} finally { await stop(); }
report("asked", checks);
