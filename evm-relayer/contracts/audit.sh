#!/usr/bin/env bash
# Uji adversarial CeleniumBridge (CEN native di L2 / canonical bridge).
# Deploy instance bersih, lalu 10 cek. Pakai: ./audit.sh [rpc]
set -u
RPC=${1:-http://127.0.0.1:8546}
CAST=${CAST:-$(command -v cast || echo "$HOME/.local/foundry/cast")}
export FOUNDRY_DISABLE_NIGHTLY_WARNING=1
OWNER=0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266
OWNERKEY=0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80
REL=0x70997970C51812dc3A010C7d01b50e0d17dc79C8
RELKEY=0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d
FUND=1000000000000000
MAXDEP=1000000000000
ok(){ echo "PASS  $1"; }
bad(){ echo "FAIL  $1"; }
tx(){ echo 0x$(openssl rand -hex 32); }

cd "$(dirname "$0")"
OUT=$(DEPLOYER_KEY=$OWNERKEY FUND_AMOUNT=$FUND ./deploy-bridge.sh "$RPC" "$REL" "$MAXDEP" "$FUND" 2>&1) || { echo "$OUT" | tail -5; exit 1; }
C=$(printf '%s\n' "$OUT" | awk '/^bridge:/ {print $2}')
[ -n "$C" ] || { echo "$OUT" | tail -5; echo "deploy gagal"; exit 1; }
echo "kontrak uji: $C"

# 1. non-relayer tidak bisa deposit
out=$($CAST call $C "deposit(bytes32,address,uint256,uint64)" $(tx) $OWNER 1000 1 --from $OWNER --rpc-url $RPC 2>&1)
case "$out" in *relayer*) ok "non-relayer ditolak";; *) bad "non-relayer: $out";; esac

# 2. relayer deposit -> native terkirim
U=$($CAST wallet new --json | python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["address"])')
$CAST send $C "deposit(bytes32,address,uint256,uint64)" $(tx) $U 1000 1 --private-key $RELKEY --rpc-url $RPC >/dev/null 2>&1
bal=$($CAST balance $U --rpc-url $RPC)
[ "$bal" = "1000" ] && ok "deposit kredit native 1000 wei" || bad "saldo native: $bal"

# 3. replay txid sama
TXR=$(tx)
$CAST send $C "deposit(bytes32,address,uint256,uint64)" $TXR $U 1000 2 --private-key $RELKEY --rpc-url $RPC >/dev/null 2>&1
out=$($CAST call $C "deposit(bytes32,address,uint256,uint64)" $TXR $U 1000 2 --from $REL --rpc-url $RPC 2>&1)
case "$out" in *replay*) ok "replay txid ditolak";; *) bad "replay: $out";; esac

# 4. amount di atas batas
out=$($CAST call $C "deposit(bytes32,address,uint256,uint64)" $(tx) $U 1000000000001 1 --from $REL --rpc-url $RPC 2>&1)
case "$out" in *amount*) ok "amount > maxPerDeposit ditolak";; *) bad "amount: $out";; esac

# 5. amount nol
out=$($CAST call $C "deposit(bytes32,address,uint256,uint64)" $(tx) $U 0 1 --from $REL --rpc-url $RPC 2>&1)
case "$out" in *amount*) ok "amount nol ditolak";; *) bad "amount nol: $out";; esac

# 6. exit dengan value tidak sama (tidak boleh klaim tanpa bayar)
UK=$($CAST wallet new --json | python3 -c 'import json,sys; print(json.load(sys.stdin)[0]["private_key"])')
UU=$($CAST wallet address --private-key $UK)
$CAST send $C "deposit(bytes32,address,uint256,uint64)" $(tx) $UU 500000000 3 --private-key $RELKEY --rpc-url $RPC >/dev/null 2>&1
out=$($CAST call $C "requestExit(uint256,bytes)" 200000000 0x1122334455667788990011223344556677889900 --value 199999999 --from $UU --rpc-url $RPC 2>&1)
case "$out" in *amount*) ok "exit dengan msg.value != amount ditolak";; *) bad "exit mismatch: $out";; esac

# 7. exit sah: native masuk pool, totalLocked turun
out=$($CAST send $C "requestExit(uint256,bytes)" 200000000 0x1122334455667788990011223344556677889900 --value 200000000 --private-key $UK --rpc-url $RPC 2>&1)
case "$out" in *"status               1"*) ok "requestExit sah sukses";; *) bad "requestExit: $out";; esac
tl=$($CAST call $C "totalLocked()(uint256)" --rpc-url $RPC | awk '{print $1}')
[ "$tl" = "300002000" ] && ok "totalLocked turun 5e8-2e8 -> 300002000" || bad "totalLocked: $tl"
en=$($CAST call $C "exitNonce()(uint64)" --rpc-url $RPC | awk '{print $1}')
[ "$en" = "1" ] && ok "exitNonce naik ke 1" || bad "exitNonce: $en"

# 8. pause menolak deposit
$CAST send $C "setPaused(bool)" true --private-key $OWNERKEY --rpc-url $RPC >/dev/null 2>&1
out=$($CAST call $C "deposit(bytes32,address,uint256,uint64)" $(tx) $U 1000 4 --from $REL --rpc-url $RPC 2>&1)
case "$out" in *paused*) ok "deposit saat pause ditolak";; *) bad "pause: $out";; esac
$CAST send $C "setPaused(bool)" false --private-key $OWNERKEY --rpc-url $RPC >/dev/null 2>&1

# 9. non-owner tidak bisa pause
out=$($CAST call $C "setPaused(bool)" true --from $REL --rpc-url $RPC 2>&1)
case "$out" in *owner*) ok "non-owner setPaused ditolak";; *) bad "owner: $out";; esac

# 10. invariant supply: pool + totalLocked == dana awal (CEN tidak bisa dicetak)
pool=$($CAST call $C "poolBalance()(uint256)" --rpc-url $RPC | awk '{print $1}')
sum=$((pool + tl))
[ "$sum" = "$FUND" ] && ok "invariant pool+totalLocked = $FUND (supply konstan)" || bad "invariant: pool=$pool + tl=$tl = $sum != $FUND"
echo "INFO  kontrak=$C pool=$pool totalLocked=$tl"
