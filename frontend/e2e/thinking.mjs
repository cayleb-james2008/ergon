// thinking.mjs: the live "Thinking" line shows what is about to be done, never the model talking to itself.
import { report } from "./fixture.mjs";
import { thinkingLine } from "../src/lib/thinking.ts";

const said = (raw, want) => ({ pass: thinkingLine(raw) === want, raw, got: thinkingLine(raw) });
const checks = [
  said("Let me check the price book for whiteboards. ", "Check the price book for whiteboards."),
  said("I'll draft a short reply to Northline. ", "Draft a short reply to Northline."),
  said("Looking through today's mail. ", "Looking through today's mail."),
  said("But careful: the mailbox is sample data. ", ""),
  said("}) was apparently rejected. ", ""),
  said("Possibly the system is repeating. ", ""),
  said("Note the previous assistant turn had weird formatting. ", ""),
  said("I should check what the user meant. ", ""),
];
for (const c of checks) if (!c.pass) console.log(`FAIL ${JSON.stringify(c.raw)} -> ${JSON.stringify(c.got)}`);
report("thinking", checks);
