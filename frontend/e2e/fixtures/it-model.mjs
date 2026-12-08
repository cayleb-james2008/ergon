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
    // Like the real model, it then puts a card up that quotes the tool's note, decision number and all.
    const id = /^Tool result for request_it_change[^]*?decision (d\d+-\d+)/.exec(String(m.at(-1)?.content || ''))?.[1]
    const card = id && { kind: 'SummaryCard', id: 'it-card', topic: 'change', title: 'Chat kept for 90 days', status: 'Waiting for your yes', summary: 'One change, queued.', fields: [{ label: 'Change', value: `Queued behind your yes (decision ${id})` }] }
    // A second ask puts up a card for a command on the person's computer, the way the desktop approval reads.
    const run = /run a check/i.test(String(m.at(-1)?.content || '')) && { kind: 'PermissionGateCard', id: 'run-card', decision_id: 'run-1', title: 'Approve work on your computer', summary: 'Run python on your computer?', impact: 'Does this on your own computer.', risk_tier: 'medium', diff_preview: 'python -c import os,glob', status: 'pending' }
    const content = run ? JSON.stringify({ tool: 'emit_ui_card', args: { card: run } }) : /^Tool result for emit_ui_card[^]*run-card/.test(String(m.at(-1)?.content || '')) ? JSON.stringify({ done: true, summary: 'The check waits for your yes.' }) : card ? JSON.stringify({ tool: 'emit_ui_card', args: { card } }) : back ? JSON.stringify({ done: true, summary: 'I asked for it. It waits for your yes.' }) : JSON.stringify({ tool: 'request_it_change', args: { kind: 'retention', days: 90 } })
    res.writeHead(200, { 'content-type': 'application/json' })
    res.end(JSON.stringify({ id: 'it', object: 'chat.completion', choices: [{ index: 0, finish_reason: 'stop', message: { role: 'assistant', content } }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }))
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
