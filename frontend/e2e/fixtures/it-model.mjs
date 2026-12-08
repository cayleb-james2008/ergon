// node it-model.mjs <port>: asks the IT desk for a change, then answers once the tool result is back.
import http from 'node:http'
http.createServer((req, res) => {
  let body = ''
  req.on('data', (d) => (body += d))
  req.on('end', () => {
    if (!/chat\/completions/.test(req.url)) { res.writeHead(404); return res.end('{}') }
    let m = []
    try { m = JSON.parse(body).messages || [] } catch {}
    const back = /Tool result|decision/.test(String(m.at(-1)?.content || ''))
    const content = back ? JSON.stringify({ done: true, summary: 'I asked for it. It waits for your yes.' }) : JSON.stringify({ tool: 'request_it_change', args: { kind: 'retention', days: 90 } })
    res.writeHead(200, { 'content-type': 'application/json' })
    res.end(JSON.stringify({ id: 'it', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
