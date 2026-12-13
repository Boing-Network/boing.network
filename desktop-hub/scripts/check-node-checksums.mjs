#!/usr/bin/env node
// The Hub installs the node only if its zip matches NODE_RELEASE_SHA256 in
// src-tauri/src/node_runner.rs (so the Hub's signed update vouches for the node). This script keeps
// that table in step with NODE_RELEASE:
//
//   node scripts/check-node-checksums.mjs           check (CI and the release workflow run this)
//   node scripts/check-node-checksums.mjs --write   rewrite the table for the current NODE_RELEASE
//
// It reads the release's SHA256SUMS and cross-checks it against the asset digests GitHub reports,
// and fails if NODE_RELEASE differs between node_runner.rs and src/views/testnet/validatorGuide.ts.
// Set GITHUB_TOKEN to avoid the unauthenticated API rate limit.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const REPO = "Boing-Network/boing.network";
const ASSETS = ["release-linux-x86_64.zip", "release-macos-aarch64.zip", "release-windows-x86_64.zip"];

const hubDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const runnerPath = resolve(hubDir, "src-tauri/src/node_runner.rs");
const guidePath = resolve(hubDir, "src/views/testnet/validatorGuide.ts");
const write = process.argv.includes("--write");

const fail = (msg) => {
  console.error(`::error::${msg}`);
  process.exit(1);
};

const runner = readFileSync(runnerPath, "utf8");
const release = runner.match(/pub const NODE_RELEASE: &str = "([^"]+)";/)?.[1];
if (!release) fail(`NODE_RELEASE not found in ${runnerPath}`);
const guideRelease = readFileSync(guidePath, "utf8").match(/export const NODE_RELEASE = "([^"]+)";/)?.[1];
if (guideRelease !== release) {
  fail(`NODE_RELEASE is ${release} in node_runner.rs but ${guideRelease} in validatorGuide.ts`);
}

const tableRe = /const NODE_RELEASE_SHA256: &\[\(&str, &str\)\] = &\[[\s\S]*?\n\];/;
const table = runner.match(tableRe)?.[0];
if (!table) fail("NODE_RELEASE_SHA256 table not found in node_runner.rs");
const pinned = Object.fromEntries(
  [...table.matchAll(/"(release-[^"]+)",\s*"([0-9a-f]{64})"/g)].map((m) => [m[1], m[2]]),
);

const headers = { "user-agent": "boing-hub-checksum-check" };
if (process.env.GITHUB_TOKEN) headers.authorization = `Bearer ${process.env.GITHUB_TOKEN}`;

const sumsRes = await fetch(`https://github.com/${REPO}/releases/download/${release}/SHA256SUMS`, { headers });
if (!sumsRes.ok) {
  fail(`Couldn't fetch SHA256SUMS for ${release} (HTTP ${sumsRes.status}). Publish the node release before pointing the Hub at it.`);
}
const published = {};
for (const line of (await sumsRes.text()).split("\n")) {
  const [hash, name] = line.trim().split(/\s+/);
  if (hash && name) published[name.replace(/^\*/, "")] = hash.toLowerCase();
}

const apiRes = await fetch(`https://api.github.com/repos/${REPO}/releases/tags/${release}`, {
  headers: { ...headers, accept: "application/vnd.github+json" },
});
if (!apiRes.ok) fail(`Couldn't read release ${release} from the GitHub API (HTTP ${apiRes.status})`);
const digests = Object.fromEntries(
  ((await apiRes.json()).assets ?? []).map((a) => [a.name, (a.digest ?? "").replace(/^sha256:/, "")]),
);

const expected = {};
for (const asset of ASSETS) {
  const h = published[asset];
  if (!h) fail(`${release} SHA256SUMS has no entry for ${asset}`);
  if (digests[asset] && digests[asset] !== h) {
    fail(`${release}: SHA256SUMS says ${asset} is ${h}, but GitHub reports ${digests[asset]}`);
  }
  expected[asset] = h;
}

if (write) {
  const body = ASSETS.map((a) => `    (\n        "${a}",\n        "${expected[a]}",\n    ),`).join("\n");
  const next = runner.replace(tableRe, `const NODE_RELEASE_SHA256: &[(&str, &str)] = &[\n${body}\n];`);
  writeFileSync(runnerPath, next);
  console.log(`NODE_RELEASE_SHA256 updated for ${release}.`);
  process.exit(0);
}

const wrong = ASSETS.filter((a) => pinned[a] !== expected[a]);
const extra = Object.keys(pinned).filter((a) => !ASSETS.includes(a));
if (wrong.length || extra.length) {
  fail(
    `NODE_RELEASE_SHA256 in node_runner.rs doesn't match ${release} (${[...wrong, ...extra].join(", ")}). ` +
      "Run `npm run node-checksums:write` in desktop-hub and commit the result.",
  );
}
console.log(`NODE_RELEASE_SHA256 matches ${release} (${ASSETS.length} assets).`);
