# boing-origin-access-proxy

This optional operator proxy sits behind Cloudflare Access. Public testnet clients use `https://testnet-rpc.boing.network/` and do not need this proxy.

Set `UPSTREAM_ORIGIN` to the trusted private node origin before deployment. Keep `BOING_ORIGIN_GATE_TOKEN` in the Worker secret store. The proxy returns HTTP 503 when the origin is missing. Verify that Access protects the configured hostname before enabling the route.

## Deploy

```bash
cd workers/origin-access-proxy
npm install
npx wrangler deploy
# After node companion gate is live:
npx wrangler secret put BOING_ORIGIN_GATE_TOKEN
```

DNS: proxied CNAME `origin-testnet` → `boing-origin-access-proxy.<workers-subdomain>.workers.dev`.

TCP **4001** is unaffected (not HTTP, not this Worker).
