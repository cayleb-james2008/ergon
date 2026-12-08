// node ask-model.mjs <port>: asks one question three ways (a decision, a checkpoint, a choice card), then answers.
import http from 'node:http'
const seq = [
  { tool: 'flag_decision', args: { summary: 'Send Harbor Dental a quote for 12 task chairs at $4,680?' } },
  { tool: 'request_checkpoint', args: { prompt: 'Send Harbor Dental a quote for 12 task chairs at $4,680?', input_mode: 'choice', choices: [{ id: 'yes', label: 'Yes, send the $4,680 quote' }, { id: 'no', label: "No, don't send it" }] } },
  { tool: 'emit_ui_card', args: { card: { kind: 'QuickChoiceCard', id: 'q1', prompt: 'Send Harbor Dental a quote for 12 task chairs at $4,680?', choices: [{ id: 'yes', label: 'Yes, send the $4,680 quote' }, { id: 'no', label: "No, don't send it" }] } } },
]
const calls = new Map()
http.createServer((req, res) => {
  let body = ''
  req.on('data', (d) => (body += d))
  req.on('end', () => {
    if (!/chat\/completions/.test(req.url)) { res.writeHead(404); return res.end('{}') }
    let m = []
    try { m = JSON.parse(body).messages || [] } catch {}
    const key = String(m.find((x) => x.role === 'user')?.content || '')
    const n = calls.get(key) || 0
    calls.set(key, n + 1)
    const content = JSON.stringify(n < seq.length ? seq[n] : { done: true, summary: 'I asked you whether to send the Harbor Dental quote.' })
    res.writeHead(200, { 'content-type': 'application/json' })
    res.end(JSON.stringify({ id: 'a', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
