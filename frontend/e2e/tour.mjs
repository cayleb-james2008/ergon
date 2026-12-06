// tour.mjs: a screenshot of every screen (employee and manager, 1440 and 390, light and dark) on the fixture.
//   node e2e/tour.mjs <out-dir>     (builds nothing; run `npm run check:ui` once first)
import { BASE, MANAGER_BASE, launch, start, startManager, stop } from './fixture.mjs'
import fs from 'node:fs'

const OUT = process.argv[2] || 'e2e/.out/tour'
fs.mkdirSync(OUT, { recursive: true })
await start({ fresh: true })
await startManager()
const b = await launch({ args: ['--no-sandbox'] })
const employee = ['Today', 'Chat', 'Library']
const manager = ['Company', 'People', 'Library', 'Office desk', 'Help requests', 'Advanced']
try {
  for (const scheme of ['light', 'dark']) for (const [vn, w, h] of [['1440', 1440, 900], ['390', 390, 844]]) {
    const ctx = await b.newContext({ viewport: { width: w, height: h }, colorScheme: scheme, deviceScaleFactor: 1 })
    await ctx.addInitScript((s) => { try { localStorage.setItem('ergon-theme', s) } catch {} }, scheme)
    const p = await ctx.newPage()
    for (const [who, base, places] of [['employee', BASE, employee], ['manager', MANAGER_BASE, manager]]) {
      await p.goto(base, { waitUntil: 'load' }); await p.waitForTimeout(1500)
      for (const name of places) {
        const nav = p.getByRole('button', { name, exact: true }).or(p.getByRole('link', { name, exact: true })).first()
        if (await nav.isVisible().catch(() => false)) { await nav.click(); await p.waitForTimeout(900) }
        await p.screenshot({ path: `${OUT}/${who}-${name.toLowerCase().replace(/ /g, '-')}-${vn}-${scheme}.png`, fullPage: true })
      }
    }
    await ctx.close()
  }
} finally { await b.close(); await stop() }
console.log('shots in', OUT)
