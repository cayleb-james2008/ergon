// check.mjs — `npm run check:ui [-- --skip-build --shots --lints]` from frontend/.
import { build, start, stop, results, BASE, E2E, OUT } from "./fixture.mjs";
import { execFileSync } from "node:child_process";
import fs from "node:fs";

const GATE_CHECKS = 72;
// replay.mjs and probe-graph.mjs targeted screens that no longer exist (Today paper, Work graph) and were removed.
// gate.mjs declares every check once (see its header), so the count below is exact.
const EXPECT = { gate: GATE_CHECKS, accounts: 12, workday: 17, leak: 1, draft: 2, itask: 2, failed: 3, switch: 3, asked: 2, fieldday: 10, officeday: 9, wizard: 2, thinking: 9, flat: 4, catalog: 2, cutoff: 5, groups: 6 };
const args = new Set(process.argv.slice(2));
await stop();
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => stop().finally(() => process.exit(130)));
fs.rmSync(OUT, { recursive: true, force: true });
let crashed = null;
try {
  if (!args.has("--skip-build")) build();
  for (const step of ["gate", ...(args.has("--shots") ? ["shots"] : [])]) {
    console.log(`\n== ${step} on ${await start({ fresh: true })}`);
    await import(`./${step}.mjs`);
  }
  console.log("\n== thinking (what the live line says)");
  await import("./thinking.mjs");
  await import("./flat.mjs");
  await import("./catalog.mjs");
  await import("./cutoff.mjs");
  console.log("\n== wizard (the Windows setup window)");
  await import("./wizard.mjs");
  // accounts.mjs starts its own server with real sign-in enabled (the gate fixture runs without accounts).
  console.log("\n== accounts (own server, real sign-in)");
  await import("./accounts.mjs");
  // workday.mjs starts its own company box and a scripted model, and walks a first week through it.
  console.log("\n== workday (own server, scripted model)");
  await import("./workday.mjs");
  // leak.mjs: the owner chats in a chat of their own and signs out; the next person on the PC must find none of it.
  console.log("\n== leak (own server, scripted model)");
  await import("./leak.mjs");
  // draft.mjs: a made-up first reply is turned down; it must not stay on screen while the AI is busy.
  console.log("\n== draft (own server, streaming scripted model)");
  await import("./draft.mjs");
  // itask.mjs: an IT-desk ask in chat reads clean (its own question and checklist, never the tool note).
  console.log("\n== itask (own server, scripted model)");
  await import("./itask.mjs");
  // failed.mjs: a run Ergon ended in an error keeps the question and says why.
  console.log("\n== failed (own server, model that refuses)");
  await import("./failed.mjs");
  // switch.mjs: a slow model; the spinner and Stop stay with the chat that is working.
  console.log("\n== switch (own server, slow model)");
  await import("./switch.mjs");
  // asked.mjs: one question raised three ways shows as one card; the answer leaves one settled card.
  console.log("\n== asked (own server, scripted model)");
  await import("./asked.mjs");
  // fieldday.mjs: a second day with a phone-only owner, mostly installers, and the office desk set up from scratch.
  console.log("\n== fieldday (own server, scripted model)");
  await import("./fieldday.mjs");
  // officeday.mjs: a third day on desktop, account execs and an office manager, mail and estimates.
  console.log("\n== officeday (own server, scripted model)");
  await import("./officeday.mjs");
  // groups.mjs: five rows for one web app are one card in the chat and on the phone's Today.
  console.log("\n== groups (own server, scripted model)");
  await import("./groups.mjs");
  if (args.has("--lints")) {
    console.log(`\n== lints (report only) on ${await start({ fresh: true })}`);
    execFileSync("bash", [`${E2E}/lints.sh`, BASE, `${OUT}/lints`], { stdio: "inherit" });
  }
} catch (e) {
  crashed = e;
} finally {
  await stop();
}
if (crashed) {
  console.error("\ncheck:ui stopped:", crashed);
  process.exit(1);
}
let bad = 0;
console.log("\n== check:ui");
for (const [name, want] of Object.entries(EXPECT)) {
  const r = results.find((x) => x.name === name);
  const fine = r && r.pass === r.total && r.total === want;
  if (!fine) bad++;
  console.log(`${fine ? "ok  " : "FAIL"} ${name} ${r ? `${r.pass}/${r.total}` : "did not run"}${r && r.total !== want ? ` (expected ${want} checks)` : ""}`);
}
process.exit(bad ? 1 : 0);
