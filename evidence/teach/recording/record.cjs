const { chromium } = require('playwright');
(async () => {
const dir = process.argv[2];
const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: { width: 1280, height: 720 }, recordVideo: { dir, size: { width: 1280, height: 720 } } });
const page = await ctx.newPage();
const sheet = 'file://' + dir + '/sheet.html', desk = 'file://' + dir + '/desk.html';
const pause = (ms) => page.waitForTimeout(ms);
for (const [row, cust, code, qty, due, ref] of [['r1','Maple Grove High','FC-20','120','12/14/2026','SO-2291'], ['r3','Harbor Schools','ST-60','24','12/21/2026','SO-2293']]) {
  await page.goto(sheet); await pause(1500);
  await page.click('#' + row); await page.evaluate((r) => document.getElementById(r).className = 'sel', row); await pause(2000);
  await page.goto(desk); await pause(1000);
  for (const [id, v] of [['cust', cust], ['code', code], ['qty', qty], ['due', due], ['ref', ref]]) { await page.type('#' + id, v, { delay: 60 }); await pause(400); }
  await pause(1200); await page.click('button'); await pause(2000);
}
await ctx.close(); await browser.close();
})();
