// cutoff.mjs: a send cut off by a restart or a dropped link is looked up before the person is told to send it again.
import { report } from "./fixture.mjs";
import { answerAfterCutOff } from "../src/lib/cutOff.ts";

const ask = (content) => ({ role: "user", content });
const reply = { role: "assistant", content: "Done." };
// Each read of the server returns the next entry; null is "could not reach it". The last one repeats.
const server = (...reads) => async () => (reads.length > 1 ? reads.shift() : reads[0]);
const run = (read, asked = 0) => answerAfterCutOff(read, "send the note", asked, async () => {});

const working = [ask("send the note"), { role: "step", content: "Tool: board" }];
const answered = [...working, reply];
const checks = [
  { name: "waits out a restart, then shows the answer", pass: (await run(server(null, null, working, answered))) === answered },
  { name: "a server that never got it says so", pass: (await run(server([ask("something else"), reply]))) === null },
  { name: "an unreachable server gives up", pass: (await run(server(null))) === null },
  { name: "the same words asked before are not this ask", pass: (await run(server(answered), 1)) === null },
  { name: "still working after ten minutes is not a failure", pass: (await run(server(working))) === working },
];
for (const c of checks) if (!c.pass) console.log(`FAIL ${c.name}`);
report("cutoff", checks);
