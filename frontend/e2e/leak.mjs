// leak.mjs: the owner chats, signs out, and the next person on the same PC must find nothing of it.
import { signIns } from "./sheet.mjs";
import { report } from "./fixture.mjs";
import { company } from "./company.mjs";
const { BASE, stop, checks, step, open, shot } = await company("leak");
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
  const marcus = sheet.find((r) => r[1].startsWith("marcus"));
  await p.getByRole("button", { name: "My desk" }).first().click(); await p.waitForTimeout(1200); await p.getByRole("button", { name: "Chat", exact: true }).first().click();
  await p.locator("#composer-input").waitFor({ timeout: 15000 });
  await p.getByRole("button", { name: "New chat", exact: true }).first().click(); await p.waitForTimeout(800);
  await p.locator("#composer-input").fill("Private note about the payroll review");
  await p.locator("#composer-input").press("Enter");
  await p.getByText(/Private note about/).first().waitFor({ timeout: 15000 });
  await p.waitForTimeout(2500);
  await shot(p, "b-owner-chat");
  await p.getByRole("button", { name: /Settings/ }).first().click();
  for (const _ of [0, 1]) await p.getByRole("button", { name: "Sign out" }).last().click();
  await p.waitForSelector("#auth-user", { timeout: 15000 });
  await p.fill("#auth-user", marcus[1]); await p.fill("#auth-pass", marcus[2]);
  await p.getByRole("button", { name: "Sign in", exact: true }).click();
  await p.waitForSelector("#today-view h1", { timeout: 15000 }).catch(() => {});
  await p.waitForTimeout(1500);
  await shot(p, "c-marcus-first-screen");
  const leak = /Private note|payroll|Dana/;
  const seen = {};
  seen.first = (await p.locator("body").innerText());
  for (const n of ["Chat", "Today"]) { await p.getByRole("button", { name: n, exact: true }).first().click().catch(() => {}); await p.waitForTimeout(800); seen[n] = await p.locator("body").innerText(); }
  await step("after the owner signs out, the next person finds nothing of the owner's chat or name", async () => {
    const hit = Object.entries(seen).filter(([, t]) => leak.test(t)).map(([k, t]) => k + ":" + t.match(leak)[0]);
    return { pass: hit.length === 0, detail: hit.join(", ") };
  });
} finally { await stop(); }
report("leak", checks);
