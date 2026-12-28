#!/usr/bin/env bash
# Deploy/redeploy L2 CEN di VPS dengan genesis PROD (tanpa premine, tanpa akun anvil).
# DESTRUKTIF: datadir L2 di-backup dulu, lalu diganti. Jalankan dari WSL lewat ssh.exe.
# Pakai: scripts/deploy-l2-vps.sh <vps-host> <ssh-port> [--yes]
set -euo pipefail
HOST="${1:?host}"; PORT="${2:?port}"; CONFIRM="${3:-}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GEN="$ROOT/contracts/genesis.prod.json"
[ -f "$GEN" ] || { echo "genesis prod tidak ada: $GEN"; exit 1; }
[ "$CONFIRM" = "--yes" ] || { echo "butuh --yes (tindakan destruktif: datadir L2 diganti)"; exit 1; }

# Gerbang lokal dulu: genesis prod harus lolos preflight sebelum dikirim.
"$ROOT/scripts/preflight-mainnet.sh" "$GEN" >/dev/null || { echo "preflight genesis prod GAGAL"; exit 1; }

SSH="ssh -p $PORT root@$HOST"
SCP="scp -P $PORT"

echo "[1/6] backup datadir L2 di VPS"
$SSH "set -e; ts=\$(date +%Y%m%d-%H%M%S); mkdir -p /opt/celenium-l2/backup; \
  if [ -d /opt/celenium-l2/data ]; then tar -C /opt/celenium-l2 -czf /opt/celenium-l2/backup/data-\$ts.tgz data; echo backup \$ts; fi"

echo "[2/6] kirim genesis prod + restart"
$SCP "$GEN" "root@$HOST:/opt/celenium-l2/genesis.json.new"
$SSH "set -e; systemctl stop celenium-l2-reth; \
  mv /opt/celenium-l2/genesis.json.new /opt/celenium-l2/genesis.json; \
  rm -rf /opt/celenium-l2/data; \
  systemctl start celenium-l2-reth; \
  sleep 8; systemctl is-active celenium-l2-reth"

echo "[3/6] verifikasi chain"
$SSH "cast chain-id --rpc-url http://127.0.0.1:8545; \
  cast call --rpc-url http://127.0.0.1:8545 \$(python3 -c \"import json;print(list(json.load(open('/opt/celenium-l2/genesis.json'))['alloc'])[0])\") 'accountingOk()(bool)'"

echo "[4/6] pastikan relayer pakai kunci baru + anchoring hidup"
$SSH "grep -E 'ANCHOR_EVERY|BRIDGE_L1_ADDRESS' /etc/systemd/system/celenium-l2-relayer.service || \
  echo 'PERINGATAN: unit relayer belum punya ANCHOR_EVERY/BRIDGE_L1_ADDRESS'; \
  systemctl restart celenium-l2-relayer 2>/dev/null || echo 'relayer unit tidak ada'"

echo "[5/6] preflight on-chain dari VPS"
$SSH "cd /opt/celenium-l2 && EVM_RPC=http://127.0.0.1:8545 RELAYER_STATE=/opt/celenium-l2/relayer-state.json \
  bash /opt/celenium-l2/preflight-mainnet.sh /opt/celenium-l2/genesis.json" || true

echo "[6/6] jangan buka /rpc sebelum preflight hijau"
echo "selesai"
