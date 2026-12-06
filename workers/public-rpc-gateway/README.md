# Public RPC gateway

> **Since 2026-12-05** this code does not run as a Cloudflare Worker in production. The same gateway logic (method allow-list, 8 MiB body cap, per-IP limits, faucet guard) runs as a local Node service on our own server, behind Cloudflare's proxy and a Cloudflare Tunnel, in front of the hosted validator. Rate-limit and faucet counters live in process memory and reset when the gateway restarts. The Worker deployment and the Fly origin described below are kept only for rollback; the GitHub workflow no longer deploys on push.

Cloudflare Worker that serves **`https://testnet-rpc.boing.network/`** and proxies JSON-RPC to the hosted Fly validator with `/live` health checks.

```
Clients (observer, website, SDK)
  → testnet-rpc.boing.network
    → this Worker  (+ X-Boing-Origin-Gate)
      → https://boing-testnet-1.fly.dev   ← single Worker hop (Free-tier safe)

Operators / break-glass
  → https://origin-testnet.boing.network  (Cloudflare Access)
    → boing-origin-access-proxy → Fly   ← low volume only; not on the hot RPC path
```

This replaces a home **Cloudflare Tunnel** connector as the origin. The public hostname stays stable so explorer, wallet, and website env do not need to change.

**Writes:** `boing_submitTransaction` is posted to **every** configured backend in parallel. Reads pick the first healthy origin.

### Origin lockdown (Access + companion gate)

| Secret / var | Purpose |
|--------------|---------|
| `RPC_BACKENDS` | **`https://boing-testnet-1.fly.dev`** (single hop). Dual-hop rollback: `service:ORIGIN_PROXY` |
| `BOING_ORIGIN_GATE_TOKEN` | **Required** while the Fly companion gate is on — sent as `X-Boing-Origin-Gate` (same value as node `BOING_ORIGIN_GATE_TOKEN`) |
| `CF_ACCESS_CLIENT_ID` / `CF_ACCESS_CLIENT_SECRET` | Optional; only if this Worker fetches the Access hostname directly (not needed for Fly URL + gate) |

`workers/origin-access-proxy` remains for the Access break-glass hostname only. Public RPC must **not** service-bind through it on every request (that doubled Worker invocations and helped trigger Cloudflare Error 1027 on Free). Runbook: Project `docs/fly-origin-access-lockdown.md` / `docs/rpc-single-hop-collapse.md`. **Do not** put secrets in `wrangler.toml`.

## Deploy

```bash
cd workers/public-rpc-gateway
npm install
npm run deploy
```

Confirm:

```bash
curl -fsS https://testnet-rpc.boing.network/live
curl -fsS https://testnet-rpc.boing.network/__gateway/health
curl -fsS -A boing-sdk/json-rpc -X POST https://testnet-rpc.boing.network/ \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"boing_health","params":[]}'
```

Override backends with Worker var **`RPC_BACKENDS`** (comma-separated origins, no trailing slash).

## Method allow-list and per-IP limits

`src/edgePolicy.ts` enforces the public method allow-list (operator and unknown methods are refused), a 32-call batch cap and per-IP, per-class rate limits (Workers Rate Limiting bindings `RL_READ`, `RL_HEAVY`, `RL_SUBMIT`, `RL_WRITE`, `RL_FAUCET`). The table and numbers are generated from `ops/cloudflare/public-rpc/policy.json` (`node scripts/public-rpc-edge.mjs generate`; never edit `methodPolicy.generated.ts` or the generated block in `wrangler.toml` by hand).

- `EDGE_POLICY_MODE`: `enforce` (committed in `wrangler.toml` since 2026-10-28: refuses disallowed methods and over-limit callers with a JSON-RPC error and `X-Boing-Edge-Policy: denied:...`), `log` (the code default when the var is unset: never blocks, logs `edge_policy` lines and sets `X-Boing-Edge-Policy: would-deny:...`), or `off`.
- Optional secret `EDGE_TRUSTED_TOKEN`: callers sending it as `X-Boing-Edge-Trusted` skip the rate limits (never the blocklist).
- Merging does not deploy the Worker; run `npm run deploy` yourself. The Cloudflare zone rate-limit rule depends on the plan (Free: one coarse per-IP guard; the per-class limits here do not depend on the plan). Rollout order and numbers: [PUBLIC-RPC-WAF-GUIDANCE.md](../../docs/PUBLIC-RPC-WAF-GUIDANCE.md#2a-implemented-edge-policy-config-as-code).

## Ops

| Check | Meaning |
|-------|---------|
| `GET /live` | Passed through to a healthy Fly node |
| `GET /__gateway/health` | Which backends the Worker currently marks live |
| HTTP **530** on the public hostname | DNS still CNAMEs to a dead Cloudflare Tunnel, or the Worker route is missing |
| HTTP **403** + `cf-mitigated: challenge` | Zone **Bot Fight Mode** is challenging non-browser clients — turn `fight_mode` **off** for JSON-RPC |
| DNS for `testnet-rpc` | Must be a **proxied** CNAME to this Worker (`*.workers.dev`), **not** `*.cfargotunnel.com` |
| JSON-RPC body **> ~6 MiB** | Worker returns JSON-RPC `-32000` (“response too large / truncated”) instead of forwarding a cut mid-array body. Tip blocks with large deploy bytecode can exceed this until the node hex-encodes bytecode |

Related: [FLY-IO.md](../../docs/FLY-IO.md), [TESTNET-RPC-INFRA.md](../../docs/TESTNET-RPC-INFRA.md).

## Tests and typecheck

```bash
cd workers/public-rpc-gateway
npm ci
npm run typecheck   # tsc --noEmit
npm test            # vitest: gateway.test.ts drives the Worker fetch handler (log / enforce / off modes)
```

Policy logic itself (generated tables, Cloudflare rules) is covered by `boing-sdk/tests/publicRpcPolicy.test.ts`. CI runs both in `.github/workflows/boing-sdk.yml`.
