// node spaces-model.mjs <port>: a scripted OpenAI-compatible model for the shared-spaces journey.
// A person's ask starts with a word (ASK:edit, ASK:suggest, ASK:stale); the model answers that word's script.
// POST /clobber {"path": "..."} names a file the "stale" script changes behind the agent's back, as a coworker saving would.
import http from 'node:http'
import fs from 'node:fs'

const done = (summary) => JSON.stringify({ done: true, summary })
const call = (tool, args) => JSON.stringify({ tool, args })
let clobber = ''
let slow = 0 // ms the next answer waits, so people can be seen watching an agent at work

const reply = (messages) => {
  const text = (m) => String(m.content || '')
  const at = messages.map((m, i) => (m.role === 'user' && /ASK:|Carry out the proposed change/.test(text(m)) ? i : -1)).filter((i) => i >= 0).at(-1) ?? -1
  const task = at >= 0 ? text(messages[at]) : ''
  const step = at >= 0 ? (messages.length - at - 1) / 2 : 0 // each tool call adds the call and its result
  const after = at >= 0 ? messages.slice(at + 1).map(text).join('\n') : ''
  const ask = /ASK:(\S+)/.exec(task)?.[1] || ''
  if (/Carry out the proposed change/.test(task)) return step === 0 ? call('write_file', { path: 'dock4.md', content: 'dock 4 added' }) : done('Done.')
  if (ask === 'edit') return step === 0 ? call('write_file', { path: 'plan.md', content: 'load plan v2 by marcus' }) : done('Plan edited.')
  if (ask === 'slow') {
    if (step === 0) return call('read_file', { path: 'plan.md' })
    if (step === 1) { slow = 6000; return call('write_file', { path: 'notes.md', content: 'site visit Tuesday' }) }
    return done('Notes written.')
  }
  if (ask === 'long') { // a quick edit far down a long file, then more reading: the screen must not lose the edit
    if (step === 0) return call('patch_file', { path: 'long.md', find: 'line 120', replace: 'line 120 EDITED by marcus' })
    if (step === 1) return call('read_file', { path: 'plan.md' })
    if (step === 2) { slow = 5000; return call('read_file', { path: 'notes.md' }) }
    return done('Edited line 120.')
  }
  if (ask === 'doc') return step === 0 ? call('patch_file', { path: 'summary.md', find: '$900.00', replace: '$950.00' }) : done('Updated the panel price.')
  if (ask === 'sheet') return step === 0 ? call('patch_file', { path: 'rates.csv', find: 'Cable kit,340', replace: 'Cable kit,365' }) : done('Raised the cable kit rate.')
  if (ask === 'code') return step === 0 ? call('patch_file', { path: 'config.json', find: '"docks": 3', replace: '"docks": 4' }) : done('Set four docks.')
  if (ask === 'picture') return step === 0 ? call('write_file', { path: 'logo.svg', content: '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="80"><rect width="160" height="80" fill="#2563eb"/><text x="80" y="48" font-size="22" fill="#fff" text-anchor="middle">Harbor</text></svg>' }) : done('Drew a logo.')
  if (ask === 'repaint') return step === 0 ? call('write_file', { path: 'logo.svg', content: '<svg xmlns="http://www.w3.org/2000/svg" width="160" height="80"><rect width="160" height="80" fill="#16a34a"/><text x="80" y="48" font-size="22" fill="#fff" text-anchor="middle">Harbor</text></svg>' }) : done('Repainted the logo.')
  if (ask === 'again') return step === 0 ? call('write_file', { path: 'plan.md', content: 'load plan v5 by marcus' }) : done('Saved.')
  if (ask === 'offline') return step === 0 ? call('write_file', { path: 'plan.md', content: 'saved while the computer was off?' }) : done(/not connected right now/.test(after) ? 'Could not save: the computer is off.' : `UNEXPECTED ${after}`)
  if (ask === 'suggest') return step === 0 ? call('write_file', { path: 'plan.md', content: 'SNEAKY' }) : done(/you are suggesting/.test(after) ? 'I would add dock 4 to plan.md.' : `UNEXPECTED ${after}`)
  if (ask === 'stale') {
    if (step === 0) return call('read_file', { path: 'plan.md' })
    if (step === 1) {
      if (clobber) fs.writeFileSync(clobber, 'load plan v3 by dana')
      return call('write_file', { path: 'plan.md', content: 'load plan v4 by marcus (stale)' })
    }
    return done('Tried to save my version.')
  }
  return done('Done.')
}

http.createServer((req, res) => {
  let body = ''
  req.on('data', (d) => (body += d))
  req.on('end', () => {
    if (req.url === '/clobber') {
      clobber = JSON.parse(body).path
      res.writeHead(200)
      return res.end('{}')
    }
    if (!/chat\/completions/.test(req.url)) {
      res.writeHead(404)
      return res.end('{}')
    }
    let messages = []
    try { messages = JSON.parse(body).messages || [] } catch {}
    slow = 0
    const content = reply(messages)
    setTimeout(() => {
      res.writeHead(200, { 'content-type': 'application/json' })
      res.end(JSON.stringify({ id: 'spaces', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
    }, slow)
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
