// join.mjs: the owner installs Ergon on PC 1 with the code the box printed, opens it and sees the sign-in page.
import fs from "node:fs";
import path from "node:path";
import { installOn, windowOn, RUN, SHOTS, BASE } from "./office.mjs";

const code = fs.readFileSync(path.join(RUN, "install.log"), "utf8").match(/ergonpair1\S+/)[0];
const { secs } = await installOn(1, code);
console.log(`setup took ${secs}s`);
const p = await windowOn(1);
await p.waitForSelector("#auth-user", { timeout: 60000 });
await p.screenshot({ path: path.join(SHOTS, "pc1-sign-in.png") });
if (!p.url().startsWith(BASE)) throw new Error(`the app opened ${p.url()}`);
process.exit(0);
