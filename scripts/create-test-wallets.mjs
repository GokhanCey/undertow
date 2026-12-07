// Creates the three Undertow test wallets on ME testnet and stores their
// recovery phrases in ../.secrets/test-wallets.json (git-ignored).
// Only addresses are printed. Refuses to overwrite existing wallets.
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { MetaEarthSDK } from 'meta-earth-js-sdk';

const out = new URL('../.secrets/test-wallets.json', import.meta.url);
if (existsSync(out)) {
  console.error('Test wallets already exist; not overwriting.');
  process.exit(1);
}

const sdk = new MetaEarthSDK({ config: { network: 'testnet' } });
await sdk.initialize();
const roles = {
  buyer: 'Gokhan (testnet ME ID)',
  seller: 'Deniz (testnet ME ID)',
  outsider: 'fresh wallet with no ME ID (rejection tests)',
};

const wallets = {};
for (const [role, note] of Object.entries(roles)) {
  const w = await sdk.wallet.createMnemonicWallet(undefined, 0, 'eth');
  wallets[role] = { note, address: w.address, addressType: w.addressType, mnemonic: w.mnemonic };
}

mkdirSync(new URL('../.secrets/', import.meta.url), { recursive: true });
writeFileSync(out, JSON.stringify(wallets, null, 2));
for (const [role, w] of Object.entries(wallets)) console.log(`${role.padEnd(8)} ${w.address}  (${w.addressType}) - ${w.note}`);
