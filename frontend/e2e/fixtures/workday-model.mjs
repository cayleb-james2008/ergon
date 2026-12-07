// node workday-model.mjs <port>: a scripted OpenAI-compatible model for the workday journey.
// It answers by what the person asked, so a run reads like a real day: a quote waits for a yes,
// a brief comes back as text, anything else is done. A tool's result always ends the run.
import http from 'node:http'

const done = (summary) => JSON.stringify({ done: true, summary })
const reply = (messages) => {
  const users = messages.filter((m) => m.role === 'user').map((m) => String(m.content))
  const last = (users.at(-1) || '').toLowerCase()
  if (/raised as decision|decision_id/.test(last)) return done('I drafted the quote for Harbor Dental and left it for your yes before anything goes out.')
  if (/quote|estimate/.test(last)) {
    return JSON.stringify({ tool: 'flag_decision', args: { summary: 'Send Harbor Dental the quote for 12 task chairs ($4,680)?' } })
  }
  if (/every open job/.test(last)) return done(['Every open job:', ...Array.from({ length: 12 }, (_, i) => `Job ${i + 1}, on time`)].join('\n'))
  if (/brief|week/.test(last)) return done('Three installs this week, two quotes waiting on you, and Northwind Seating is 4 days late.')
  return done('Done. I saved the notes to your workspace.')
}

http.createServer((req, res) => {
  let body = ''
  req.on('data', (d) => (body += d))
  req.on('end', () => {
    if (!/chat\/completions/.test(req.url)) {
      res.writeHead(404)
      return res.end('{}')
    }
    let messages = []
    try { messages = JSON.parse(body).messages || [] } catch {}
    const content = reply(messages)
    res.writeHead(200, { 'content-type': 'application/json' })
    res.end(JSON.stringify({ id: 'workday', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
