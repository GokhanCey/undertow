// Sends 0.02 MEC from the buyer test wallet to the outsider test wallet so the
// outsider has an on-chain account and its rejections come from the contract.
const { makeSdk, waitTx } = require('./chain.cjs')
;(async () => {
  const { sdk, addr } = await makeSdk(['buyer', 'outsider'])
  const hash = await sdk.transaction.transfer({ fromAddress: addr.buyer, toAddress: addr.outsider, amount: [{ denom: 'umec', amount: '2000000' }] })
  const txr = await waitTx(hash)
  console.log('transfer', hash, 'code', txr.code)
})().catch((e) => { console.error('ERROR', e?.message || e); process.exit(1) })
