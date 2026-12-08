// node slow-model.mjs <port>: answers every ask after 5 seconds, long enough to walk to another chat meanwhile.
import http from 'node:http'

const text = JSON.stringify({ done: true, summary: 'Nothing is on your calendar that day.' })
http.createServer((req, res) => {
  let body = ''
  req.on('data', (d) => (body += d))
  req.on('end', () => setTimeout(() => {
    if (!/chat\/completions/.test(req.url)) { res.writeHead(404); return res.end('{}') }
    if (!/"stream":\s*true/.test(body)) {
      res.writeHead(200, { 'content-type': 'application/json' })
      return res.end(JSON.stringify({ id: 's', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content: text } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
    }
    res.writeHead(200, { 'content-type': 'text/event-stream' })
    res.write(`data: ${JSON.stringify({ choices: [{ delta: { content: text } }] })}\n\n`)
    res.end('data: [DONE]\n\n')
  }, 5000))
}).listen(Number(process.argv[2]), '127.0.0.1')
