// node record-day.cjs ERGON_BINARY OUT_DIR: an Ergon agent works through an office coordinator's day on screen
// (urgent mail, orders to enter, late deliveries, a day summary) while the screen is recorded.
// The recording (OUT_DIR/office-day.webm) is what another Ergon box learns the whole day from.
// The agent's moves come from a scripted model here; the skill runs, files and screens are the real app's.
const { chromium } = require('playwright');
const { spawn } = require('child_process');
const fs = require('fs'), http = require('http'), path = require('path');
const [bin, out] = process.argv.slice(2).map((p) => path.resolve(p));
const HERE = __dirname, data = path.join(out, 'box'), ws = path.join(data, 'workspace');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const FILES = ['mail.csv', 'new-orders.csv', 'deliveries.csv'];
// What the person asks, which skill the agent runs, and how it reports back.
const SCENES = [
  { file: 'mail.csv', ask: 'Morning. Check mail.csv and list what is urgent today.', tool: 'inbox-urgent', args: { mail_file: 'mail.csv' }, made: 'Urgent mail.md',
    done: 'Two need you today: Birch Clinic (chairs missing) and Cedar Library (quote by 5pm). The list is in Urgent mail.md.' },
  { file: 'new-orders.csv', ask: 'Now the new orders in new-orders.csv, ready for the Order Desk form.', tool: 'orders-to-enter', args: { orders_file: 'new-orders.csv' }, made: 'orders-to-enter.csv',
    done: 'Two new orders to enter: SO-3101 and SO-3103. The rows are in orders-to-enter.csv in the form order.' },
  { file: 'deliveries.csv', ask: 'Check deliveries.csv for late deliveries as of 2026-12-06.', tool: 'late-deliveries', args: { deliveries_file: 'deliveries.csv', today: '2026-12-06' }, made: 'Late deliveries.md',
    done: 'Three deliveries are late: D-402, D-403 and D-406. The list is in Late deliveries.md.' },
  { ask: 'Wrap up the day: write a short day summary.', write: { path: 'Day summary.md', content: '# Day summary (2026-12-06)\n\n- Urgent mail: 2\n- Orders to enter: 2\n- Late deliveries: 3\n' }, made: 'Day summary.md',
    done: 'Day summary written: 2 urgent mails, 2 orders to enter, 3 late deliveries.' },
];

const model = http.createServer((req, res) => {
  let body = '';
  req.on('data', (d) => (body += d));
  req.on('end', () => {
    const msgs = (JSON.parse(body || '{}').messages || []).map((m) => String(m.content));
    const lastUser = [...msgs].reverse().find((m) => SCENES.some((s) => m.includes(s.ask))) || '';
    const scene = SCENES.find((s) => lastUser.includes(s.ask)) || SCENES[0];
    const ran = msgs.slice(msgs.lastIndexOf(lastUser)).some((m) => m.includes(scene.made));
    const content = JSON.stringify(ran ? { done: true, summary: scene.done }
      : scene.write ? { tool: 'write_file', args: scene.write } : { tool: scene.tool, args: scene.args });
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content } }], usage: { prompt_tokens: 1, completion_tokens: 1 } }));
  });
});

const table = (name, text) => {
  const rows = text.trim().split('\n').map((l) => l.split(','));
  return `<style>body{font:18px sans-serif;margin:40px}td,th{border:1px solid #bbb;padding:8px 14px;text-align:left}th{background:#eef}pre{font:18px sans-serif;white-space:pre-wrap}</style>
    <h2>${name}</h2><table>${rows.map((r, i) => `<tr>${r.map((c) => (i ? `<td>${c}</td>` : `<th>${c}</th>`)).join('')}</tr>`).join('')}</table>`;
};

(async () => {
  fs.rmSync(out, { recursive: true, force: true });
  fs.mkdirSync(ws, { recursive: true });
  for (const f of FILES) fs.copyFileSync(path.join(HERE, f), path.join(ws, f));
  await new Promise((r) => model.listen(0, '127.0.0.1', r));
  const port = 18000 + Math.floor(Math.random() * 900), base = `http://127.0.0.1:${port}/`;
  const start = () => spawn(bin, ['--no-open', '--host', '127.0.0.1', '--port', String(port)], {
    env: { ...process.env, ERGON_DATA_DIR: data, ERGON_MODEL_BASE_URL: `http://127.0.0.1:${model.address().port}`, ERGON_MODEL_ID: 'hy4-flash',
      ERGON_DISABLE_HOST_APP_SCAN: '1', ERGON_UPDATE_MODE: 'off', ERGON_DISABLE_SCHEDULER: '1' },
    stdio: ['ignore', fs.openSync(path.join(out, 'app.log'), 'a'), fs.openSync(path.join(out, 'app.log'), 'a')] });
  const up = async () => { for (let i = 0; i < 100; i++) { if (await fetch(base + 'api/health').then((r) => r.ok, () => false)) return; await sleep(200); } throw new Error('box did not start'); };
  // First start seeds the library; the agent's skills join it before the box starts for real.
  let app = start(); await up(); app.kill(); await sleep(800);
  const libFile = path.join(data, 'library.json'), lib = JSON.parse(fs.readFileSync(libFile, 'utf8'));
  const skill = (id, name, params, src) => ({ id, kind: 'tool', name, description: name, author: 'ergon', version: 1, builtin: false, params,
    source: fs.readFileSync(src, 'utf8'), instructions: '', template: '', fields: [], url: '', agent_tools_url: '', auto_install: true, tests: [], test_report: null });
  lib.items.push(skill('inbox-urgent', 'Urgent mail', ['mail_file'], path.join(HERE, 'inbox-urgent.rn')),
    skill('orders-to-enter', 'Orders to enter', ['orders_file'], path.join(HERE, 'orders-to-enter.rn')),
    skill('late-deliveries', 'Late deliveries', ['deliveries_file', 'today'], path.join(HERE, '..', 'late-deliveries.rn')));
  fs.writeFileSync(libFile, JSON.stringify(lib, null, 2));
  const suiteFile = path.join(data, 'suite.json'), suite = JSON.parse(fs.readFileSync(suiteFile, 'utf8'));
  suite.installed.push('inbox-urgent', 'orders-to-enter', 'late-deliveries');
  fs.writeFileSync(suiteFile, JSON.stringify(suite));
  app = start(); await up();

  const browser = await chromium.launch();
  const ctx = await browser.newContext({ viewport: { width: 1280, height: 720 }, recordVideo: { dir: out, size: { width: 1280, height: 720 } } });
  const page = await ctx.newPage();
  for (const s of SCENES) {
    if (s.file) { await page.setContent(table(s.file, fs.readFileSync(path.join(ws, s.file), 'utf8'))); await sleep(6000); }
    await page.goto(base); await page.waitForSelector('text=Good', { timeout: 15000 }); await sleep(1000);
    await page.getByLabel(/^Ask /).pressSequentially(s.ask, { delay: 30 });
    await page.getByRole('button', { name: 'Send', exact: true }).click();
    await page.getByText(s.done.slice(0, 30)).first().waitFor({ timeout: 60000 });
    await sleep(3000);
    const made = fs.readFileSync(path.join(ws, s.made), 'utf8');
    if (s.made.endsWith('.csv')) await page.setContent(table(s.made, made));
    else { await page.setContent(`<style>body{font:18px sans-serif;margin:40px}pre{font:18px sans-serif;white-space:pre-wrap}</style><h2>${s.made}</h2><pre></pre>`); await page.locator('pre').evaluate((el, t) => (el.textContent = t), made); }
    await sleep(6000);
  }
  const video = page.video();
  await ctx.close(); await browser.close();
  fs.renameSync(await video.path(), path.join(out, 'office-day.webm'));
  app.kill(); model.close();
  const summary = fs.readFileSync(path.join(ws, 'Day summary.md'), 'utf8');
  const checks = [[ 'Urgent mail.md', '2 urgent' ], [ 'orders-to-enter.csv', 'Birch Clinic,RC-8,6,SO-3103' ], [ 'Late deliveries.md', '3 late' ]];
  for (const [f, want] of checks) if (!fs.readFileSync(path.join(ws, f), 'utf8').includes(want)) { console.error(`${f} lacks ${want}`); process.exit(1); }
  console.log(summary);
})().catch((e) => { console.error(e); process.exit(1); });
