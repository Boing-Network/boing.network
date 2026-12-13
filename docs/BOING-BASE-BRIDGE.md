# Boing ↔ Base inventory-free bridge (testnet-first)

**Status:** Protocol txs, Base Sepolia contracts and a working relayer shipped in code. **Not live** on public testnet: the vault is not deployed and no activation height is set.  
**Preference:** No Boing-held market inventory · ~**0.5%** platform fee · Base-first · claims need **⌈2n/3⌉ of the consensus validators**; Base mints need ⌈2/3⌉ of the vault's attestor stake.

## What this is

| Direction | Source action | Destination action |
|-----------|---------------|--------------------|
| Boing → Base | `BridgeLockToBase` (index **41**) locks native BOING in escrow (fee → treasury) | Validators ECDSA-sign; Base `BoingBridgeVault.mintWithAttestation` mints **bBOING** |
| Base → Boing | User `burnToBoing` on Base vault | Validators Ed25519-sign; `BridgeClaimFromBase` (index **42**) unlocks the burn's **net** amount from escrow to the recipient |

Boing does **not** pre-fund Base. Bridged supply is backed by escrowed native BOING.

## Activation (coordinated)

```bash
# Example only — H must be above tip; every validator/RPC node must agree
export BOING_BRIDGE_ACTIVATION_HEIGHT=H
# or: --bridge-activation-height H
```

Unset / `never` / `off` → **never admitted** (safe default on chain 6913 today).

Discovery: `boing_getNetworkInfo` / `boing_health` → `bridge_activation_height` (`null` = never).

## Wire / crypto

- Lock fee: `BRIDGE_FEE_BPS` = **50** (0.5%) to `PROTOCOL_TREASURY`; net escrowed under `bridge_escrow_account()`.
- Claim quorum: Ed25519 attestations over `boing.bridge.burn.v2` = `blake3(domain ‖ boing_chain_id ‖ source_chain_id ‖ burn_id ‖ burn_nonce ‖ recipient ‖ amount)` (integers little-endian; `amount` = the burn's `netAmount`). Every attester must be in the **consensus validator set pinned for the block**, one vote each, and at least ⌈2n/3⌉ of the **counting** validators must sign (1 of 1, 2 of 3, 3 of 4, …). In open-validator (anchor) mode only the active anchors count, the same members whose votes commit blocks; open-validator seats are permissionless, so letting them count would let anyone who bought ⌈2n/3⌉ seats unlock the escrow without the anchors. Without anchors every validator counts. Binding the Boing chain id means a testnet claim signed by validators that also run mainnet can't be replayed on mainnet.
  - *Changed 2026-12-13, before any activation:* the quorum used to be "≥ 2/3 of **all** bonded stake, any account". `Bond` is open to anyone, so a non-validator who bonded 2/3 of the stake (300 BOING on testnet at the time) could have signed claims alone and drained the escrow, while the zero-bond testnet anchor could never sign one. `boing_simulateTransaction` now pins the validator set too, so claims simulate the way they execute.
- **One paired Base chain per Boing chain:** mainnet **6914 ↔ Base mainnet 8453** only; every other Boing chain (testnet 6913, devnets) **↔ Base Sepolia 84532** only. Locks to, and claims from, any other chain are rejected at admission and execution, so test-network burns can never unlock mainnet escrow.
- The node needs its chain id to turn the bridge on (`BOING_CHAIN_ID`, or the signing chain id); without one it refuses to start with an activation height set.
- Base mint quorum: ECDSA over eth-signed mint digest; vault stake weights mirrored from Boing validators.

## Operator checklist (Nico)

Full commands: boing.finance [`docs/bridge-deploy-runbook.md`](https://github.com/Boing-Network/boing.finance/blob/main/docs/bridge-deploy-runbook.md).

1. Deploy the Base Sepolia vault and register the attestor in one run (`boing.finance/scripts/bridge/deploy-base-sepolia.sh`, Foundry keystore, dry run by default).
2. Run the relayer (`boing.finance/scripts/bridge/attest-relayer.mjs check`, then `run`) next to the validator, with the vault attestor key and the validator's Ed25519 key.
3. **Done in testnet-v0.1.35:** the release carries the claim quorum change and pins the testnet bridge at block **260,000** in the preset (`bridge_from`), so no node sets `BOING_BRIDGE_ACTIVATION_HEIGHT` by hand (a different value is refused). Before this, nodes without the change refused every claim from a zero-bond anchor.
4. Wire Finance env: vault + bBOING addresses (testnet only).

## Refs

- Finance contracts: `boing.finance/contracts/bridge/`
- Primitives: `crates/boing-primitives/src/bridge.rs`
- Execution: `Vm::execute_bridge_lock_to_base` / `execute_bridge_claim_from_base`
- Project pack: Project store `docs/boing-base-bridge-implementation.md`
