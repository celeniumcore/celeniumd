#!/usr/bin/env python3
"""Bangun genesis.json L2 Celenium: bridge predeploy + pool terisi di blok 0.

Mode:
  python3 genesis_gen.py            # dev lokal: owner/relayer/dev EOA di-alloc
  python3 genesis_gen.py --prod     # produksi: TANPA premine; owner/relayer dari env
  OWNER=0x.. RELAYER=0x.. python3 genesis_gen.py [--prod]
"""
import json, os, sys, hashlib

RUNTIME = open("out/CeleniumBridge.bin-runtime").read().strip()
MC3 = open("out/Multicall3.bin-runtime").read().strip()
MC3_ADDR = "0xcA11bde05977b3631167028862bE2a173976CA11"  # alamat kanonik, stateless
PROD = "--prod" in sys.argv

CHAIN_ID = int(os.environ.get("CHAIN_ID", "13370"))
OWNER = os.environ.get("OWNER", "0xf39Fd6e51aad88F6F4ce6aB8827279cffFb92266")
REL = os.environ.get("RELAYER", "0x8B478165Ee1104095987a959Ed0a2F3572807ecc")
BRIDGE = os.environ.get("BRIDGE", "0x9fE46736679d2D9a65F0992F2272dE9f3c7fa6e0")
MAX_DEP = 1_000_000_000_000_000    # 1e15 pradha (cukup untuk uji gas)
CAP = 1_000_000_000_000_000_000    # 1e18 pradha = 10 miliar CEN
POOL = 1_000_000_000_000_000_000   # isi pool di blok 0 (mirror L1 lock)
FUND = 10_000_000_000_000_000_000_000  # 1e22 untuk akun dev (hanya mode lokal)

def slot_addr(a):
    return "0x" + "0" * 24 + a[2:].lower()

def slot_u(v):
    return "0x" + hex(v)[2:].rjust(64, "0")

# Layout v2 (urut deklarasi, address 20 byte):
# 0 owner, 1 pendingOwner, 2 relayer+paused(pack), 3 maxPerDeposit, 4 totalCap,
# 5 totalLocked, 6 exitNonce, 7 processedL1Tx (mapping), 8 pendingRelayer,
# 9 relayerEffective, 10 lock, 11 fundedTotal, 12 poolSeed
storage = {
    slot_u(0): slot_addr(OWNER),
    slot_u(2): slot_addr(REL),          # paused=false -> byte ke-21 tetap 0
    slot_u(3): slot_u(MAX_DEP),
    slot_u(4): slot_u(CAP),
    slot_u(5): slot_u(0),
    slot_u(6): slot_u(0),
    slot_u(11): slot_u(0),
    slot_u(12): slot_u(POOL),           # baseline invariant accountingOk()
}

extra = "0x" + "00" * 32 + REL[2:].lower() + "00" * 65  # clique vanity+signer+seal

alloc = {
    BRIDGE: {
        "balance": slot_u(POOL),
        "code": "0x" + RUNTIME.lower(),
        "storage": storage,
    },
    MC3_ADDR.lower(): {"balance": slot_u(0), "code": "0x" + MC3.lower()},
}
if not PROD:
    alloc[OWNER] = {"balance": slot_u(FUND)}
    alloc[REL] = {"balance": slot_u(FUND)}
else:
    # Relayer butuh bahan bakar L2 untuk memanggil deposit(); 0.05 CEN hanya cukup ~20 tx
    # dan pernah habis di tengah uji, jadi default dinaikkan. Matikan lewat RELAYER_GAS=0.
    gas = int(os.environ.get("RELAYER_GAS", "500000000000000000"))
    if gas > 0:
        alloc[REL] = {"balance": slot_u(gas)}
owner_gas = int(os.environ.get("OWNER_GAS", "100000000000000000"))
if owner_gas > 0:
    alloc[OWNER] = {"balance": slot_u(owner_gas)}

genesis = {
    "config": {
        "chainId": CHAIN_ID,
        "homesteadBlock": 0, "eip150Block": 0, "eip155Block": 0, "eip158Block": 0,
        "byzantiumBlock": 0, "constantinopleBlock": 0, "petersburgBlock": 0,
        "istanbulBlock": 0, "berlinBlock": 0, "londonBlock": 0,
        "shanghaiTime": 0, "cancunTime": 0,
        "clique": {"period": 2, "epoch": 30000},
    },
    "nonce": "0x0",
    "timestamp": "0x0",
    "extraData": extra,
    "gasLimit": "0x1c9c380",
    # Base fee default 1 gwei membuat tiap deposit() menelan ~0.00024 CEN dari gas relayer.
    # 3,9e6 wei cukup untuk tx langsung masuk dan memperpanjang bahan bakar; base fee tetap
    # turun sendiri di blok kosong sesuai EIP-1559.
    "baseFeePerGas": "0x3b9aca",
    "difficulty": "0x1",
    "mixHash": "0x" + "00" * 32,
    "coinbase": "0x" + "00" * 20,
    "alloc": alloc,
}

out = json.dumps(genesis, indent=2)
name = "genesis.prod.json" if PROD else "genesis.json"
open(name, "w").write(out)
print(name, len(out), "byte", "| PROD" if PROD else "| DEV")
print("chainId", CHAIN_ID, "| runtime", len(RUNTIME)//2, "byte")
print("bridge", BRIDGE, "| pool", POOL, "| cap", CAP, "| premine", 0 if PROD else 2)
print("sha256", hashlib.sha256(out.encode()).hexdigest()[:16])
