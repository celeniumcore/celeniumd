#!/usr/bin/env python3
"""Audit suplai L2 vs cadangan L1 (gerbang B-5). Hanya stdlib.

Membaca alloc genesis L2 + saldo hidup via JSON-RPC lalu membandingkan dengan
cadangan L1 yang benar-benar terkunci. Jalankan: python3 supply-audit.py
"""
import json
import os
import sys
import urllib.request

RPC = os.environ.get("L2_RPC", "https://celenium.web.id/rpc")
V4 = os.environ.get("BRIDGE_V4", "0xaD69E2ff5cf8516DB670452e8Ed0260d876D466d")
V3 = os.environ.get("BRIDGE_V3", "0xbAd110112C97d6A3Fd577aB0F041CedFD5783483")
HERE = os.path.dirname(os.path.abspath(__file__))
GENESIS = os.path.join(HERE, "..", "..", "l2", "genesis-prod.json")
# Cadangan L1 yang terkunci untuk jembatan (isi manual setelah verifikasi L1).
L1_LOCKED_PRADHA = int(os.environ.get("L1_LOCKED_PRADHA", "0"))


def rpc(method, params):
    req = urllib.request.Request(
        RPC,
        data=json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=20) as r:
        out = json.load(r)
    if "error" in out:
        raise RuntimeError(out["error"])
    return out["result"]


def bal(addr):
    return int(rpc("eth_getBalance", [addr, "latest"]), 16)


def call_uint(addr, selector):
    return int(rpc("eth_call", [{"to": addr, "data": selector}, "latest"]), 16)


def main():
    g = json.load(open(GENESIS))
    alloc = g.get("alloc", g)
    print(f"RPC L2: {RPC}")
    print("== alloc genesis ==")
    total = 0
    rows = []
    for a, v in alloc.items():
        b = int(v.get("balance", "0"), 16) if isinstance(v.get("balance"), str) else int(v.get("balance", 0))
        total += b
        rows.append((a, b))
    for a, b in sorted(rows, key=lambda x: -x[1]):
        print(f"  {a}  {b / 1e18:.6f} CEN  (live {bal(a) / 1e18:.6f})")
    print(f"genesis total : {total / 1e18:.6f} CEN")
    pool = call_uint(V4, "0x96365d44")  # poolBalance()
    ok = call_uint(V4, "0x285465d2")  # accountingOk()
    paused_v4 = call_uint(V4, "0x5c975abb")  # paused()
    paused_v3 = call_uint(V3, "0x5c975abb")
    print("== jembatan ==")
    print(f"V4 {V4}: pool={pool / 1e18:.6f} CEN, accountingOk={bool(ok)}, paused={bool(paused_v4)}")
    print(f"V3 {V3}: saldo={bal(V3) / 1e18:.6f} CEN, paused={bool(paused_v3)} (dana terhenti)")
    backed = L1_LOCKED_PRADHA / 1e8
    print("== cadangan L1 ==")
    print(f"terkunci di L1 (setara CEN): {backed:.6f}")
    supply = total / 1e18
    print(f"suplai L2 genesis: {supply:.6f} CEN | selisih vs cadangan: {(supply - backed):.6f} CEN")
    if supply > backed:
        print("STATUS B-5: TERBUKA — suplai L2 melebihi cadangan L1 yang terkunci")
        return 1
    print("STATUS B-5: HIJAU")
    return 0


if __name__ == "__main__":
    sys.exit(main())
