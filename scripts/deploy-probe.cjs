// Uploads and instantiates the probe contract on ME Hub testnet, signed by the
// local "buyer" test wallet. Writes code id, contract address and tx hashes to
// deployments/testnet-probe.json. Never prints recovery phrases.
const fs = require('fs')
const path = require('path')
globalThis.ME_CHAIN_ID = 'mechain_400-1'
const { MetaEarthSDK } = require('./vendor/meta-earth-js-sdk/dist/index.umd.cjs')

const ROOT = path.join(__dirname, '..')
const REST = 'https://beta-hub-1317.explorer-testnet.me'
const WASM = path.join(ROOT, 'contracts/probe/target/wasm32-unknown-unknown/release/undertow_probe.wasm')
const OUT = path.join(ROOT, 'deployments/testnet-probe.json')

async function waitTx(hash) {
  for (let i = 0; i < 30; i++) {
    const r = await fetch(`${REST}/cosmos/tx/v1beta1/txs/${hash}`)
    if (r.ok) {
      const j = await r.json()
      if (j.tx_response) {
        if (j.tx_response.code !== 0) throw new Error(`tx ${hash} failed: ${j.tx_response.raw_log}`)
        return j.tx_response
      }
    }
    await new Promise((res) => setTimeout(res, 2000))
  }
  throw new Error(`tx ${hash} not found after 60s`)
}

function eventAttr(txr, type, key) {
  for (const ev of txr.events || []) {
    if (ev.type !== type) continue
    for (const a of ev.attributes) if (a.key === key) return a.value
  }
  throw new Error(`no ${type}.${key} in tx events`)
}

;(async () => {
  const secrets = JSON.parse(fs.readFileSync(path.join(ROOT, '.secrets/test-wallets.json'), 'utf8'))
  const buyer = secrets.buyer || secrets.wallets?.buyer
  const sdk = new MetaEarthSDK({ config: { network: 'testnet' } })
  await sdk.initialize()
  const hc = sdk.httpClient
  const origPost = hc.post.bind(hc)
  hc.post = async (url, data, cfg) => {
    const r = await origPost(url, data, cfg)
    if (url.includes('/cosmos/tx/v1beta1/txs')) {
      const tr = (r.data || r).tx_response || {}
      if (tr.code) throw new Error(`broadcast rejected code ${tr.code}: ${tr.raw_log}`)
    }
    return r
  }
  const acct = await sdk.wallet.importWallet({ mnemonic: buyer.mnemonic, addressType: 'eth' })
  if (acct.address !== buyer.address) throw new Error('imported address mismatch')
  console.log('signer', acct.address)

  const out = fs.existsSync(OUT) ? JSON.parse(fs.readFileSync(OUT, 'utf8')) : { chain_id: 'mechain_400-1' }

  if (!out.code_id) {
    const storeHash = await sdk.contract.storeCode({ sender: acct.address, wasmByteCode: new Uint8Array(fs.readFileSync(WASM)) })
    console.log('store tx', storeHash)
    const txr = await waitTx(storeHash)
    out.store_tx = storeHash
    out.code_id = Number(eventAttr(txr, 'store_code', 'code_id'))
    console.log('code id', out.code_id)
    fs.writeFileSync(OUT, JSON.stringify(out, null, 2))
  }

  if (!out.contract) {
    const instHash = await sdk.contract.deployContract({ sender: acct.address, codeId: out.code_id, initMsg: {}, label: 'undertow-probe', admin: acct.address })
    console.log('instantiate tx', instHash)
    const txr = await waitTx(instHash)
    out.instantiate_tx = instHash
    out.contract = eventAttr(txr, 'instantiate', '_contract_address')
    console.log('contract', out.contract)
    fs.writeFileSync(OUT, JSON.stringify(out, null, 2))
  }
  console.log(JSON.stringify(out, null, 2))
})().catch((e) => { console.error('ERROR', e?.message || e); process.exit(1) })
