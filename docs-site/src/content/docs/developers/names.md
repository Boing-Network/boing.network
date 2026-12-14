---
title: .boing names
description: Register, renew and resolve player names (label.boing) with the CLI, SDK or Boing Express. Rules, rent, timing and limits.
---

A **`.boing` name** is a human-readable label such as `alice.boing` that resolves to a 32-byte account. Games can use names as display names, as friend-list handles, or as a way to send to a player without pasting a 64-character address.

:::caution[Testnet only for now]
The name registry is live on **public testnet 6913** (from height **640**). It is **not** configured for the mainnet beta (no launch date set), so do not make names a hard requirement for launch. There is **no date yet** for names on mainnet: like every feature that is off in the beta, it needs its own review and is turned on later by a node release at an announced activation height.

A testnet reset deletes every registered name, so players must register again afterwards ([what a reset wipes](/start/what-is-boing/#what-a-testnet-reset-wipes)).
:::

## Rules

| Rule | Value |
|------|-------|
| Characters | `a-z`, `0-9`, `-`; 3 to 32 characters. Input is trimmed and lowercased, and a trailing `.boing` is dropped |
| Not allowed | Leading or trailing `-`, `--`, purely numeric labels, or anything that looks like an address (`0x…`, 32+ hex characters) |
| Reserved | A short list such as `boing`, `admin`, `wallet`, `faucet`, `dex`, `testnet`, `mainnet` (`BOING_RESERVED_NAMES` in the SDK) |
| Rent per year (burned) | **10 BOING** for 3 characters, **5** for 4, **2** for 5, **1** for 6 or more |
| Term | 1 to 10 years per register or renew |
| Year | 15,768,000 blocks (about 365 days at 2 s blocks) |
| Grace period | 1,296,000 blocks (about 30 days) after expiry. Only the owner can renew during grace, and the name does not resolve |

Rent is **burned**, not paid to anyone. Releasing a name early gives no refund.

## How registration works

Registration is **commit then reveal**, so nobody watching the mempool can front-run a name you want:

1. **Commit.** Submit `BLAKE3("BOING_NAME_COMMIT_V1" ‖ u32le(len) ‖ label ‖ owner ‖ salt)` with a random 32-byte salt. Keep the salt.
2. **Wait** at least **1 block** after the commit is included.
3. **Register** (reveal the label and salt) within **43,200 blocks** (about one day) of the commit, or the commitment expires and you must commit again.

The CLI and SDK helpers below handle the hash and the wait for you.

## Claim a name

### Players: Boing Express

Players can claim, renew and set a primary name in the **Names** panel of [Boing Express](https://boing.express). This is the easiest path to point players at.

dApps **cannot** request name transactions through `boing_sendTransaction`. Express only accepts them from its own Names panel, so link players there rather than building a claim button.

### CLI

```bash
boing name check alice bob carol            # availability and yearly rent (up to 25)
boing name claim alice --years 1 --primary --secret-file ./key.hex
boing name renew alice --years 2 --secret-file ./key.hex
boing name resolve alice.boing
boing name reverse 0x<64-hex address>
```

`claim` commits, waits, then registers. Other subcommands: `info`, `owned`, `transfer`, `set-target`, `set-primary`, `release`.

### SDK (server or tools)

```ts
import {
  createClient, commitBoingName, registerBoingName, setBoingPrimaryName,
} from '@boing-network/boing-sdk';

const client = createClient('https://testnet-rpc.boing.network/');
const { salt } = await commitBoingName(client, secretKey, 'alice');
// Wait for the commit to be included and at least one more block.
await registerBoingName(client, secretKey, { name: 'alice', salt, years: 1 });
await setBoingPrimaryName(client, secretKey, 'alice');
```

Lower-level builders (`buildNameCommitTransaction`, `buildNameRegisterTransaction`, `buildNameRenewTransaction`, `buildNameTransferTransaction`, `buildNameSetTargetTransaction`, `buildNameSetPrimaryTransaction`, `buildNameReleaseTransaction`) return unsigned transactions if you sign elsewhere.

## Read names in your game

| Need | SDK | RPC |
|------|-----|-----|
| Name → address | `client.resolveName('alice')` | `boing_resolveName` |
| Address → display name | `client.reverseName(addr)` | `boing_reverseName` |
| Availability and rent | `client.checkNames([...])` | `boing_checkNames` |
| Full record and registry params | `client.getNameInfo('alice')` | `boing_getNameInfo` |
| Names an address owns | `client.namesOwnedBy(addr)` | `boing_namesOwnedBy` |

`resolveBoingRecipient(client, input)` accepts either a 64-hex address or a name and returns the address, which is handy for "send to player" fields. `reverseName` only returns a primary name that still resolves back to that address, so it is safe to show as a verified display name.

Only **active** names resolve. A name in grace or expired returns nothing, so fall back to a short address in your UI.

## Further reading

- Wire format of the name payloads (variants 13 to 19): [BOING-SIGNED-TRANSACTION-ENCODING.md](https://github.com/Boing-Network/boing.network/blob/main/docs/BOING-SIGNED-TRANSACTION-ENCODING.md)
- RPC details: [RPC-API-SPEC.md](https://github.com/Boing-Network/boing.network/blob/main/docs/RPC-API-SPEC.md) (Name registry)
