// node draft-model.mjs <port>: a streaming model that first writes a made-up answer (no tool behind it), is then
// "busy" (HTTP 429) for a few seconds, and only then answers honestly. The made-up one must never stay on screen.
import http from 'node:http'

const made = JSON.stringify({ done: true, summary: 'Vendor rates: Acme Supply $12.40 per unit, Bolt & Co $15.10 per unit, Corner Metals $9.95 per unit.' })
const honest = JSON.stringify({ done: true, summary: 'I could not find any vendor rates in your records, so there is nothing to list yet.' })
let calls = 0, busyUntil = 0
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))

http.createServer((req, res) => {
  let body = ''
  req.on('data', (d) => (body += d))
  req.on('end', async () => {
    if (!/chat\/completions/.test(req.url)) { res.writeHead(404); return res.end('{}') }
    let p = {}
    try { p = JSON.parse(body) } catch {}
    const n = ++calls
    if (n >= 2 && !busyUntil) busyUntil = Date.now() + 9000
    if (n >= 2 && Date.now() < busyUntil) { res.writeHead(429, { 'retry-after': '2', 'content-type': 'application/json' }); return res.end('{"error":"busy"}') }
    const text = n === 1 ? made : honest
    if (!p.stream) {
      res.writeHead(200, { 'content-type': 'application/json' })
      return res.end(JSON.stringify({ id: 'd', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content: text } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
    }
    res.writeHead(200, { 'content-type': 'text/event-stream' })
    for (let i = 0; i < text.length; i += 12) {
      res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: text.slice(i, i + 12) } }] })}\n\n`)
      await sleep(60)
    }
    res.write(`data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: 'stop' }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } })}\n\n`)
    res.end('data: [DONE]\n\n')
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
