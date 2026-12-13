# Boing Network Hub

All-in-one **desktop application** for the Boing Network ecosystem, built with **Tauri 2** (Rust + web frontend). It bundles access to:

- **Observer** — Built-in block explorer: latest blocks and transactions, search, block, transaction and account pages (`src/views/observer/`). The full explorer with faucet and QA tools stays at [boing.observer](https://boing.observer).
- **Wallet** — Built-in wallet (`src/views/wallet/`, `src-tauri/src/wallet.rs`): create or import a recovery phrase or private key, several accounts, send and receive BOING and tokens, a token list with watched tokens, history. The same recovery phrase opens the same accounts in [Boing Express](https://boing.express).
- **Finance** — Built-in DEX screens (`src/views/finance/`, `src/lib/dex.ts`): swap with the wallet's account (BOING is wrapped automatically), add and remove liquidity (again wrapping BOING automatically), pools with reserves and your LP share, and a portfolio of token balances and LP positions. Pool creation, bridge and token tools stay at [boing.finance](https://boing.finance).
- **Validator** — The user's own testnet validator (`src/views/validator/`): run the node from the Hub, register it, and manage it (bond, unjail, deregister, claim). See below.
- **Testnet** — Built-in testnet portal (`src/views/testnet/`, `src/lib/portal.ts`): network status, faucet, Passport quests and badges, the public validator set ranked as a leaderboard with a manual server setup guide, developer quickstart and dApp registration, and the testnet profile. Portal actions are signed with the Hub wallet against the boing.network portal API; validator actions are on-chain transactions.

Users get a single window with a sidebar to switch between these apps. Every app is built into the Hub: they read the chain RPC directly through `@boing-network/boing-sdk`, and Testnet also calls the boing.network portal API (which allows CORS from the Hub's origins). No website is embedded; links to the Boing sites open in the system browser.

**Desktop app experience:** On launch, the app shows a short intro animation (optional “Don’t show intro on next launch”), then checks for updates (with progress if an update is downloading). If the user has not yet dismissed the welcome screen, they see **Open wallet**, **Register on testnet**, or **Continue exploring** (navigation helpers — the hub does not authenticate accounts); otherwise they go straight to the home dashboard. In the sidebar footer: **Welcome** reopens that screen; **Settings** offers “Show welcome on next launch”, “Show intro on next launch”, “RPC & diagnostics”, and “Check for updates”. The optional QA operator token is kept in the OS credential store. The process plugin is used to relaunch the app after an update is installed.

## Built-in validator node

The **Validator** app in the sidebar runs a testnet validator from the Hub (`src-tauri/src/node_runner.rs`, `src/views/validator/`, `src/lib/node.ts`). Testnet → Validators stays public: the validator set as a leaderboard and the server guide.

- **Install node** downloads the official `boing-node` from the `NODE_RELEASE` GitHub release (Linux x86-64, macOS Apple silicon, Windows x86-64), checks it against the SHA-256 compiled into the Hub (`NODE_RELEASE_SHA256`, updated with `NODE_RELEASE` from the release `SHA256SUMS`) and stores it under the app data dir (`node/bin/<release>/`). Chain data is in `node/data/`, output in `node/node.log` (rotated at 20 MB).
- A **setup wizard** (`SetupWizard.tsx`) takes a first-time user through five screens, one step each: install, start (fast start or full sync), sync, get BOING for the bond, register. It moves on by itself as each step completes, and funding can be done while the node syncs. Once the node is registered (or the user picks "Skip setup", e.g. to register a node on a server), the Validator app shows the dashboard instead: status, stats and charts, with tips and settings (keep awake, data folder, ports, log, start over from snapshot) folded under **Tips and settings** (`NodeParts.tsx`).
- **Fast start** (`src-tauri/src/node_snapshot.rs`): when the node has no chain data yet and a snapshot is published (rolling GitHub release `snapshot-testnet`: `SNAPSHOT.json`, `SHA256SUMS`, `boing-testnet-snapshot.tar.gz`), the Hub offers to download it, checks its SHA-256 (re-reading the manifest once if it straddled the daily refresh), unpacks only files and folders into `node/data/`, then starts the node. **Start over from the latest snapshot** replaces existing data but keeps `p2p_identity.key`, the validator vote-safety files and `blobs/`. Syncing from genesis stays available.
- **Start my node** creates a node key on first use, keeps it in the OS credential store (never on disk or in webview storage), and starts `boing-node --validator --chain-id 6913` with the bootnode and open-validator settings from the validator guide, the key passed through the environment. RPC is on `127.0.0.1:8545` and P2P on TCP 4001 by default; **Change ports** sets others (for a computer that already runs a node). Start checks both ports first and says which one is taken. While the node runs, the Hub keeps the computer from sleeping (Windows `SetThreadExecutionState`, macOS `caffeinate`, Linux `systemd-inhibit`; the display can still turn off), unless the user turns that off.
- **Registering** the Hub's node signs the registration proof with the stored key, so nothing is copied or pasted; the wizard enables it once the node is synced and funded. The dashboard's "Register a node" form also takes a pasted or generated key for a node on a server. The funding step shows the balance against the bond plus fees, a one-click faucet claim (20 BOING a day) and the Discord top-up route.
- **Sync status in plain words** (`SyncStatus`, `NodeProblems`): a progress bar with an estimate, "loading the saved chain" with a percentage read from the node log while a restarted node reloads saved blocks (a minute or two from node testnet-v0.1.27), and short callouts only when something is wrong: no block for 10 minutes, no peer for 3, a slow load. Known failures in the node log (port in use, disk full, access denied, bootnode unreachable, data folder in use by another node, damaged saved data) are named with a fix, and the last two get a one-click button (`diagnoseLog` in `src/lib/node.ts`). Before every start the Hub stops any node left running from its own `bin/` folder (an orphan from a crash or an app update). After a Hub update that moves to a newer node release, the Hub downloads it and restarts the node by itself, and deletes older release binaries.
- The node keeps running while the window is closed to the tray and restarts when the Hub opens if it was running. **Stop node** and **Quit** kill it (the node ignores a normal stop signal).
- Charts (`src/components/charts/`, plain SVG, no chart library): on-chain uptime over time with the 90% line, blocks behind the network, proposed vs missed in the liveness window, and the reward pool payout curve. Uptime and sync history are recorded by the Hub in localStorage while it is open (`src/lib/validatorHistory.ts`), since the chain keeps no per-validator history. Testnet → Validators shows uptime bars in the leaderboard.
- The dashboard shows sync progress against the public RPC, peers, process uptime, and from `boing_getValidators`: status, on-chain uptime, missed and proposed blocks in the liveness window, and bond. It also shows the mainnet beta reward rules: 0 BOING at the beta (only the team validator runs and the staking reward pool pays nothing until outside validators can join), plus an estimate under the pool rule (`docs/BOING-STAKING-REWARD-POOL.md`), clearly labelled as not a promise.

When a new node release ships, update `NODE_RELEASE` in both `src-tauri/src/node_runner.rs` and `src/views/testnet/validatorGuide.ts` (and the bootnodes in both if they change), then run `npm run node-checksums:write` in `desktop-hub/` to refresh `NODE_RELEASE_SHA256` from the release's `SHA256SUMS` (cross-checked against GitHub's asset digests), and commit both. Desktop Hub CI and the Hub release workflow run `scripts/check-node-checksums.mjs` and fail if the checksums or the two `NODE_RELEASE` values disagree; a Hub with wrong checksums would refuse to install its node.

## Prerequisites

- **Node.js** 18+ and **npm** (or pnpm/yarn)
- **Rust** (latest stable): [rustup](https://rustup.rs/)
- **Tauri 2 system deps**: [Tauri — Prerequisites](https://v2.tauri.app/start/prerequisites/)

If on Windows you see **"An Application Control policy has blocked this file" (os error 4551)** when running `tauri dev` or `tauri build`, allow Rust/cargo build scripts in your security policy (e.g. Windows Defender Application Control or corporate policy), or run from a path/folder that is not restricted.

**Installed app won’t open (shortcut does nothing, no process in Task Manager):** The app may be exiting immediately. On Windows it writes a **crash log** when it fails: check `%LOCALAPPDATA%\network.boing.hub\crash-log.txt` (e.g. open Run → `%LOCALAPPDATA%\network.boing.hub` and open `crash-log.txt`). Install or repair the **WebView2** runtime from [Microsoft’s WebView2 page](https://developer.microsoft.com/en-us/microsoft-edge/webview2/) (Evergreen Standalone Installer). If the log shows a path or permission error under that folder, try running the app once as Administrator so the folder can be created, then run normally. You can also check **Event Viewer** → Windows Logs → Application for a crash entry.

## Quick start

The hub depends on **`boing-sdk`** via `file:../boing-sdk`. The SDK’s `dist/` is committed in this monorepo (`!boing-sdk/dist/` in the root `.gitignore`); still run `npm run build` in `boing-sdk` after SDK source changes so Node resolves a fresh build, then install the hub:

```bash
cd boing-sdk && npm install && npm run build && cd ../desktop-hub
npm install
```

Generate app icons (required for build; use the repo favicon):

```bash
npm run tauri icon public/favicon.svg
```

Run in development:

```bash
npm run tauri:dev
```

Build for production:

```bash
npm run tauri:build
```

Outputs (installers and binaries) are under `src-tauri/target/release/` and `src-tauri/target/release/bundle/`.

## Configuration

The chain RPC and portal URLs are set in `src/config.ts` and `src/lib/portal.ts` and can be overridden with env vars at build time:

| Variable | Default | Description |
|----------|---------|-------------|
| `VITE_CHAIN_RPC_URL` | `https://testnet-rpc.boing.network` | Chain RPC for the built-in apps |
| `VITE_WBOING` | canonical testnet wBOING | Wrapped BOING token used by Finance swaps |
| `VITE_CUSTODY_ROUTER` | canonical testnet custody router | Router for token/token swaps |
| `VITE_PORTAL_URL` | `https://boing.network` | Testnet portal API (`/api/portal`, `/api/passport`) |

Example for local/staging:

```bash
VITE_CHAIN_RPC_URL=http://127.0.0.1:8545 npm run tauri:dev
```

## Project layout

```
desktop-hub/
  src/                 # Vite + React frontend (hub shell)
    config.ts          # App URLs
    App.tsx            # Phase flow (intro → update → welcome/app) + sidebar
    lib/               # Storage helpers (welcome, intro) + RPC/keychain config
    components/        # Intro, UpdateOverlay, HubFooter, AppIcons
    hooks/             # useUpdateCheck
    views/             # Home, Embed, Welcome
  src-tauri/           # Tauri 2 Rust backend
    tauri.conf.json    # Window, build, bundle config
    capabilities/     # Permissions (e.g. shell open)
    src/               # Rust entry (lib.rs, main.rs)
    icons/             # App icons (generate with `tauri icon`)
  public/
    favicon.svg        # Used for icon generation and shell branding
```

## Wallet security

- **Where the secret lives:** the recovery phrase (or imported private key) is encrypted with a key derived from the wallet password (Argon2id, 64 MiB, 3 passes) using XChaCha20-Poly1305. The encrypted vault is stored in the OS credential store (Windows Credential Manager, macOS Keychain, Secret Service on Linux) under `network.boing.hub` / `wallet-vault`.
- **Signing:** only the Rust side decrypts the vault. The UI builds each transaction with boing-sdk, simulates it unsigned, and asks the `wallet_sign` command to sign the 32-byte signing hash. Private keys never reach the webview. The phrase is shown only once at creation, or later after the password is typed again.
- **Locking:** the decrypted secret is dropped after 15 minutes without use, after 10 minutes without any input in the Hub, or when the user locks the wallet.
- **Derivation:** BIP-39 with an empty passphrase, then SLIP-0010 ed25519 at `m/44'/1112492366'/<account>'/0'/0'`, the same as Boing Express. `cargo test -p boing-network-hub wallet` checks this against Express's golden vectors in `src-tauri/tests/fixtures/`.

## Auto-updates

The hub uses [Tauri’s updater plugin](https://v2.tauri.app/plugin/updater/): **Rust** (`tauri-plugin-updater` in `Cargo.toml` + `lib.rs`), **`tauri.conf.json`** (`bundle.createUpdaterArtifacts`, `plugins.updater.pubkey` + `endpoints`), and **capabilities** (`updater:default` on **both** `main` and `splashscreen` — the cold-start check runs in the splash window).

- On first launch (after intro), the app checks for updates with a **network timeout** so offline or slow networks do not hang indefinitely.
- **Settings → Check for updates** shows **“You’re on the latest version”** when nothing newer is available, or a **dismissible error** if the check fails.
- When an update is found, the UI shows progress; after install, **`tauri-plugin-process`** relaunches the app (Windows uses **passive** install mode by default).

**Update manifest URLs:** Primary endpoint is **`https://boing.network/hub-updater/latest.json`** (copied from each hub GitHub Release by CI so it stays correct even when this repo’s GitHub “latest” release is not the desktop app). Fallback: `…/releases/latest/download/latest.json`.

After each **`desktop-hub/v*`** release, the workflow **sync-updater-manifest-to-website** downloads that tag’s `latest.json` into **`website/public/hub-updater/latest.json`** and pushes to `main`. If that push fails (e.g. branch protection), allow **GitHub Actions** to push to `main` or use a token with bypass.

**Signing:** Updates are signed with a minisign keypair. The **public** key is in `tauri.conf.json`. The **private** key must **never** be committed (`desktop-hub/.tauri/` is gitignored). Release CI reads it from GitHub Secrets (see below). To generate a new pair locally (empty password example):

```bash
cd desktop-hub
# Unset CI in some shells if the CLI prompts incorrectly
npx @tauri-apps/cli@2 signer generate -w .tauri/boing-hub.key -f -p ""
# Paste contents of .tauri/boing-hub.key.pub into plugins.updater.pubkey in tauri.conf.json
```

## Tech stack

- **Shell**: React 18 + TypeScript + Vite
- **Desktop**: Tauri 2 (Rust), with `tauri-plugin-shell` (open links), `tauri-plugin-process` (relaunch after update), and `tauri-plugin-updater` (signed updates)
- **Built-in apps**: `src/views/observer/` (explorer), `src/views/wallet/` (wallet), `src/views/finance/` (DEX) and `src/views/testnet/` (testnet portal), sharing the public chain client in `src/lib/chain.tsx`. Unit tests: `npm test`

## GitHub Release (CI)

Releases are built and published automatically via GitHub Actions.

### What you need to do once

1. **Workflow permissions**  
   In the repo: **Settings → Actions → General → Workflow permissions** → select **Read and write permissions** (so the workflow can create the release and upload assets). `GITHUB_TOKEN` is provided by GitHub.

2. **Updater signing secrets (required for release builds)**  
   `bundle.createUpdaterArtifacts` is enabled, so **`tauri build` needs the private key** to produce signatures and `latest.json`.

   **Helper script** (generates a password + keypair, prints pubkey for `tauri.conf.json`, and lists GitHub steps):

   ```bash
   cd desktop-hub   # or repo root; see script header
   python scripts/tauri_updater_signing.py generate
   ```

   Or from repo root: `python desktop-hub/scripts/tauri_updater_signing.py generate`  
   Optional: `python desktop-hub/scripts/tauri_updater_signing.py instructions` (checklist only).

   | Secret | Description |
   |--------|-------------|
   | `TAURI_SIGNING_PRIVATE_KEY` | **Entire** minisign **private** key file — **both lines**: (1) `untrusted comment: …` and (2) the long base64 line. If you paste only the second line, CI fails with *Missing comment in secret key*. |
   | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | **Only if** the key was created with a password (the helper script does). Paste the same password. If the key has **no** password (`-p ""`), **do not** create this secret — an empty value breaks the build. |

   The release workflow writes the private key to `desktop-hub/.tauri/ci-updater.key`, then sets `TAURI_SIGNING_PRIVATE_KEY` to that **absolute path** (Tauri does not use `TAURI_SIGNING_PRIVATE_KEY_PATH`). It only sets `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` when that secret is non-empty.

   **Back up the private key** (and password) outside the repo; losing them blocks signed updates until you rotate `pubkey` in `tauri.conf.json` and users reinstall once.

3. **Create the release** (first time or after a new version):
   - **Option A — From a new tag:** Push a tag `desktop-hub/vX.Y.Z` (e.g. `desktop-hub/v0.1.0`). The workflow [release-desktop-hub.yml](../.github/workflows/release-desktop-hub.yml) runs, builds Windows (MSI), macOS (Intel + Apple Silicon DMG), and Linux (Debian + AppImage), and creates/updates the GitHub Release with those assets.
   - **Option B — Manual run:** In **Actions → Desktop Hub — Release** → **Run workflow**. This builds from the default branch and publishes to the tag `desktop-hub/v{VERSION}` from `tauri.conf.json` (e.g. `desktop-hub/v0.1.0`). Use this to backfill an existing tag with installers. Manual runs also sync `latest.json` to `boing.network/hub-updater`, so they reach users through auto-update just like tag builds.
   - Tag builds fail fast unless the tag, `tauri.conf.json` and `package.json` versions all match.

4. **Downloads page**  
   [boing.network/downloads](https://boing.network/downloads) uses direct-download URLs to these release assets. If Tauri outputs different filenames, update the `hubDownloads` list in `website/src/pages/downloads.astro`.

### Windows code signing (recommended)

**Current status (audit #61 leftover):** public Hub Windows builds remain **unsigned** until the three
repository secrets below are provisioned with a real code-signing certificate. [#142](https://github.com/Boing-Network/boing.network/pull/142) only switched the Authenticode
`timestampUrl` to HTTPS (`https://timestamp.digicert.com`); `certificateThumbprint` in
`src-tauri/tauri.conf.json` stays `null` for CI to inject at release time. Signing is **not** something
a code change can finish without an org-held `.pfx`.

**Scaffolding (no cert in repo):** see [docs/WINDOWS-AUTHENTICODE.md](../docs/WINDOWS-AUTHENTICODE.md),
`desktop-hub/scripts/check-windows-signing-ready.sh`, and the **Desktop Hub — Windows signing
readiness** workflow (Actions → workflow_dispatch). Release jobs also print a readiness STATUS line
before the optional PFX import.

Signing the Windows installer avoids SmartScreen warnings and “administrator has set policies to prevent the installation” on locked-down machines. The release workflow signs the Windows build when these GitHub secrets are set:

| Secret | Description |
|--------|-------------|
| `WINDOWS_CERTIFICATE` | Base64-encoded `.pfx` (PKCS#12) code signing certificate |
| `WINDOWS_CERTIFICATE_PASSWORD` | Password used when creating the `.pfx` export |
| `WINDOWS_CERTIFICATE_THUMBPRINT` | Certificate thumbprint (from `certmgr.msc` → certificate → Details → Thumbprint) |

**Getting a code signing certificate:** Use a **code signing** certificate (not an SSL cert) from a provider such as [DigiCert](https://www.digicert.com/signing/code-signing-certificates), [Sectigo](https://sectigo.com/ssl-certificates-tls/code-signing), or others listed in [Microsoft’s docs](https://learn.microsoft.com/en-us/windows-hardware/drivers/dashboard/code-signing-cert-manage). The **publisher name** shown in Windows (SmartScreen, installer) is taken from the certificate—request the cert in the name you want users to see (e.g. **nico.builds** as organization or DBA).

**Preparing the certificate for CI:**

1. **Create a `.pfx` file** (if you have `.cer` + private key):
   ```bash
   openssl pkcs12 -export -in cert.cer -inkey private-key.key -out certificate.pfx
   ```
   Set an export password when prompted and store it for `WINDOWS_CERTIFICATE_PASSWORD`.

2. **Base64-encode the `.pfx`** (Windows):
   ```cmd
   certutil -encode certificate.pfx base64cert.txt
   ```
   Use the contents of `base64cert.txt` (single line or multi-line) as the value for the `WINDOWS_CERTIFICATE` secret.

3. **Get the thumbprint:** Import the `.pfx` on a Windows machine (e.g. `Import-PfxCertificate -FilePath certificate.pfx -CertStoreLocation Cert:\CurrentUser\My`), then open **certmgr.msc** → Personal → Certificates → double-click the cert → Details → **Thumbprint**. Use that value (with or without spaces) for `WINDOWS_CERTIFICATE_THUMBPRINT`.

Once these three secrets are set, the next Windows build in the release workflow will sign the installer and executable. If the secrets are not set, the Windows build still runs but the output is unsigned.

**Local signed build:** To sign locally, set `certificateThumbprint` and (if needed) `timestampUrl` in `desktop-hub/src-tauri/tauri.conf.json`, import the same `.pfx` into `Cert:\CurrentUser\My`, and run `npm run tauri:build` in `desktop-hub`. See [Tauri — Windows code signing](https://v2.tauri.app/distribute/sign/windows).

### macOS signing and notarization (recommended)

Without these secrets the macOS `.app`/`.dmg` are unsigned and Gatekeeper blocks first launch ("cannot be opened because the developer cannot be verified"). The workflow only exports them when they are set.

| Secret | Description |
|--------|-------------|
| `APPLE_CERTIFICATE` | Base64-encoded `.p12` export of a **Developer ID Application** certificate |
| `APPLE_CERTIFICATE_PASSWORD` | Password used for the `.p12` export |
| `APPLE_SIGNING_IDENTITY` | e.g. `Developer ID Application: Your Org (TEAMID)` |
| `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID` | Apple ID, app-specific password and team ID, used for notarization |

See [Tauri — macOS code signing](https://v2.tauri.app/distribute/sign/macos/).

### Other builds

The workflow uses the default `GITHUB_TOKEN` only. No other repository secrets are required for building or publishing **unsigned** builds.

## Why Tauri over Electron

- Smaller binaries and lower memory use
- System WebView instead of bundling Chromium
- Rust backend for security and performance
- Same web frontend (React) as the rest of the ecosystem

## License

Same as the Boing Network repository.
