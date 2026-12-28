#!/usr/bin/env bash
# Prove the freshly built node binary opens the live mainnet DB copy without
# the reachability KeyNotFound panic that hit the c139019 build.
# Runs on the VPS so the DB never leaves the machine.
set -euo pipefail
NEW_BIN="${1:-/tmp/celeniumd-new}"
APPDIR="${2:-/tmp/dbtest}"
LOG="${3:-/tmp/dbtest-new.log}"

rm -rf "$APPDIR" "$LOG"
cp -a /var/lib/celeniumd-mainnet "$APPDIR"

"$NEW_BIN" \
  --appdir="$APPDIR" \
  --listen=127.0.0.1:26121 \
  --rpclisten=127.0.0.1:26120 \
  --utxoindex \
  --nodnsseed \
  --disable-upnp \
  --ram-scale=0.3 \
  --yes >"$LOG" 2>&1 &
PID=$!
echo "pid=$PID log=$LOG"

for i in $(seq 1 90); do
  if ! kill -0 "$PID" 2>/dev/null; then
    echo "PROCESS DIED after ${i}s — tail:"
    tail -40 "$LOG"
    exit 1
  fi
  sleep 2
done

echo "ALIVE after 180s"
tail -20 "$LOG"
kill "$PID" 2>/dev/null || true
wait "$PID" 2>/dev/null || true
