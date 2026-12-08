// node groups-model.mjs <port>: a scripted model for the rows journey. Asked to log received lines in a web app, it queues
// five rows in one answer (the numbers follow "second" or "third" in the ask, so each ask brings new rows); once a tool
// has answered, it is done.
import http from 'node:http'

const done = (summary) => JSON.stringify({ done: true, summary })
const reply = (messages) => {
  const users = messages.filter((m) => m.role === 'user').map((m) => String(m.content))
  const last = users.at(-1) || ''
  if (/parked for your person's approval/.test(last)) return done('The five lines are waiting on your yes.')
  const ask = users.findLast((u) => /receiving app/i.test(u)) || ''
  const url = /http:\/\/127\.0\.0\.1:\d+\/\S*/.exec(ask)?.[0].replace(/[.,]$/, '')
  if (!url) return done('Done.')
  const batch = /second/i.test(ask) ? 2 : /third/i.test(ask) ? 3 : 1
  const items = ['chairs', 'desks', 'lamps', 'shelves', 'mats']
  const calls = items.map((item, i) => ({ tool: 'invoke_connector', args: { url, payload: { po: `PO-${batch}0${i + 1}`, item, qty: 3 + i } } }))
  return JSON.stringify({ calls })
}

http.createServer((req, res) => {
  let body = ''
  req.on('data', (d) => (body += d))
  req.on('end', () => {
    if (!/chat\/completions/.test(req.url)) { res.writeHead(404); return res.end('{}') }
    let messages = []
    try { messages = JSON.parse(body).messages || [] } catch {}
    res.writeHead(200, { 'content-type': 'application/json' })
    res.end(JSON.stringify({ id: 'groups', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content: reply(messages) } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
