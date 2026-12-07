// Local-only test bench server: serves web/testbench and signs contract calls
// with the local test wallets (keys stay in this process, never sent to the
// browser). Every call is appended to deployments/testnet-runs.json.
const http = require('http')
const fs = require('fs')
const path = require('path')
const { ROOT, REST, makeSdk, exec } = require('./chain.cjs')

const PORT = Number(process.env.PORT || 8787)
const STATIC = path.join(ROOT, 'web/testbench')
const DEP = path.join(ROOT, 'deployments/testnet.json')
const RUNS = path.join(ROOT, 'deployments/testnet-runs.json')
const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json' }

function json(res, code, body) {
  res.writeHead(code, { 'content-type': 'application/json' })
  res.end(JSON.stringify(body, null, 2))
}

;(async () => {
  const { sdk, addr } = await makeSdk()
  const queue = [] // serialize signing so sequences never collide
  let busy = Promise.resolve()

  http
    .createServer(async (req, res) => {
      try {
        const url = new URL(req.url, `http://localhost:${PORT}`)
        if (url.pathname === '/api/info') {
          const dep = JSON.parse(fs.readFileSync(DEP, 'utf8'))
          return json(res, 200, { rest: REST, wallets: addr, deployment: dep })
        }
        if (url.pathname === '/api/runs') {
          return json(res, 200, fs.existsSync(RUNS) ? JSON.parse(fs.readFileSync(RUNS, 'utf8')) : [])
        }
        if (url.pathname === '/api/exec' && req.method === 'POST') {
          let body = ''
          for await (const chunk of req) body += chunk
          const { role, msg, funds = [], label = '', expect = 'success' } = JSON.parse(body)
          if (!addr[role]) return json(res, 400, { error: `unknown role ${role}` })
          const dep = JSON.parse(fs.readFileSync(DEP, 'utf8'))
          const run = busy.then(() => exec(sdk, addr[role], dep.contract, msg, funds))
          busy = run.catch(() => {})
          const r = await run
          const rec = { at: new Date().toISOString(), label: label || Object.keys(msg)[0], signer: role, msg, funds, expect, source: 'testbench', ...r }
          const runs = fs.existsSync(RUNS) ? JSON.parse(fs.readFileSync(RUNS, 'utf8')) : []
          runs.push(rec)
          fs.writeFileSync(RUNS, JSON.stringify(runs, null, 2))
          return json(res, 200, rec)
        }
        // static
        let p = path.normalize(path.join(STATIC, url.pathname === '/' ? 'index.html' : url.pathname))
        if (!p.startsWith(STATIC) || !fs.existsSync(p) || fs.statSync(p).isDirectory()) return json(res, 404, { error: 'not found' })
        res.writeHead(200, { 'content-type': TYPES[path.extname(p)] || 'application/octet-stream' })
        fs.createReadStream(p).pipe(res)
      } catch (e) {
        json(res, 500, { error: e?.message || String(e) })
      }
    })
    .listen(PORT, '127.0.0.1', () => console.log(`test bench on http://localhost:${PORT}`))
})().catch((e) => { console.error('ERROR', e?.message || e); process.exit(1) })
