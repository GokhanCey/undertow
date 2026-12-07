// Runs Undertow flows on ME Hub testnet with the local test wallets and appends
// every call (success and expected failure) to deployments/testnet-runs.json.
// Usage: node run-flow.cjs <happy|rejections|default-start|default-finish|cancel>
const fs = require('fs')
const path = require('path')
const { ROOT, makeSdk, smart, exec } = require('./chain.cjs')

const DEP = JSON.parse(fs.readFileSync(path.join(ROOT, 'deployments/testnet.json'), 'utf8'))
const RUNS = path.join(ROOT, 'deployments/testnet-runs.json')
const C = DEP.contract
const coin = (n) => [{ denom: 'umec', amount: String(n) }]
const runs = fs.existsSync(RUNS) ? JSON.parse(fs.readFileSync(RUNS, 'utf8')) : []

async function step(label, sdk, who, addr, msg, funds = [], expectOk = true) {
  const r = await exec(sdk, addr[who], C, msg, funds)
  const rec = { at: new Date().toISOString(), label, signer: who, msg, funds, expect: expectOk ? 'success' : 'failure', ...r }
  runs.push(rec)
  fs.writeFileSync(RUNS, JSON.stringify(runs, null, 2))
  const pass = r.ok === expectOk
  console.log(`${pass ? 'PASS' : 'UNEXPECTED'}  ${label}: ${r.ok ? 'ok ' + r.hash + ' ' + JSON.stringify(r.attrs) : 'failed: ' + r.error}`)
  if (!pass) throw new Error(`unexpected result for ${label}`)
  return r
}

const latestId = async () => (await smart(C, { recent_deals: { limit: 1 } })).data.deals[0].id
const nowSec = () => Math.floor(Date.now() / 1000)

;(async () => {
  const which = process.argv[2]
  const { sdk, addr } = await makeSdk()
  const create = (who, payee, amount, deposit, maturityIn = 240, extra = {}) =>
    ({ create_deal: { payee: addr[payee], amount: String(amount), maturity: nowSec() + maturityIn, ...extra } })

  if (which === 'happy') {
    await step('create 0.10 MEC deal, 15% deposit', sdk, 'buyer', addr, create('buyer', 'seller', 10000000), coin(1500000))
    const id = await latestId()
    await step('seller accepts', sdk, 'seller', addr, { accept_deal: { id } })
    await step('buyer pays in full', sdk, 'buyer', addr, { pay_deal: { id } }, coin(10000000))
    console.log('deal', JSON.stringify((await smart(C, { deal: { id } })).data))
  } else if (which === 'rejections') {
    await step('wallet without ME ID cannot create', sdk, 'outsider', addr, create('outsider', 'seller', 10000000), coin(1500000), false)
    await step('cannot deal with a wallet without ME ID', sdk, 'buyer', addr, create('buyer', 'outsider', 10000000), coin(1500000), false)
    await step('cannot deal with yourself', sdk, 'buyer', addr, { create_deal: { payee: addr.buyer, amount: '10000000', maturity: nowSec() + 240 } }, coin(1500000), false)
    await step('wrong deposit amount rejected', sdk, 'buyer', addr, create('buyer', 'seller', 10000000), coin(1000000), false)
    await step('create first deal (8.5M of 15M limit)', sdk, 'buyer', addr, create('buyer', 'seller', 10000000), coin(1500000))
    const id = await latestId()
    await step('second deal over the per-ME ID limit rejected', sdk, 'buyer', addr, create('buyer', 'seller', 10000000), coin(1500000), false)
    await step('only the seller can accept', sdk, 'buyer', addr, { accept_deal: { id } }, [], false)
    await step('seller rejects; deposit refunded', sdk, 'seller', addr, { reject_deal: { id } })
  } else if (which === 'default-start') {
    await step('create deal that will default', sdk, 'buyer', addr, create('buyer', 'seller', 10000000, 0, 200), coin(1500000))
    const id = await latestId()
    await step('seller accepts', sdk, 'seller', addr, { accept_deal: { id } })
    await step('claim before maturity+grace rejected', sdk, 'seller', addr, { claim_deposit: { id } }, [], false)
    const d = (await smart(C, { deal: { id } })).data
    console.log(`deal ${id}: cutoff ${d.cutoff} (${new Date(d.cutoff * 1000).toISOString()}); run default-finish after that`)
  } else if (which === 'default-finish') {
    const id = Number(process.argv[3])
    const cutoff = (await smart(C, { deal: { id } })).data.cutoff
    while (nowSec() <= cutoff + 6) await new Promise((r) => setTimeout(r, 3000))
    await step('late payment after cutoff rejected', sdk, 'buyer', addr, { pay_deal: { id } }, coin(10000000), false)
    await step('seller claims deposit', sdk, 'seller', addr, { claim_deposit: { id } })
    const did = (await smart(C, { deal: { id } })).data.payer_did
    console.log('exposure', JSON.stringify((await smart(C, { exposure: { did } })).data))
    await step('buyer settles the unpaid remainder', sdk, 'buyer', addr, { settle_default: { id } }, coin(8500000))
    console.log('exposure', JSON.stringify((await smart(C, { exposure: { did } })).data))
    console.log('stats', JSON.stringify((await smart(C, { stats: { did } })).data))
  } else if (which === 'cancel') {
    await step('create deal the seller never answers', sdk, 'buyer', addr, create('buyer', 'seller', 5000000), coin(750000))
    const id = await latestId()
    await step('cancel before the accept window ends rejected', sdk, 'outsider', addr, { cancel_expired: { id } }, [], false)
    const acceptBy = (await smart(C, { deal: { id } })).data.accept_by
    while (nowSec() <= acceptBy + 6) await new Promise((r) => setTimeout(r, 3000))
    await step('seller accepting after the window rejected', sdk, 'seller', addr, { accept_deal: { id } }, [], false)
    await step('anyone cancels the expired deal; deposit back to buyer', sdk, 'outsider', addr, { cancel_expired: { id } })
  } else {
    console.log('usage: node run-flow.cjs <happy|rejections|default-start|default-finish ID>')
  }
})().catch((e) => { console.error('ERROR', e?.message || e); process.exit(1) })
