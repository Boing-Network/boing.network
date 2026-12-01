# LP vault v3 (pairing set at deploy)

Source: `crates/boing-execution/src/native_lp_vault_v3.rs` · SDK: `boing-sdk/src/boingLpVaultV3.ts` · script: `scripts/lp-vault-v2-testnet.mjs deploy-v3`

v3 is the [LP vault v2](NATIVE-LP-VAULT-V2.md) runtime with one change: the pairing (`pool`, `token_a`, `token_b`) is written **by the deploy transaction itself**, and there is **no `configure` entry point**.

## Why

v2's `configure` is first-writer-wins (security review M14). Between the deploy and the deployer's `configure`, anyone could pair the new vault with a pool of their choosing, so v2 operators must deploy and configure in one Batch. v3 removes the window: the deploy payload carries init code that validates and stores the pairing, then returns the runtime. The vault never exists unpaired, and nothing can change the pairing afterwards.

## Deploy

```text
payload = 0xFD ‖ 0x7F pool ‖ 0x7F token_a ‖ 0x7F token_b ‖ tail
```

`tail` does not depend on the pairing (`NATIVE_LP_VAULT_V3_INIT_TAIL_HEX` in the SDK, generated from Rust). Deploy with purpose `dapp` and the CREATE2 salt `"BOING_LP_VAULT_V3"` (zero-padded). The pairing is part of the CREATE2 preimage, so each `(deployer, pool, token_a, token_b)` has its own address, and an address that matches `predictBoingLpVaultV3Address(deployer, pairing)` proves both the code and the pairing without an RPC call (`isBoingLpVaultV3For`).

The init code faults (the deploy fails, nothing is created) unless `pool`, `token_a` and `token_b` are non-zero and the tokens differ. It emits one log: topic0 `"BOING_LP_VAULT_V3_CREATED"`, topic1 = deployer, data = `pool ‖ token_a ‖ token_b`.

```ts
import { buildBoingLpVaultV3DeployTransaction } from '@boing-network/boing-sdk';
const { tx, vaultHex } = buildBoingLpVaultV3DeployTransaction({ nonce, senderHex, poolHex, tokenAHex, tokenBHex });
```

```bash
node scripts/lp-vault-v2-testnet.mjs deploy-v3            # dry run (signs + simulates)
BOING_SECRET_HEX=… node scripts/lp-vault-v2-testnet.mjs deploy-v3 --send
```

## Selectors, storage, logs

Same as v2 except `0xC0` is gone (it faults like any unknown selector):

| Selector | Words after selector |
|---|---|
| `0xC1` deposit | `amount_a`, `amount_b`, `min_shares`, `deadline` -> shares minted |
| `0xC2` withdraw | `shares`, `min_a`, `min_b`, `deadline` |
| `0xC3` transfer_shares | `to`, `amount` |

Storage keys (`k[31]` = `0xe1` configured, `0xe2` pool, `0xe3` token A, `0xe4` token B, `0xe5` total shares, `0xe6` lock; shares at `holder XOR "BOING_LP_VAULT_V2_SHARES"`) and deposit / withdraw / transfer log topics are unchanged, so every `*BoingLpVaultV2*` encoder, quote, flow and state reader works on a v3 vault, and indexers decode v3 events as v2. The deposit and withdraw flows and safety properties are described in [NATIVE-LP-VAULT-V2.md](NATIVE-LP-VAULT-V2.md#flow).

## Tested (`native_lp_vault_v3::tests`)

- The deploy stores the pairing and installs the configure-less runtime; `configure` from anyone (including the deployer) faults and leaves the pairing as deployed.
- Init rejects a zero pool, zero token or identical tokens.
- Deposit, withdraw and share transfers work with custody pools v8, v9, v10, v11 and v12.
- The full deploy path (`ContractDeployWithPurpose`, purpose `dapp`, CREATE2 salt) creates the vault at the predicted address and passes deploy QA; the init log is emitted.
- The SDK payload and CREATE2 address match the Rust builder (`boing-sdk/tests/boingLpVaultV3.test.ts`, vectors from `cargo test -p boing-cli`).
- v2 bytecode is byte-identical to before (the generated SDK hex is checked by `cargo test -p boing-cli`).

## Status

Not deployed on the public testnet yet. The canonical testnet vault is still the v2 vault in [NATIVE-LP-VAULT-V2.md](NATIVE-LP-VAULT-V2.md#public-testnet). New vaults should use v3.
