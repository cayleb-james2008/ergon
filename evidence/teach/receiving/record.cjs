// node record.cjs OUT_DIR: a person copies two lines of a supplier packing slip into the Receiving Log. Sample data only.
const { chromium } = require('playwright');
const path = require('path'), fs = require('fs');
(async () => {
  const out = path.resolve(process.argv[2]); fs.mkdirSync(out, { recursive: true });
  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 720 }, recordVideo: { dir: out, size: { width: 1280, height: 720 } } });
  const page = await ctx.newPage(), pause = (ms) => page.waitForTimeout(ms);
  const sheet = 'file://' + path.join(__dirname, 'sheet.html'), form = 'file://' + path.join(__dirname, 'form.html');
  for (const [row, po, item, qty, cond, door] of [['r1', 'PO-7714', 'Folding chair FC-20', '120', 'OK', '4'], ['r2', 'PO-7715', 'Stack table ST-60', '24', 'Damaged', '2']]) {
    await page.goto(sheet); await pause(1500); await page.click('#' + row); await pause(2200);
    await page.goto(form); await pause(900);
    for (const [id, v] of [['po', po], ['item', item], ['qty', qty]]) { await page.type('#' + id, v, { delay: 60 }); await pause(350); }
    await page.selectOption('#cond', cond); await pause(600);
    await page.type('#door', door, { delay: 60 }); await pause(1000);
    await page.click('button'); await pause(1800);
  }
  await ctx.close(); await browser.close();
})();
