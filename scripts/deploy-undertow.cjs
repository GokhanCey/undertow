// Uploads and instantiates the Undertow contract on ME Hub testnet (signed by
// the local "buyer" test wallet, which becomes admin). Testnet timings are
// minutes, not days, so the whole flow can be demoed live.
const fs = require('fs')
const path = require('path')
const { ROOT, makeSdk, waitTx, eventAttr } = require('./chain.cjs')

const WASM = path.join(ROOT, 'contracts/undertow/target/wasm32-unknown-unknown/release/undertow.wasm')
const OUT = path.join(ROOT, 'deployments/testnet.json')

const INIT = {
  admin: null,
  denom: 'umec',
  default_deposit_bps: 1500,
  min_deposit_bps: 500,
  max_deposit_bps: 5000,
  exposure_limit: '15000000', // 0.15 MEC per ME ID
  min_amount: '1000000', // 0.01 MEC
  accept_window_secs: 120,
  grace_secs: 120,
  min_maturity_secs: 180,
  max_maturity_secs: 30 * 86400,
  min_kyc_level: 1, // testnet ME IDs are KYC level 1; mainnet would use 2
}

;(async () => {
  const { sdk, addr } = await makeSdk(['buyer'])
  const out = fs.existsSync(OUT) ? JSON.parse(fs.readFileSync(OUT, 'utf8')) : { chain_id: 'mechain_400-1' }
  if (!out.code_id) {
    const hash = await sdk.contract.storeCode({ sender: addr.buyer, wasmByteCode: new Uint8Array(fs.readFileSync(WASM)) })
    const txr = await waitTx(hash)
    if (txr.code) throw new Error(txr.raw_log)
    out.store_tx = hash
    out.code_id = Number(eventAttr(txr, 'store_code', 'code_id'))
    console.log('code id', out.code_id, 'tx', hash)
    fs.writeFileSync(OUT, JSON.stringify(out, null, 2))
  }
  if (!out.contract) {
    const hash = await sdk.contract.deployContract({ sender: addr.buyer, codeId: out.code_id, initMsg: INIT, label: 'undertow', admin: addr.buyer })
    const txr = await waitTx(hash)
    if (txr.code) throw new Error(txr.raw_log)
    out.instantiate_tx = hash
    out.contract = eventAttr(txr, 'instantiate', '_contract_address')
    out.admin = addr.buyer
    out.config = INIT
    console.log('contract', out.contract, 'tx', hash)
    fs.writeFileSync(OUT, JSON.stringify(out, null, 2))
  }
  console.log(JSON.stringify(out, null, 2))
})().catch((e) => { console.error('ERROR', e?.message || e); process.exit(1) })
