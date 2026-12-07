# scripts

Node scripts for deploying and exercising the contracts on ME Hub testnet (`mechain_400-1`).

## SDK setup

`meta-earth-js-sdk` isn't on npm anymore, so we build it from source. It also signs with the mainnet chain id (`me-chain`) no matter which network you pick, so testnet rejects every tx. The patch makes it read `globalThis.ME_CHAIN_ID` first.

```sh
cd scripts
git clone https://github.com/openmetaearth/meta-earth-js-sdk vendor/meta-earth-js-sdk
cd vendor/meta-earth-js-sdk
git checkout a56f3e936396de8689c2fc8667ad7306765eee9f
git apply ../../patches/meta-earth-js-sdk-chain-id.patch
npm install --ignore-scripts --legacy-peer-deps
npx vite build
cd ../.. && npm install
```

## Test wallets

`node create-test-wallets.mjs` makes buyer / seller / outsider wallets and writes them to `.secrets/test-wallets.json` (git-ignored). Get MEC and a testnet ME ID for buyer and seller from https://www.mec.me/en-US/faucet.

## Contracts

Build with Rust 1.78 (newer toolchains emit wasm features the chain's VM rejects):

```sh
cd contracts/undertow
cargo test
cargo build --release --target wasm32-unknown-unknown
```

## Run

- `node deploy-undertow.cjs` uploads + instantiates, writes `deployments/testnet.json`
- `node run-flow.cjs happy|rejections|cancel|default-start|default-finish <id>` runs scenarios and logs every call to `deployments/testnet-runs.json`
- `node testbench-server.cjs` then open http://localhost:8787 for the test bench page (signs locally, keys stay in the node process)
