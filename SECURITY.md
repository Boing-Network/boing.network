# Security policy

## Reporting a vulnerability

Please report security problems privately through a
[GitHub security advisory](https://github.com/Boing-Network/boing.network/security/advisories/new)
on this repository. Only you and the maintainers can see it. Do not open a public issue or pull request.

Include what you found, where, and steps we can follow to reproduce it. We aim to acknowledge a report within
two working days. We publish details 90 days after the report, or sooner once a fix has shipped and we agree with you.

## Bug bounty

Valid, reproducible reports are paid in BOING. Scope, reward tiers and payout rules are on the
[bug bounty page](https://boing.network/bug-bounty), and every award is recorded in the public
[awards ledger](docs/BUG-BOUNTY-AWARDS.md).

## Supported versions

| Component | Supported |
|-----------|-----------|
| `boing-node` / `boing` CLI | The latest release tag and `main` |
| `@boing-network/boing-sdk` | The latest published version on npm |
| Mainnet beta (chain 6914) | The release named in the launch post and any later release |
| Public testnet (chain 6913) | Best effort; testnet-only issues are outside the bounty |

## Verifying release binaries

Each tagged release includes a `SHA256SUMS` file and a signed build-provenance attestation. To check a download:

```bash
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify release-linux-x86_64.zip --repo Boing-Network/boing.network
```
