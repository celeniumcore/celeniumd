#!/bin/bash
# Jalankan signer EIP-712 di WSL + reverse tunnel SSH ke VPS (B-2 lintas host).
# Pakai pidfile (bukan pgrep -f, yang bisa cocok dengan command line pemanggil).
set -euo pipefail
ENVF="$HOME/.celenium-keys/signer-prod.env"
BIN="$HOME/celeniumd-fullnode/target/release/celenium-evm-relayer"
LOG="$HOME/.celenium-keys/signer-wsl.log"
SPID="$HOME/.celenium-keys/signer-wsl.pid"
TPID="$HOME/.celenium-keys/signer-tunnel.pid"
set -a; . "$ENVF"; set +a
if [ -f "$SPID" ] && kill -0 "$(cat "$SPID")" 2>/dev/null; then :; else
  setsid nohup "$BIN" signer >> "$LOG" 2>&1 < /dev/null &
  echo $! > "$SPID"
  sleep 1
fi
if [ -f "$TPID" ] && kill -0 "$(cat "$TPID")" 2>/dev/null; then :; else
  setsid nohup ssh -N -p 20158 -i "$HOME/.ssh/cen_key" \
    -o ServerAliveInterval=15 -o ServerAliveCountMax=3 -o ExitOnForwardFailure=yes \
    -o BatchMode=yes -o StrictHostKeyChecking=accept-new \
    -R 127.0.0.1:18555:127.0.0.1:18555 ops@109.123.235.168 >> "$LOG" 2>&1 < /dev/null &
  echo $! > "$TPID"
  sleep 2
fi
ss -ltn 2>/dev/null | grep -q '127.0.0.1:18555' && echo "signer lokal listen :18555" || { echo "signer lokal TIDAK listen"; tail -5 "$LOG"; exit 1; }
[ -f "$TPID" ] && kill -0 "$(cat "$TPID")" 2>/dev/null && echo "tunnel ssh jalan (pid $(cat "$TPID"))" || { echo "tunnel ssh mati"; tail -5 "$LOG"; exit 1; }
