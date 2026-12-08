// thinking.mjs: the live "Thinking" line shows what is about to be done, never the model talking to itself.
import { report } from "./fixture.mjs";
import { collapseRepeats, thinkingLine } from "../src/lib/thinking.ts";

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
// The same step over and over is one line with a count, keeping the newest; a different step in between starts again.
const rows = collapseRepeats([{ id: 1, text: "Searching" }, { id: 2, text: "Searching" }, { id: 3, text: "Reading" }, { id: 4, text: "Searching" }]);
const shape = rows.map((r) => `${r.id}:${r.text}x${r.times}`).join(" ");
checks.push({ pass: shape === "2:Searchingx2 3:Readingx1 4:Searchingx1", raw: "repeats", got: shape });
for (const c of checks) if (!c.pass) console.log(`FAIL ${JSON.stringify(c.raw)} -> ${JSON.stringify(c.got)}`);
report("thinking", checks);
