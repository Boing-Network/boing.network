#!/usr/bin/env bash
# Replace target/release/boing-node (and optional boing CLI) from an official GitHub release zip.
# Run on the **tunnel origin** (the machine where boing-node listens on the port cloudflared forwards to).
#
# Prerequisite: stop the running boing-node (Ctrl+C, systemd, or Task Manager) so the binary is not locked.
# The Cloudflare tunnel does **not** ship binaries; this script only updates files on this host.
#
# Usage:
#   chmod +x scripts/upgrade-boing-node-from-release.sh
#   ./scripts/upgrade-boing-node-from-release.sh
#   ./scripts/upgrade-boing-node-from-release.sh testnet-v0.1.40   # other tag: pass expected SHA via env (see below)
#
# Optional env:
#   BOING_EXPECT_SHA256   — required if TAG is not built into the script’s pin table
#   BOING_WITH_CLI=1      — also install `boing` next to `boing-node`
#   BOING_FORCE=1         — skip “Press Enter” prompt

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

TAG="${1:-testnet-v0.1.40}"

# Built-in SHA256 of release zips (refresh when you cut a new tag; or use BOING_EXPECT_SHA256).
LINUX_ZIP_SHA=""
MAC_ZIP_SHA=""
case "$TAG" in
  testnet-v0.1.40)
    LINUX_ZIP_SHA="62f843148680937807813905a87ef5a1ea452b085f07b0330a9798bea3e78064"
    MAC_ZIP_SHA="62348880c5e37ba382ad029724580875a8fd74e528f41940b62005515dd92ddd"
    ;;
  testnet-v0.1.39)
    LINUX_ZIP_SHA="268f455f03c22e3d70a9a7bb871f3173f3db7fe4f500a3cc0d838389258e447e"
    MAC_ZIP_SHA="e0a2d9354dc89c255875186049b825af7f7964b6e3f5a188fbe67490a815ba39"
    ;;
  testnet-v0.1.38)
    LINUX_ZIP_SHA="111cb8bc67c9368422c8682125b8771af8f287dd29df044bb8084f0403f441c2"
    MAC_ZIP_SHA="d44915a0e8a06964da7375adce75e393739dc1f3c717c20d9f6b8ee218069066"
    ;;
  testnet-v0.1.37)
    LINUX_ZIP_SHA="2aaa40d59ffb92ff11e50226bb322df10bd83429efbbdef2559b6f91cd0a0b9f"
    MAC_ZIP_SHA="1f98bcf4514e7fa996556b08d80cfb068a85678d164afed89cadba9fc7588782"
    ;;
  testnet-v0.1.36)
    LINUX_ZIP_SHA="4772205baff7fe2e5e86ae09cddce63637392c6c454e6b65b9da5979071c393b"
    MAC_ZIP_SHA="b2883945e8fd84797ad5c0d449bd3bb6b02a5df5a752d21cd761312c3039b41e"
    ;;
  testnet-v0.1.35)
    LINUX_ZIP_SHA="44d18fd05d4ba8207366cc4320ea192bc1a5d6b92355b4993de3697ffe8e3de5"
    MAC_ZIP_SHA="164031d1f94e32fac1db922edf50348082e61690bbbb9f918b378a3184f7dabd"
    ;;
  testnet-v0.1.34)
    LINUX_ZIP_SHA="dabe6e53b7aa0355286ac9a4c1fa6c834f9da0846758e28ceb794b0515073d52"
    MAC_ZIP_SHA="ca2b3b00472784d45458b2022b3e3fd8905b4ee58fab4ce9e9fc6eeb2321f834"
    ;;
  testnet-v0.1.33)
    LINUX_ZIP_SHA="b4230ac0748d523307c729af828fc15f223c38366f3a6167adc324f3eaf106df"
    MAC_ZIP_SHA="e385a7466d19aeead71357868c422b59f40e6b9d6963cf1b33f279bd5b8ca3b2"
    ;;
  testnet-v0.1.32)
    LINUX_ZIP_SHA="495a89dc10017b61e719ef67da7dcbe7ea349c38c767d2e27d669c7d73b14dcc"
    MAC_ZIP_SHA="44625ebb65fb4ad04abb938c874b55112d516a2f70506383a0316cdc727c182b"
    ;;
  testnet-v0.1.31)
    LINUX_ZIP_SHA="4243bb8fb7094b05754933c481954dffbe5f1d8e49d06d831c8b23bb5298cd0b"
    MAC_ZIP_SHA="6526db92d1ddb19bf0dbbe084a23a3993c8183ef65683fb85f5ef58c379ca464"
    ;;
  testnet-v0.1.30)
    LINUX_ZIP_SHA="44680b641433b3280dd45385119f8577d1a0bb650aea5e89e4560e0edbf4b5e3"
    MAC_ZIP_SHA="cc9013e134930fad598c2adf8adf88e7331af1fb2a31177b58d9cf8c32cd9387"
    ;;
  testnet-v0.1.29)
    LINUX_ZIP_SHA="5f14774c6171ac62d752f4a012a80184ababc7a2f65bba4bfe539150c4c82f31"
    MAC_ZIP_SHA="d96a069a9a5f828443226a6dd5c219a4a808c87f333fee60732e0045909c4b73"
    ;;
  testnet-v0.1.28)
    LINUX_ZIP_SHA="9d65d2da2835d34051a268ef50fc2cc414dd55fc0f3226c15eadb9a76db8c0a0"
    MAC_ZIP_SHA="6fd02c6a0c67595116400007a1c8af1165aef03d466754f6f38bc6fe441779ee"
    ;;
  testnet-v0.1.27)
    LINUX_ZIP_SHA="a8470a965dff98509223ca712bd8e55f23d2430e867633cbe14d8848365e3d7f"
    MAC_ZIP_SHA="9936f11630e1e0d5dfa3fe3ecd9d0d86a86d587b4a98203f73d1b7a366021d19"
    ;;
  testnet-v0.1.26)
    LINUX_ZIP_SHA="6fbedf1a14ed6892182be87ddcc2711308e8b2dfd39220c9946bb07527470588"
    MAC_ZIP_SHA="a8aa33c012049fb1e67b113755a9f8579ba0256c687cec0fca799554f4726ce5"
    ;;
  testnet-v0.1.25)
    LINUX_ZIP_SHA="e9924c2bb85dd458b850e84b6454a16a6bea1e8bc9edae8185f4cf6899d27bcf"
    MAC_ZIP_SHA="e9134764a74dcad6183910a46c9558aab9af1ff440d5f7dbebfa3d02e726ada9"
    ;;
  testnet-v0.1.24)
    LINUX_ZIP_SHA="c794228243e4f7308722e3f299b346e985c12ff3c82270b879ad4d0176bb54a0"
    MAC_ZIP_SHA="9f96409c4b1cad7b0de7c45af13b83f8ebc4be8d871e8f692b31ecc7af6dde18"
    ;;
  testnet-v0.1.23)
    LINUX_ZIP_SHA="69abb7650fcb2a909f9f84f992e0e79c8c9a8d2be5b172d68ec373878beb3d2f"
    MAC_ZIP_SHA="efca4b634029cd91c5db3dde3c894d3e5ceaf568ba3000f46cdf58358aec0b42"
    ;;
  testnet-v0.1.22)
    LINUX_ZIP_SHA="98238057cef70524c0ce895fb55491a1817be13aa65f129e650a408a5b1d4a30"
    MAC_ZIP_SHA="6777fdad66f3fd1309e8889c01183cbb961042f9d5c1f26be6be1918dca8d9f6"
    ;;
  testnet-v0.1.21)
    LINUX_ZIP_SHA="ecf3dd80d9e52c1b73387c7c437eda11ea470f6fc149e98a2fa7d7f7e5eaecca"
    MAC_ZIP_SHA="e11e4301eee6edaa96983a0122a5b095e6cfe5d51e77d04a4279a0d8825ad1d5"
    ;;
  testnet-v0.1.8)
    LINUX_ZIP_SHA="70355e6e6c6c9f33804957df1c215a531bec0c329fe5c1fc48f3d23350bd296c"
    MAC_ZIP_SHA="435216299129a6bcc04d4775cf7956315246c4860bf2fd8a769df93bea7e7bbc"
    ;;
esac

detect_platform() {
  case "$(uname -sm)" in
    Linux\ x86_64) echo linux ;;
    Darwin\ arm64) echo macos ;;
    *)
      echo "This shell script supports Linux x86_64 and macOS arm64 only." >&2
      echo "On Windows, run: powershell -File scripts/upgrade-boing-node-from-release.ps1" >&2
      exit 1
      ;;
  esac
}

PLATFORM="$(detect_platform)"

ZIP_NAME=""
NODE_NAME_IN_ZIP=""
CLI_NAME_IN_ZIP=""
EXPECT_SHA=""

if [[ "$PLATFORM" == "linux" ]]; then
  ZIP_NAME="release-linux-x86_64.zip"
  NODE_NAME_IN_ZIP="boing-node-linux-x86_64"
  CLI_NAME_IN_ZIP="boing-linux-x86_64"
  EXPECT_SHA="${BOING_EXPECT_SHA256:-$LINUX_ZIP_SHA}"
elif [[ "$PLATFORM" == "macos" ]]; then
  ZIP_NAME="release-macos-aarch64.zip"
  NODE_NAME_IN_ZIP="boing-node-macos-aarch64"
  CLI_NAME_IN_ZIP="boing-macos-aarch64"
  EXPECT_SHA="${BOING_EXPECT_SHA256:-$MAC_ZIP_SHA}"
fi

if [[ -z "$EXPECT_SHA" ]]; then
  echo "No built-in SHA256 for tag '$TAG' on $PLATFORM. Set BOING_EXPECT_SHA256 to the zip file’s sha256sum." >&2
  exit 1
fi

URL="https://github.com/Boing-Network/boing.network/releases/download/${TAG}/${ZIP_NAME}"
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

if [[ -z "${BOING_FORCE:-}" ]]; then
  echo "This will replace $REPO_ROOT/target/release/boing-node (tag: $TAG, zip: $ZIP_NAME)."
  echo "Stop boing-node first. Press Enter to continue or Ctrl+C to abort."
  read -r _
fi

echo "Downloading $URL ..."
curl -fsSL -o "$STAGE/$ZIP_NAME" "$URL"

echo "Verifying SHA256 ..."
if command -v openssl >/dev/null 2>&1; then
  ACTUAL="$(openssl dgst -sha256 -r "$STAGE/$ZIP_NAME" | awk '{print $1}')"
else
  ACTUAL="$(sha256sum "$STAGE/$ZIP_NAME" | awk '{print $1}')"
fi
norm() { printf '%s' "$1" | tr '[:upper:]' '[:lower:]'; }
if [[ "$(norm "$ACTUAL")" != "$(norm "$EXPECT_SHA")" ]]; then
  echo "SHA256 mismatch for $ZIP_NAME" >&2
  echo "  expected: $EXPECT_SHA" >&2
  echo "  actual:   $ACTUAL" >&2
  exit 1
fi

unzip -q -o "$STAGE/$ZIP_NAME" -d "$STAGE/extract"
NODE_SRC="$STAGE/extract/$NODE_NAME_IN_ZIP"
if [[ ! -f "$NODE_SRC" ]]; then
  echo "Zip did not contain $NODE_NAME_IN_ZIP" >&2
  exit 1
fi

mkdir -p "$REPO_ROOT/target/release"
DEST="$REPO_ROOT/target/release/boing-node"
if [[ -f "$DEST" ]]; then
  cp -a "$DEST" "${DEST}.bak.$(date +%Y%m%d%H%M%S)"
fi
cp -a "$NODE_SRC" "$DEST"
chmod +x "$DEST"
echo "Installed: $DEST"

if [[ "${BOING_WITH_CLI:-}" == "1" ]]; then
  CLI_SRC="$STAGE/extract/$CLI_NAME_IN_ZIP"
  if [[ ! -f "$CLI_SRC" ]]; then
    echo "Zip did not contain $CLI_NAME_IN_ZIP (skip CLI)" >&2
  else
    CLI_DEST="$REPO_ROOT/target/release/boing"
    [[ -f "$CLI_DEST" ]] && cp -a "$CLI_DEST" "${CLI_DEST}.bak.$(date +%Y%m%d%H%M%S)"
    cp -a "$CLI_SRC" "$CLI_DEST"
    chmod +x "$CLI_DEST"
    echo "Installed: $CLI_DEST"
  fi
fi

echo "Done. Restart boing-node (e.g. ./scripts/start-bootnode-1.sh). cloudflared usually needs no change if the RPC port stays 8545."
