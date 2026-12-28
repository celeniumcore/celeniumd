#!/usr/bin/env bash
# Deploy node + bridge with the 0.20 pradha/gram fee floor to the CEN VPS.
# Run from WSL after both release builds finish.
#   bash scripts/deploy-fee-020.sh
set -euo pipefail

VPS="root@109.123.235.168"
PORT="20158"
NODE_BIN="$HOME/celenium-release/target/release/celeniumd"
BRIDGE_BIN="$HOME/celenium-build/target/release/stratum-bridge"
STAMP="$(date +%Y%m%d-%H%M%S)"

echo "== GLIBC check =="
for bin in "$NODE_BIN" "$BRIDGE_BIN"; do
  max=$(objdump -T "$bin" 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -V | tail -1)
  echo "$(basename "$bin"): $max"
done

echo "== Upload =="
scp -P "$PORT" -o StrictHostKeyChecking=no "$NODE_BIN" "$VPS:/usr/local/bin/celeniumd-mainnet.new"
scp -P "$PORT" -o StrictHostKeyChecking=no "$BRIDGE_BIN" "$VPS:/usr/local/bin/stratum-bridge-mainnet.new"

echo "== Backup + swap =="
ssh -p "$PORT" -o StrictHostKeyChecking=no "$VPS" bash -s <<EOF
set -euo pipefail
systemctl stop celenium-bridge-mainnet || true
systemctl stop celeniumd-mainnet || true
cp -a /usr/local/bin/celeniumd-mainnet /usr/local/bin/celeniumd-mainnet.bak-$STAMP
cp -a /usr/local/bin/stratum-bridge-mainnet /usr/local/bin/stratum-bridge-mainnet.bak-$STAMP
chmod +x /usr/local/bin/celeniumd-mainnet.new /usr/local/bin/stratum-bridge-mainnet.new
mv /usr/local/bin/celeniumd-mainnet.new /usr/local/bin/celeniumd-mainnet
mv /usr/local/bin/stratum-bridge-mainnet.new /usr/local/bin/stratum-bridge-mainnet
systemctl start celeniumd-mainnet
EOF

echo "== Wait for node RPC =="
for i in $(seq 1 60); do
  if ssh -p "$PORT" -o StrictHostKeyChecking=no "$VPS" "curl -sf -m 3 http://127.0.0.1:26110 >/dev/null 2>&1 || curl -sf -m 3 http://127.0.0.1:3031/api/fee >/dev/null 2>&1"; then
    echo "node RPC up after $((i*2))s"
    break
  fi
  sleep 2
done

echo "== Start bridge =="
ssh -p "$PORT" -o StrictHostKeyChecking=no "$VPS" "systemctl start celenium-bridge-mainnet"

echo "== Verify =="
sleep 5
ssh -p "$PORT" -o StrictHostKeyChecking=no "$VPS" "systemctl is-active celeniumd-mainnet celenium-bridge-mainnet; echo; curl -s -m 5 http://127.0.0.1:3031/api/fee; echo; journalctl -u celeniumd-mainnet -n 5 --no-pager"
