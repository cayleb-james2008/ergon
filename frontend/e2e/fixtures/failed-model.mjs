// node failed-model.mjs <port>: a model service that turns every request down, so each run ends in an error.
import http from 'node:http'

http.createServer((req, res) => {
  req.resume()
  req.on('end', () => {
    res.writeHead(/chat\/completions/.test(req.url) ? 401 : 404, { 'content-type': 'application/json' })
    res.end('{"error":{"message":"bad key"}}')
  })
}).listen(Number(process.argv[2]), '127.0.0.1')
