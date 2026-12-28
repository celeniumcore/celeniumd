#!/usr/bin/env bash
# Deploy CeleniumBridge (CEN native di L2, canonical bridge) ke EVM apa pun (anvil/devnet/kasplex).
# Pakai: DEPLOYER_KEY=0x... ./deploy-bridge.sh <rpc_url> <relayer_addr> [max_deposit] [total_cap] [owner] [new_owner]
#   FUND_AMOUNT (env, wei/pradha) = isi pool native saat deploy, default = total_cap.
#   owner default = deployer; new_owner opsional -> transferOwnership (calon owner panggil acceptOwnership).
set -euo pipefail
cd "$(dirname "$0")"

RPC=${1:?rpc url}
RELAYER=${2:?alamat relayer}
MAX_DEP=${3:-1000000000000}
CAP=${4:-1000000000000000}
KEY=${DEPLOYER_KEY:?set DEPLOYER_KEY (0x64 hex)}
OWNER=${5:-$(cast wallet address --private-key "$KEY")}
NEW_OWNER=${6:-}
FUND=${FUND_AMOUNT:-$CAP}
BIN="out/CeleniumBridge.bin"
[ -f "$BIN" ] || { echo "compile dulu: solc --bin --abi --optimize --optimize-runs 500 -o out --overwrite CeleniumBridge.sol"; exit 1; }

CHAIN=$(cast chain-id --rpc-url "$RPC")
BAL=$(cast balance "$OWNER" --rpc-url "$RPC")
echo "rpc=$RPC chain=$CHAIN owner=$OWNER saldo=$BAL fund=$FUND"
[ "$BAL" != "0" ] || { echo "owner tanpa saldo, tidak bisa deploy"; exit 1; }

# Args ctor di-encode manual lalu ditempel ke bytecode: cast tidak bisa menebak ABI dari bytecode mentah.
deploy_contract() { # $1=bin, $2=args hex, $3=value
  local code="0x$(tr -d '\n' < "$1")${2#0x}" out addr
  out=$(cast send --rpc-url "$RPC" --private-key "$KEY" --value "${3:-0}" --create "$code" 2>&1)
  addr=$(printf '%s\n' "$out" | awk '/^contractAddress/ {print $2}' | head -1)
  if [ -z "$addr" ]; then
    local tx
    tx=$(printf '%s\n' "$out" | awk '/^transactionHash/ {print $2}' | head -1)
    [ -n "$tx" ] || { printf '%s\n' "$out" | tail -3 >&2; return 1; }
    addr=$(cast receipt "$tx" --rpc-url "$RPC" --json | python3 -c 'import json,sys; print(json.load(sys.stdin)["contractAddress"])')
  fi
  echo "$addr"
}

echo "--- deploy bridge (pool diisi $FUND saat ctor)"
ARGS=$(cast abi-encode "constructor(address,uint256,uint256,address)" "$RELAYER" "$MAX_DEP" "$CAP" "$OWNER")
ADDR=$(deploy_contract "$BIN" "$ARGS" "$FUND")
CODE_BYTES=$(( ($(cast code "$ADDR" --rpc-url "$RPC" | wc -c) - 3) / 2 ))
echo "bridge: $ADDR  kode=${CODE_BYTES} byte"
[ "$CODE_BYTES" -gt 100 ] || { echo "kode bridge kosong"; exit 1; }

echo "--- verifikasi state"
echo "relayer()     = $(cast call "$ADDR" 'relayer()(address)' --rpc-url "$RPC")"
echo "maxPerDep()   = $(cast call "$ADDR" 'maxPerDeposit()(uint256)' --rpc-url "$RPC")"
echo "totalCap()    = $(cast call "$ADDR" 'totalCap()(uint256)' --rpc-url "$RPC")"
echo "poolBalance() = $(cast call "$ADDR" 'poolBalance()(uint256)' --rpc-url "$RPC")"
echo "owner()       = $(cast call "$ADDR" 'owner()(address)' --rpc-url "$RPC")"

if [ -n "$NEW_OWNER" ]; then
  echo "--- transfer ownership (2 langkah) ke $NEW_OWNER"
  cast send --rpc-url "$RPC" --private-key "$KEY" "$ADDR" 'transferOwnership(address)' "$NEW_OWNER" >/dev/null
  echo "pendingOwner = $(cast call "$ADDR" 'pendingOwner()(address)' --rpc-url "$RPC")"
  echo "owner masih  = $(cast call "$ADDR" 'owner()(address)' --rpc-url "$RPC") (calon owner harus panggil acceptOwnership())"
fi

printf 'BRIDGE_ADDRESS=%s\nBRIDGE_CHAIN_ID=%s\n' "$ADDR" "$CHAIN" > .bridge-address
echo "tersimpan di .bridge-address"
