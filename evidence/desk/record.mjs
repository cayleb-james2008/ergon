// Records the office desk demo against the real binary: starts a loopback mailbox that
// keeps every message it is given, seeds the demo, plays the scenarios, and takes screenshots.
// Usage: node evidence/desk/record.mjs <ergon-binary> <out-dir>   (needs playwright)
import net from 'node:net';
import { spawn } from 'node:child_process';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createRequire } from 'node:module';
const { chromium } = createRequire(import.meta.url)('playwright');

const [bin, out] = process.argv.slice(2);
const inbox = [];
const smtp = net.createServer((s) => {
  let data = false, buf = '', msg = '';
  s.on('error', () => {});
  s.write('220 loopback ESMTP\r\n');
  s.on('data', (d) => {
    buf += d;
    for (let i; (i = buf.indexOf('\r\n')) >= 0; ) {
      const line = buf.slice(0, i); buf = buf.slice(i + 2);
      if (data) { if (line === '.') { data = false; inbox.push(msg); msg = ''; s.write('250 queued\r\n'); } else msg += line + '\n'; continue; }
      const u = line.toUpperCase();
      if (u.startsWith('EHLO')) s.write('250-loopback\r\n250 AUTH PLAIN LOGIN\r\n');
      else if (u.startsWith('AUTH')) s.write('235 ok\r\n');
      else if (u === 'DATA') { data = true; s.write('354 go\r\n'); }
      else if (u === 'QUIT') { s.write('221 bye\r\n'); s.end(); }
      else s.write('250 ok\r\n');
    }
  });
});
await new Promise((r) => smtp.listen(0, '127.0.0.1', r));
const port = 18900 + Math.floor(Math.random() * 500);
const server = spawn(bin, ['--no-open', '--port', String(port), '--data', mkdtempSync(join(tmpdir(), 'desk-'))], { env: { ...process.env, ERGON_ALLOW_LOCAL_CONNECTORS: '1', ERGON_MAIL_SEND: 'on', ERGON_DISABLE_SCHEDULER: '1' }, stdio: 'ignore' });
const base = `http://127.0.0.1:${port}`;
const api = async (m, p, b) => { const r = await fetch(base + p, { method: m, headers: { 'content-type': 'application/json' }, body: b && JSON.stringify(b) }); return [r.status, await r.json().catch(() => ({}))]; };
for (let i = 0; i < 100; i++) { try { await fetch(base + '/api/health'); break; } catch { await new Promise((r) => setTimeout(r, 100)); } }

const log = [];
const say = (s) => { log.push(s); console.log(s); };
const [seeded] = await api('POST', '/api/desk/demo/seed', { smtp: { host: '127.0.0.1', port: smtp.address().port, security: 'plain_loopback_test', username: 'demo', password: 'demo-pass', from: 'estimating@demo-furnishings.example' } });
say(`seed: HTTP ${seeded}`);
const browser = await chromium.launch({ args: ['--no-sandbox'] });
const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 }, deviceScaleFactor: 2 })).newPage();
const shot = async (name) => { await page.waitForTimeout(400); await page.screenshot({ path: join(out, name + '.png') }); say(`screenshot ${name}.png`); };
const openDesk = async () => { await page.goto(base); await page.getByRole('button', { name: 'Office desk' }).first().click(); await page.getByTestId('desk-view').waitFor(); };

const karen = { from: 'kdoyle@maplegrove-schools.example', to: 'joe@demo-furnishings.example', subject: 'Change request: library order', body: 'Hi Joe,\n\nWe need to change the chairs from 120 to 150 and add 2 more shelving units for the library. How much would that cost?\n\nThanks,\nKaren'};
let [, r] = await api('POST', '/api/desk/inbound', karen);
say(`draft mode: routed to ${r.routing.owner}; case ${r.estimating.id} ${r.estimating.status}; mailbox has ${inbox.length} messages`);
await api('POST', '/api/desk/inbound', { from: 'principal@oakridge-elem.example', to: 'joe@demo-furnishings.example', subject: 'Install date for library shelving', body: 'Hi Joe, can your crew install the shelving the week of Jan 12? Site access is through the loading dock.' });
await api('POST', '/api/desk/inbound', { from: 'ap@riverton-ps.example', to: 'marcus@demo-furnishings.example', subject: 'Invoice 4471 is past due', body: 'Our records show invoice 4471 unpaid. Please send a remittance advice.' });
await openDesk(); await shot('1-estimate-draft-held');
await api('POST', '/api/active-person', { id: 'dana-whitfield' });
const [, ds] = await api('GET', '/api/decisions');
const held = ds.decisions.find((d) => d.kind === 'connector_delivery' && d.status === 'pending');
const [, ap] = await api('POST', `/api/decisions/${held.id}/approve`);
say(`approve draft: ${ap.outcome}; mailbox has ${inbox.length} messages`);
await api('POST', '/api/desk/inbound', { from: karen.from, to: 'dana@demo-furnishings.example', subject: 'Re: Change request: library order [EST-0001]', body: 'Approved, please go ahead.' });
say(`customer approved: mailbox has ${inbox.length} messages (amended contract attached: ${/C-2026-0412-v2\.md/.test(inbox.at(-1))})`);
await openDesk(); await shot('2-contract-amended-awaiting-signoff');
const [, ds2] = await api('GET', '/api/decisions');
const so = ds2.decisions.find((d) => d.kind === 'estimate_signoff' && d.status === 'pending');
say(`estimator sign-off: ${(await api('POST', `/api/decisions/${so.id}/approve`))[1].outcome}`);
await openDesk(); await shot('3-contract-verified');
say(`auto-send is off by default; a mail asking for it is still held: ${(await api('POST', '/api/desk/inbound', { ...karen, subject: 'Change request: held anyway', mode: 'auto' }))[1].estimating.mode}`);
say(`admin turns auto-send on: HTTP ${(await api('POST', '/api/desk/estimating/mode', { mode: 'auto', confirm: true }))[0]}`);
const [, auto] = await api('POST', '/api/desk/inbound', { from: 'treyes@westbrook-athletics.example', to: 'dana@demo-furnishings.example', subject: 'Change request: gym bleachers', body: 'Hi Dana, can we add 1 more bleacher section to the gym job? How much would it be?' });
say(`auto mode: case ${auto.estimating.id} ${auto.estimating.status}; mailbox has ${inbox.length} messages`);
await openDesk(); await shot('4-estimate-auto-sent');
for (const [who, name] of [['sasha-petrov', '5-mail-sasha-sees-routed-install'], ['lena-ortiz', '6-mail-lena-sees-only-hers'], ['dana-whitfield', '7-mail-dana']]) {
  await openDesk(); await page.getByLabel('Viewing as').selectOption(who); await page.getByLabel('Company mail').scrollIntoViewIfNeeded(); await shot(name);
}
writeFileSync(join(out, 'run.txt'), log.join('\n') + '\n\n--- last message on the wire ---\n' + inbox.at(-1));
await browser.close(); server.kill(); smtp.close();
