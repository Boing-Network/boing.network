#!/usr/bin/env node
// Fails when an @tauri-apps/* npm package and its Rust crate are on different major.minor
// versions. `tauri build` refuses to bundle in that state ("Found version mismatched Tauri
// packages"), so catching it on PRs keeps the release workflow from breaking at tag time.
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const hubDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const lock = JSON.parse(readFileSync(resolve(hubDir, "package-lock.json"), "utf8"));
const cargoLock = readFileSync(resolve(hubDir, "../Cargo.lock"), "utf8");

const PAIRS = [
  ["@tauri-apps/api", "tauri"],
  ["@tauri-apps/plugin-updater", "tauri-plugin-updater"],
  ["@tauri-apps/plugin-shell", "tauri-plugin-shell"],
  ["@tauri-apps/plugin-process", "tauri-plugin-process"],
];

function npmVersion(name) {
  return lock.packages?.[`node_modules/${name}`]?.version ?? null;
}

function crateVersions(name) {
  const re = new RegExp(`\\[\\[package\\]\\]\\nname = "${name}"\\nversion = "([^"]+)"`, "g");
  return [...cargoLock.matchAll(re)].map((m) => m[1]);
}

const majorMinor = (v) => v.split(".").slice(0, 2).join(".");

let failed = false;
for (const [npm, crate] of PAIRS) {
  const jsV = npmVersion(npm);
  const rsV = crateVersions(crate);
  if (!jsV || rsV.length === 0) {
    console.error(`missing: ${npm}=${jsV ?? "?"} ${crate}=${rsV.join(",") || "?"}`);
    failed = true;
    continue;
  }
  const ok = rsV.every((v) => majorMinor(v) === majorMinor(jsV));
  console.log(`${ok ? "ok  " : "FAIL"} ${npm}@${jsV}  ${crate}@${rsV.join(",")}`);
  if (!ok) failed = true;
}

if (failed) {
  console.error("\nAlign the npm packages and Rust crates on the same major.minor (see `npx tauri info`).");
  process.exit(1);
}
