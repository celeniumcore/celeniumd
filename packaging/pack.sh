#!/usr/bin/env bash
# pack.sh — bangun tarball celeniumd-<ver>-linux-x64.tar.gz di dist/.
#
# Sumber binary:
#   CELENIUMD_BIN  (default target/release/celeniumd)
#   RETH_BIN       (wajib diisi: path ke binary reth, mis. ~/celenium-l2-wsl/reth)
#   BRIDGE_BIN     (default target/release/stratum-bridge; WAJIB dibangun dengan
#                   --features rkstratum_cpu_miner)
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
cd "$REPO"
VER=$(cat VERSION)
NAME="celeniumd-$VER-linux-x64"
CELENIUMD_BIN=${CELENIUMD_BIN:-$REPO/target/release/celeniumd}
RETH_BIN=${RETH_BIN:-$REPO/bin/reth}
BRIDGE_BIN=${BRIDGE_BIN:-$REPO/target/release/stratum-bridge}
for b in "$CELENIUMD_BIN" "$RETH_BIN" "$BRIDGE_BIN"; do
  [ -x "$b" ] || { echo "binary tidak ditemukan/tidak executable: $b"; exit 1; }
done
# Penjaga: bridge tanpa feature CPU miner tidak punya flag --internal-cpu-miner.
if ! "$BRIDGE_BIN" --help 2>&1 | grep -q -- "--internal-cpu-miner"; then
  echo "bridge tidak mendukung --internal-cpu-miner; rebuild: cargo build --release -p celenium-stratum-bridge --features rkstratum_cpu_miner"
  exit 1
fi

STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
ROOT="$STAGE/$NAME"
mkdir -p "$ROOT/bin" "$ROOT/l2"
cp "$REPO/packaging/celeniumd" "$REPO/README.md" "$REPO/LICENSE" "$REPO/VERSION" "$ROOT/"
cp "$REPO/l2/follow-l2.py" "$REPO/l2/genesis-prod.json" "$ROOT/l2/"
cp "$CELENIUMD_BIN" "$ROOT/bin/celeniumd"
cp "$RETH_BIN" "$ROOT/bin/reth"
cp "$BRIDGE_BIN" "$ROOT/bin/stratum-bridge"
chmod +x "$ROOT/celeniumd" "$ROOT/l2/follow-l2.py" "$ROOT/bin/celeniumd" "$ROOT/bin/reth" "$ROOT/bin/stratum-bridge"

mkdir -p dist
tar -C "$STAGE" -czf "dist/$NAME.tar.gz" "$NAME"
(cd dist && sha256sum "$NAME.tar.gz" > "$NAME.tar.gz.sha256")
ls -lh "dist/$NAME.tar.gz"
cat "dist/$NAME.tar.gz.sha256"
