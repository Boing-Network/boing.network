# Native DEX pair directory (Boing VM)

> 👋 **Everyday users:** this is a specialist document. Start at [README.md](README.md) for user / developer / operator paths.
> 🛠️ **Developers:** keep this aligned with shipped code.
> 🛰️ **Operators:** treat the sections below as the working spec for this topic.


This document specifies the **pair directory** bytecode produced by `native_dex_factory_bytecode()` in `crates/boing-execution/src/native_dex_factory.rs`. It complements:

- [NATIVE-AMM-CALLDATA.md](./NATIVE-AMM-CALLDATA.md) — constant-product **pool** contract
- [BOING-NATIVE-DEX-CAPABILITY.md](./BOING-NATIVE-DEX-CAPABILITY.md#engineering-dex-style-products-on-boing-l1) — product / topology notes

## v2 pool factory and directory

Security review 2026-11 (H4): the v1 directory below is first-come with no code check, and the v1 create-and-seed factory takes pool bytecode from calldata, so anyone could register a malicious pool under a real pair. The **v2** pair (`crates/boing-execution/src/native_dex_v2.rs`) closes that:

- **Pool factory v2** (`native_dex_pool_factory_v2_bytecode`, CREATE2 salt `NATIVE_DEX_POOL_FACTORY_V2_CREATE2_SALT`). `create_pool(token_a, token_b, directory)`, selector **`0xC1`**, 128 bytes, callable only by the creator baked into the factory (any id via `native_dex_pool_factory_v2_bytecode_for`; deploy that one with a key you can sign with, on mainnet beta the genesis `treasury` key). The no-argument `native_dex_pool_factory_v2_bytecode` bakes in the keyless `PROTOCOL_TREASURY`, which no transaction can come from, so it can never create a pool; it exists for QA checks and SDK vectors. SDK: `nativeDexPoolFactoryV2BytecodeHexFor(creator)`. The XOR pair salt below can be collided by another pair, and the directory comes from calldata, so open creation let anyone block a real pair permanently. The pool code is **embedded** in the factory (pool v12), never read from calldata. It CREATE2s the pool at salt `token_a XOR token_b XOR domain` (one pool per unordered pair, address from `native_dex_v2_pool_address`), calls `set_tokens`, `set_swap_fee_bps(30)` and `set_fee_admin(0x4e4f46454541444d494e…01)` (keyless, so the fee can never change), then `register_pair` on `directory`, logs `BOING_NATIVE_DEX_POOL_CREATED2` and returns the pool id. Any failure, including an existing pool for the pair, faults the call. ≈ 3.8M gas.
- **Directory v2** (`native_dex_directory_v2_bytecode(factory)`, salt `NATIVE_DEX_DIRECTORY_V2_CREATE2_SALT`). Same selectors, return data, logs and storage layout as v1 (existing indexers and `findNativeDexFactoryPoolByTokens` read it unchanged), but `register_pair` faults unless `CALLER` is the factory baked into the code, and every rejection **faults** instead of a soft `STOP`.

Deploy the factory first, then the directory built for the factory's address. Users seed in one batch: approve the predicted pool on both tokens, `create_pool`, then the pool's `add_liquidity`. Because every pool is the same canonical code with the same fee, creating a pair before someone else gains nothing. On mainnet beta the v1 directory and v1 create-and-seed factory are blocklisted at genesis.

The rest of this document specifies **v1**.

## Why this exists

**This bytecode** is a **registry**, not a deployer: each pool is deployed with a **`ContractDeploy` / `ContractDeployWithPurpose` transaction** (optional CREATE2 salt), then optionally **`register_pair`**. That keeps new pool bytecode on the **signed deploy + QA** path operators already use.

**VM nuance:** The interpreter **does** implement **`CREATE2` (`0xf5`)** for in-execution child deploys when storage supports it (`crates/boing-execution/src/interpreter.rs` → `apply_in_tx_create2`). There is **no EVM-style saltless `CREATE`** opcode. For **one-approval pool create**, use the separate **create-and-seed** factory ([NATIVE-DEX-CREATE-AND-SEED.md](./NATIVE-DEX-CREATE-AND-SEED.md)): it CREATE2s a custody pool from calldata-supplied runtime, calls `set_tokens`, and may `CALL` this directory’s `register_pair`. This **shipping** directory stays register-only for predictable tooling and manifests.

The supported pattern is:

1. Deploy each **native CP pool** with `ContractDeploy` (+ optional Create2 salt per pool template — see native AMM docs).
2. Deploy **one** pair-directory contract (this spec) with `ContractDeploy` (+ `NATIVE_DEX_FACTORY_CREATE2_SALT_V1` for a canonical address).
3. Call **`register_pair`** on the directory to publish `(token_a, token_b, pool_account_id)` for indexers and dApps.

Lookup by token pair is **off-chain** in the protocol: scan **`Log3`** events (`nativeDexFactoryLogs` in **boing-sdk**), or index `get_pair_at` / storage locally. On-chain **O(1) map (token_a, token_b) → pool** would require a hash opcode or unbounded search in bytecode; neither is assumed here.

**SDK helper:** `findNativeDexFactoryPoolByTokens` reads `pairs_count` from storage, then runs **`boing_simulateTransaction`** for each `get_pair_at(i)` until a matching `(token_a, token_b)` pair is found (either order). Use a **low** `maxPairsToScan` on busy RPCs. **Tutorial:** `examples/native-boing-tutorial/scripts/deploy-native-dex-directory.mjs` deploys the directory (and optionally registers a pool).

## Limits

- At most **4096** entries (`NATIVE_DEX_FACTORY_MAX_PAIRS`). Further `register_pair` calls **stop** without state change (same silent failure style as invalid native AMM calls).
- **Unordered pair uniqueness:** `register_pair` stores an occupancy key `token_a XOR token_b XOR domain`. A second register for the same unordered pair (either token order) **stops** without appending. Zero `token_a` / `token_b` / `pool` also abort. Redeploy the directory bytecode to pick this up on an existing chain.
- Still **permissionless** (no owner/bond gate and **no on-chain pool code-hash check** — the VM has no `ExtCodeHash`, so a template-hash gate needs a new activation-gated opcode or an off-chain / create-and-seed allowlist). Clients **must** trust only known AMM code hashes (v8+) and prefer discovery filters (`minReserveProduct`, hide zero-reserve). Unordered-pair uniqueness + zero checks are on-chain.

## Calldata

All layouts use **32-byte words** (selector in the **low byte** of word0), like reference token / native AMM.

| Selector | Byte | Calldata length | Purpose |
|----------|------|-----------------|--------|
| `register_pair` | `0xD0` | **128** | Word0 selector; word1 `token_a`; word2 `token_b`; word3 `pool` |
| `pairs_count` | `0xD1` | **32** | Returns **32** bytes: count as a word (low **8** bytes) |
| `get_pair_at` | `0xD2` | **64** | Word0 selector; word1 index (**u64** in low **8** bytes). Returns **96** bytes: `token_a`, `token_b`, `pool` |

## Storage layout

- **Count** — `native_dex_factory_count_key()`: one word; number of registered pairs.
- **Triplet** *i* (0-based) — keys `native_dex_factory_triplet_base_word() + (i * 4 + f)` for `f ∈ {0,1,2}` (token_a, token_b, pool). Arithmetic is **256-bit** unsigned.

## Logs

Successful **`register_pair`** emits **`Log3`**:

- **topic0** — `NATIVE_DEX_FACTORY_TOPIC_REGISTER`
- **topic1** — `token_a` (32-byte word)
- **topic2** — `token_b` (32-byte word)
- **data** — `pool` id (32 bytes)

## Tooling

- **Rust:** `cargo run -p boing-execution --example dump_native_dex_factory` — bytecode hex
- **TypeScript:** `boing-sdk` — `nativeDexFactory.ts` (calldata), `nativeDexFactoryPool.ts` (access lists, `fetchNativeDexFactoryPairsCount`, return-data decoders), `nativeDexFactoryLogs.ts` (`Log3` parsing), `create2.ts` (`predictNativeDexFactoryCreate2Address`)
- **Ledger router (optional):** [NATIVE-DEX-LEDGER-ROUTER.md](./NATIVE-DEX-LEDGER-ROUTER.md) — forward pool calls through one contract (**v1–v3** widths).
- **Two-hop swap router (optional):** [NATIVE-DEX-SWAP2-ROUTER.md](./NATIVE-DEX-SWAP2-ROUTER.md) — two sequential pool **`Call`**s in one tx (`nativeDexSwap2Router.ts`).

## Routers and liquidity lockers

A **router** that **`Call`s** a pool forwards **`Caller` = router**, which breaks **v2/v4** native pools that **`transfer` output to `Caller`**. Users should **call the pool directly** from the signer for token-hook pools, or use **v1/v3** ledger-style pools when experimenting with nested calls.

**Liquidity locker** semantics (time locks, LP NFTs, etc.) are **not** part of this bytecode; they require additional programs and/or pool surface changes.
