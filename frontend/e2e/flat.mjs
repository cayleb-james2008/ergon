// flat.mjs: a small card shows words, not the marks of a markdown answer.
import { report } from "./fixture.mjs";
import { agentOnly, flatTables } from "../src/lib/flat.ts";

const said = (raw, want) => ({ pass: flatTables(raw) === want, raw, got: flatTables(raw) });
const checks = [
  said("## Quote ready\n**Maple Grove**: 2 sections\n- [the file](quotes/maple.pdf) is in `quotes`", "Quote ready\nMaple Grove: 2 sections\nthe file is in quotes"),
  said("| Item | Qty |\n|---|---|\n| Chair | 4 |", "Item · Qty\nChair · 4"),
  said("Use part A_1 * 2, ref #44.", "Use part A_1 * 2, ref #44."),
  { pass: agentOnly("[import:jobs] 40 rows imported from 'jobs'. Search with query_company_db.") && !agentOnly("Quotes include delivery.") },
];
for (const c of checks) if (!c.pass) console.log(`FAIL ${JSON.stringify(c.raw)} -> ${JSON.stringify(c.got)}`);
report("flat", checks);
