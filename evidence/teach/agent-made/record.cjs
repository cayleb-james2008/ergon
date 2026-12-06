// node record.cjs ERGON_BINARY OUT_DIR: an Ergon agent runs the late-deliveries skill on screen while the screen is recorded.
// The recording (OUT_DIR/late-deliveries.webm) is what a second Ergon box learns the task from, with no skill of its own.
// The agent's moves come from a two-line scripted model here; the skill run, files and screens are the real app's.
const { chromium } = require('playwright');
const { spawn } = require('child_process');
const fs = require('fs'), http = require('http'), path = require('path');
const [bin, out] = process.argv.slice(2).map((p) => path.resolve(p));
const HERE = __dirname, data = path.join(out, 'box'), ws = path.join(data, 'workspace');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const model = http.createServer((req, res) => {
  let body = '';
  req.on('data', (d) => (body += d));
  req.on('end', () => {
    const msgs = (JSON.parse(body || '{}').messages || []).map((m) => String(m.content));
    const ran = msgs.some((m) => m.includes('Wrote Late deliveries.md'));
    const content = JSON.stringify(ran
      ? { done: true, summary: 'Three deliveries are late: D-402 Harbor Schools and D-406 Pine Valley Gym came after the promised day, and D-403 Birch Clinic is still out. The list is in Late deliveries.md. Nothing was sent.' }
      : { tool: 'late-deliveries', args: { deliveries_file: 'deliveries.csv', today: '2026-12-06' } });
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content } }], usage: { prompt_tokens: 1, completion_tokens: 1 } }));
  });
});

(async () => {
  fs.rmSync(out, { recursive: true, force: true });
  fs.mkdirSync(ws, { recursive: true });
  fs.copyFileSync(path.join(HERE, 'deliveries.csv'), path.join(ws, 'deliveries.csv'));
  await new Promise((r) => model.listen(0, '127.0.0.1', r));
  const port = 18000 + Math.floor(Math.random() * 900), base = `http://127.0.0.1:${port}/`;
  const start = () => spawn(bin, ['--no-open', '--host', '127.0.0.1', '--port', String(port)], {
    env: { ...process.env, ERGON_DATA_DIR: data, ERGON_MODEL_BASE_URL: `http://127.0.0.1:${model.address().port}`, ERGON_MODEL_ID: 'hy4-flash',
      ERGON_DISABLE_HOST_APP_SCAN: '1', ERGON_UPDATE_MODE: 'off', ERGON_DISABLE_SCHEDULER: '1' },
    stdio: ['ignore', fs.openSync(path.join(out, 'app.log'), 'a'), fs.openSync(path.join(out, 'app.log'), 'a')] });
  const up = async () => { for (let i = 0; i < 100; i++) { if (await fetch(base + 'api/health').then((r) => r.ok, () => false)) return; await sleep(200); } throw new Error('box did not start'); };
  // First start seeds the library; the agent's skill joins it before the box starts for real.
  let app = start(); await up(); app.kill(); await sleep(800);
  const libFile = path.join(data, 'library.json'), lib = JSON.parse(fs.readFileSync(libFile, 'utf8'));
  lib.items.push({ id: 'late-deliveries', kind: 'tool', name: 'Late deliveries', description: 'Lists late and overdue deliveries from a delivery log into Late deliveries.md. Sends nothing.',
    author: 'ergon', version: 1, builtin: false, params: ['deliveries_file', 'today'], source: fs.readFileSync(path.join(HERE, 'late-deliveries.rn'), 'utf8'),
    instructions: '', template: '', fields: [], url: '', agent_tools_url: '', auto_install: true, tests: [], test_report: null });
  fs.writeFileSync(libFile, JSON.stringify(lib, null, 2));
  const suiteFile = path.join(data, 'suite.json'), suite = JSON.parse(fs.readFileSync(suiteFile, 'utf8'));
  suite.installed.push('late-deliveries');
  fs.writeFileSync(suiteFile, JSON.stringify(suite));
  app = start(); await up();

  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 720 }, recordVideo: { dir: out, size: { width: 1280, height: 720 } } });
  const page = await ctx.newPage();
  // The delivery log as the person sees it in their spreadsheet.
  const rows = fs.readFileSync(path.join(HERE, 'deliveries.csv'), 'utf8').trim().split('\n').map((l) => l.split(','));
  await page.setContent(`<style>body{font:16px sans-serif;margin:40px}td,th{border:1px solid #bbb;padding:8px 14px;text-align:left}th{background:#eef}</style>
    <h2>deliveries.csv</h2><table>${rows.map((r, i) => `<tr>${r.map((c) => (i ? `<td>${c}</td>` : `<th>${c}</th>`)).join('')}</tr>`).join('')}</table>`);
  await sleep(4000);
  await page.goto(base); await page.waitForSelector('text=Good', { timeout: 15000 }); await sleep(1500);
  await page.getByLabel(/^Ask /).pressSequentially('Check deliveries.csv for late deliveries as of 2026-12-06 and list them for me.', { delay: 35 });
  await sleep(600);
  await page.getByRole('button', { name: 'Send', exact: true }).click();
  await page.getByText(/Three deliveries are late/).first().waitFor({ timeout: 60000 });
  await sleep(3500);
  const made = fs.readFileSync(path.join(ws, 'Late deliveries.md'), 'utf8');
  await page.setContent(`<style>body{font:16px sans-serif;margin:40px}pre{font:16px sans-serif;white-space:pre-wrap}</style><h2>Late deliveries.md</h2><pre></pre>`);
  await page.locator('pre').evaluate((el, t) => (el.textContent = t), made);
  await sleep(5000);
  const video = page.video();
  await ctx.close(); await browser.close();
  fs.renameSync(await video.path(), path.join(out, 'late-deliveries.webm'));
  app.kill(); model.close();
  console.log(made);
  if (!/3 late/.test(made)) process.exit(1);
})().catch((e) => { console.error(e); process.exit(1); });
