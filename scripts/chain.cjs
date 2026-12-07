// Shared helpers: SDK setup for ME Hub testnet, local test signers, tx waiting.
// Recovery phrases are read from ../.secrets/test-wallets.json and never printed.
const fs = require('fs')
const path = require('path')
globalThis.ME_CHAIN_ID = 'mechain_400-1'
const { MetaEarthSDK } = require('./vendor/meta-earth-js-sdk/dist/index.umd.cjs')

const ROOT = path.join(__dirname, '..')
const REST = 'https://beta-hub-1317.explorer-testnet.me'

async function makeSdk(roles = ['buyer', 'seller', 'outsider']) {
  const secrets = JSON.parse(fs.readFileSync(path.join(ROOT, '.secrets/test-wallets.json'), 'utf8'))
  const sdk = new MetaEarthSDK({ config: { network: 'testnet' } })
  await sdk.initialize()
  // Surface CheckTx rejections instead of returning a hash that never lands.
  const hc = sdk.httpClient
  const origPost = hc.post.bind(hc)
  hc.post = async (url, data, cfg) => {
    let r
    try {
      r = await origPost(url, data, cfg)
    } catch (e) {
      if (url.includes('/simulate')) globalThis.LAST_SIM_ERROR = e?.data?.message || e?.message
      throw e
    }
    if (url.includes('/cosmos/tx/v1beta1/txs')) {
      const tr = (r.data || r).tx_response || {}
      if (tr.code) throw new Error(`broadcast rejected code ${tr.code}: ${tr.raw_log}`)
    }
    return r
  }
  const addr = {}
  for (const role of roles) {
    const w = secrets[role]
    const acct = await sdk.wallet.importWallet({ mnemonic: w.mnemonic, addressType: 'eth' })
    if (acct.address !== w.address) throw new Error(`${role}: imported address mismatch`)
    addr[role] = acct.address
  }
  return { sdk, addr }
}

async function waitTx(hash) {
  for (let i = 0; i < 40; i++) {
    const r = await fetch(`${REST}/cosmos/tx/v1beta1/txs/${hash}`)
    if (r.ok) {
      const j = await r.json()
      if (j.tx_response) return j.tx_response
    }
    await new Promise((res) => setTimeout(res, 2000))
  }
  throw new Error(`tx ${hash} not found after 80s`)
}

function eventAttr(txr, type, key) {
  for (const ev of txr.events || []) {
    if (ev.type !== type) continue
    for (const a of ev.attributes) if (a.key === key) return a.value
  }
  return undefined
}

async function smart(contract, msg) {
  const b64 = Buffer.from(JSON.stringify(msg)).toString('base64')
  const r = await fetch(`${REST}/cosmwasm/wasm/v1/contract/${contract}/smart/${b64}`)
  return r.json()
}

// Executes a contract message. Returns { ok, hash, error, attrs }.
async function exec(sdk, sender, contract, msg, funds = []) {
  globalThis.LAST_SIM_ERROR = undefined
  // The SDK logs the chain's simulate error and throws a generic one; capture the log.
  const orig = { log: console.log, error: console.error }
  const grab = (...a) => {
    const t = a.map((x) => (typeof x === 'string' ? x : x?.message || '')).join(' ')
    if (!globalThis.LAST_SIM_ERROR && t.includes('failed to execute message')) globalThis.LAST_SIM_ERROR = t
  }
  console.log = grab
  console.error = grab
  try {
    const hash = await sdk.contract.executeContract({ contractAddress: contract, sender, msg, funds })
    const txr = await waitTx(hash)
    if (txr.code) return { ok: false, hash, error: txr.raw_log }
    const attrs = {}
    for (const ev of txr.events || []) if (ev.type === 'wasm') for (const a of ev.attributes) attrs[a.key] = a.value
    return { ok: true, hash, height: txr.height, gas_used: txr.gas_used, attrs }
  } catch (e) {
    const raw = globalThis.LAST_SIM_ERROR || e?.message || String(e)
    const m = raw.match(/execute wasm contract failed|failed to execute message; message index: 0: (.*?)( \[CosmWasm|$)/)
    return { ok: false, error: (m && m[1]) || raw }
  } finally {
    console.log = orig.log
    console.error = orig.error
  }
}

module.exports = { ROOT, REST, makeSdk, waitTx, eventAttr, smart, exec }
