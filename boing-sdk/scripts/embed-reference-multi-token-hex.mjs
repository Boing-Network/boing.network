#!/usr/bin/env node
/**
 * Regenerates `defaultReferenceMultiTokenBytecodeHex.ts` from
 * `cargo run -p boing-execution --example dump_reference_token_artifacts` (6th + 7th 0x lines), and
 * `defaultReferenceSoulboundItemsBytecodeHex.ts` from the 10th + 11th lines (soulbound items variant).
 */
import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, '..', '..');
const out = join(here, '..', 'src', 'defaultReferenceMultiTokenBytecodeHex.ts');
const outSb = join(here, '..', 'src', 'defaultReferenceSoulboundItemsBytecodeHex.ts');

const raw = execFileSync(
  'cargo',
  ['run', '-q', '--locked', '-p', 'boing-execution', '--example', 'dump_reference_token_artifacts'],
  { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] },
);
const lines = raw.split(/\r?\n/).filter((l) => l.startsWith('0x'));
const deploy = lines[5]?.trim();
const runtime = lines[6]?.trim();
if (!deploy?.startsWith('0x') || !runtime?.startsWith('0x')) {
  throw new Error('expected 6th/7th stdout lines starting with 0x (multi-token deploy / runtime)');
}

const ts =
  '/**\n' +
  ' * Pinned reference multi-token v1 bytecode from `boing-execution`.\n' +
  ' * Regenerate: `node boing-sdk/scripts/embed-reference-multi-token-hex.mjs`\n' +
  ' * Must stay aligned with `REFERENCE_MULTI_TOKEN_TEMPLATE_VERSION` and docs/artifacts/reference-multi-token-v1-*.hex.\n' +
  ' */\n' +
  '/** Deploy payload (`0xFD` init: admin = deployer, returns the runtime). */\n' +
  `export const DEFAULT_REFERENCE_MULTI_TOKEN_DEPLOY_BYTECODE_HEX = \`${deploy}\` as const;\n` +
  '/** Installed runtime (what `boing_getContractCode` returns) — identity for wallets / explorers. */\n' +
  `export const DEFAULT_REFERENCE_MULTI_TOKEN_RUNTIME_BYTECODE_HEX = \`${runtime}\` as const;\n`;

writeFileSync(out, ts, 'utf8');
console.log('wrote', out, `(deploy ${deploy.length} chars, runtime ${runtime.length} chars)`);

const sbDeploy = lines[9]?.trim();
const sbRuntime = lines[10]?.trim();
if (!sbDeploy?.startsWith('0x') || !sbRuntime?.startsWith('0x')) {
  throw new Error('expected 10th/11th stdout lines starting with 0x (soulbound items deploy / runtime)');
}
writeFileSync(
  outSb,
  '/**\n' +
    ' * Pinned reference soulbound items v1 bytecode from `boing-execution` (multi-token layout, no transfers).\n' +
    ' * Regenerate: `node boing-sdk/scripts/embed-reference-multi-token-hex.mjs`\n' +
    ' * Must stay aligned with `REFERENCE_SOULBOUND_ITEMS_TEMPLATE_VERSION` and docs/artifacts/reference-soulbound-items-v1-*.hex.\n' +
    ' */\n' +
    '/** Deploy payload (`0xFD` init: admin = deployer, returns the runtime). */\n' +
    `export const DEFAULT_REFERENCE_SOULBOUND_ITEMS_DEPLOY_BYTECODE_HEX = \`${sbDeploy}\` as const;\n` +
    '/** Installed runtime (what `boing_getContractCode` returns) — identity for wallets / explorers. */\n' +
    `export const DEFAULT_REFERENCE_SOULBOUND_ITEMS_RUNTIME_BYTECODE_HEX = \`${sbRuntime}\` as const;\n`,
  'utf8',
);
console.log('wrote', outSb, `(deploy ${sbDeploy.length} chars, runtime ${sbRuntime.length} chars)`);
