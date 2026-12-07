// catalog.mjs: app list updates name what changes in substance and count the rest.
import { report } from "./fixture.mjs";
import { splitUpdates } from "../src/lib/catalog.ts";

const u = (changes, refused = null) => ({ changes, refused });
const got = splitUpdates([u(["Wording or settings"]), u(["Adds \"Send email\""]), u(["Wording or settings"], "it asks for more access"), u(["Wording or settings"])]);
report("catalog", [
  { pass: got.reworded === 2 },
  { pass: got.listed.length === 2 && got.listed[0].changes[0].startsWith("Adds") && !!got.listed[1].refused },
]);
