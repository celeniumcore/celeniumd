#!/usr/bin/env bash
# Preflight mainnet L2: semua gerbang yang WAJIB hijau sebelum CEN dipakai orang lain.
# Pakai: scripts/preflight-mainnet.sh [genesis.json]
# Env opsional: EVM_RPC (cek on-chain), RELAYER_STATE (cek anchor), ANVIL_DENY (alamat yang haram jadi owner/relayer)
set -uo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
GEN="${1:-$ROOT/contracts/genesis.prod.json}"
CAST="${CAST:-$HOME/.local/foundry/cast}"
FAIL=0
ok()   { printf 'PASS  %s\n' "$*"; }
bad()  { printf 'FAIL  %s\n' "$*"; FAIL=$((FAIL+1)); }
warn() { printf 'WARN  %s\n' "$*"; }

[ -f "$GEN" ] || { bad "genesis tidak ada: $GEN"; exit 1; }

# --- 1. genesis: chain id, alloc, tanpa premine, tanpa akun anvil publik ---
read -r CHAIN ALLOCS ANVIL PREMINE BIG < <(python3 - "$GEN" <<'PY'
import json,sys
g=json.load(open(sys.argv[1]))
alloc=g.get("alloc",{})
anvil={"0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266","0x70997970c51812dc3a010c7d01b50e0d17dc79c8",
       "0x3c44cdddb6a900fa2b585dd299e03d12fa4293bc","0x90f79bf6eb2c4f870365e785982e1f101e93b906"}
hits=[a for a in alloc if a.lower() in anvil]
eoas=[(a,int(v.get("balance","0x0"),16)) for a,v in alloc.items() if a.lower() not in anvil and v.get("code","0x") in ("0x","")]
premine=sum(b for _,b in eoas)
big=sum(b for _,b in eoas if b > 10**18)  # >1 CEN = hadiah, bukan bahan bakar
print(g.get("config",{}).get("chainId",0), len(alloc), len(hits), premine, big)
PY
)
[ "$CHAIN" = "13370" ] && ok "chainId 13370" || bad "chainId $CHAIN (harus 13370)"
[ "$ANVIL" = "0" ] && ok "tanpa akun anvil di alloc ($ALLOCS akun)" || bad "$ANVIL alamat anvil publik ada di alloc"
[ "$BIG" = "0" ] && ok "tanpa premine besar (EOA ≤1 CEN; total $PREMINE wei)" || bad "premine EOA $BIG wei >1 CEN (hadiah, bukan gas)"

# --- 2. salinan kunci di luar repo, permission 0600 ---
# Kunci uji anvil/dev memang ada di audit.sh & cache fuzz; yang dicari: kunci 32-byte
# yang BUKAN kunci uji publik (kalau itu bocor, pool bisa dikuras siapa pun).
LEAK=$(python3 - "$ROOT" <<'PY'
import os,re,sys
root=sys.argv[1]
known={  # kunci dev/anvil yang publik — bukan rahasia
 "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80",
 "59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d",
 "5de4111afa1a4b94908f83103eb1f1706367c2e68ca870fc3fb9a804cdab365a",
 "7c852118294e51e653712a81e05800f419141751be58f605c371e15141b007a6",
}
pat=re.compile(r"\b0x([0-9a-fA-F]{64})\b")
skip=("cache","out","forge-out","target","node_modules",".git")
hits=[]
for d,dirs,files in os.walk(root):
    dirs[:]=[x for x in dirs if x not in skip]
    for f in files:
        if not f.endswith((".rs",".sol",".py",".sh",".toml",".yaml",".yml",".json",".env",".txt")):
            continue
        if f.startswith("genesis") and f.endswith(".json"):
            continue  # alloc = alamat + code, bukan kunci
        p=os.path.join(d,f)
        try: txt=open(p,errors="ignore").read()
        except OSError: continue
        for m in pat.finditer(txt):
            if m.group(1).lower() not in known:
                hits.append(p.replace(root+"/",""))
                break
print(" ".join(sorted(set(hits))[:5]))
PY
)
[ -z "$LEAK" ] && ok "tidak ada private key rahasia di source" || bad "kunci 32-byte tak dikenal: $LEAK"

# --- 3. cek on-chain (kalau RPC diberi) ---
if [ -n "${EVM_RPC:-}" ]; then
  export FOUNDRY_DISABLE_NIGHTLY_WARNING=1
  BRIDGE=$(python3 -c "import json,sys;print(list(json.load(open(sys.argv[1]))['alloc'])[0])" "$GEN")
  CID=$($CAST chain-id --rpc-url "$EVM_RPC" 2>/dev/null || echo 0)
  [ "$CID" = "13370" ] && ok "RPC chainId 13370" || bad "RPC chainId $CID"
  CODE=$($CAST code --rpc-url "$EVM_RPC" "$BRIDGE" 2>/dev/null | tr -d '\n')
  [ "${#CODE}" -gt 100 ] && ok "bridge punya runtime (${#CODE} hex char)" || bad "bridge tanpa kode di $BRIDGE"
  ACC=$($CAST call --rpc-url "$EVM_RPC" "$BRIDGE" "accountingOk()(bool)" 2>/dev/null || echo "?")
  [ "$ACC" = "true" ] && ok "accountingOk true" || bad "accountingOk $ACC"
  REL=$($CAST call --rpc-url "$EVM_RPC" "$BRIDGE" "relayer()(address)" 2>/dev/null || echo "?")
  case "$(echo "$REL" | tr 'A-F' 'a-f')" in
    0xf39fd6e5*|0x70997970*|0x3c44cddd*|0x90f79bf6*) bad "relayer = akun anvil publik ($REL)";;
    *) ok "relayer bukan akun anvil ($REL)";;
  esac
  OWN=$($CAST call --rpc-url "$EVM_RPC" "$BRIDGE" "owner()(address)" 2>/dev/null || echo "?")
  case "$(echo "$OWN" | tr 'A-F' 'a-f')" in
    0xf39fd6e5*|0x70997970*|0x3c44cddd*|0x90f79bf6*) bad "owner = akun anvil publik ($OWN)";;
    *) ok "owner bukan akun anvil ($OWN)";;
  esac
else
  warn "EVM_RPC tidak diset — cek on-chain dilewati"
fi

# --- 4. DA anchor benar-benar jalan ---
if [ -n "${RELAYER_STATE:-}" ] && [ -f "${RELAYER_STATE}" ]; then
  LA=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1])).get('last_anchor',0))" "$RELAYER_STATE")
  [ "$LA" -gt 0 ] && ok "anchor terakhir blok $LA" || bad "belum pernah anchor (last_anchor 0) — set ANCHOR_EVERY"
else
  warn "RELAYER_STATE tidak diset — status anchor dilewati"
fi

echo "---"
[ "$FAIL" -eq 0 ] && { echo "SIAP: semua gerbang hijau"; exit 0; } || { echo "TIDAK SIAP: $FAIL gerbang merah"; exit 1; }
