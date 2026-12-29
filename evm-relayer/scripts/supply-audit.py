#!/usr/bin/env python3
"""Audit B-5: suplai L2 vs cadangan L1. Hanya stdlib.

Suplai L2 dikelompokkan:
  terbakar          : 0x000...0000 dan 0x000...dEaD (termasuk 1,0 CEN premine 0x9fE4 yang
                      diambil lewat CREATE nonce replay dari deployer Hardhat publik 0xf39F)
  sisa_premine      : 0x9fE4... (sekarang 0; disimpan untuk verifikasi)
  beku di kontrak   : 0x0494..., 0xdD1B..., V2 0x22aa..., V3 0xbAd1... (paused)
  aktif             : owner L2, relayer L2, pool V4 0xaD69...
Cadangan L1 = saldo BRIDGE_L1_ADDRESS dalam pradha (lihat
`celenium-evm-relayer balance mainnet` di VPS). Status HIJAU bila aktif <= cadangan.
"""
import json
import os
import sys
import urllib.request

RPC = os.environ.get("L2_RPC", "https://celenium.web.id/rpc")
V4 = "0xaD69E2ff5cf8516DB670452e8Ed0260d876D466d"
L1_RESERVE_PRADHA = int(os.environ.get("L1_LOCKED_PRADHA", "49989800"))

GROUPS = {
    "terbakar": [
        "0x0000000000000000000000000000000000000000",
        "0x000000000000000000000000000000000000dEaD",
    ],
    "sisa_premine": ["0x9fE46736679d2D9a65F0992F2272dE9f3c7fa6e0"],
    "beku_kontrak": [
        "0x04942775e837DF165A888DCEFC59F4876596615b",
        "0xdD1B503DAeD88Ac618d629f3E359cbaF40A33a8B",
        "0x22aa0338a34885Cf7906ED95613B03AfE31a99A9",
        "0xbAd110112C97d6A3Fd577aB0F041CedFD5783483",
    ],
    "aktif": [
        "0xE4FA7CB8D41c1Df97dde76CC7eB5aaA7A54046a3",  # owner L2
        "0x84a7bDff7aC5591C3Bfd6bfA8ebd19cd4f9F3527",  # relayer L2
        V4,  # pool V4
    ],
}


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


def main():
    totals = {}
    print(f"RPC L2: {RPC}")
    for group, addrs in GROUPS.items():
        s = 0
        print(f"== {group} ==")
        for a in addrs:
            b = bal(a)
            s += b
            print(f"  {a}  {b / 1e18:.9f} CEN")
        totals[group] = s
        print(f"  subtotal: {s / 1e18:.9f} CEN")
    live = sum(totals.values())
    active = totals["aktif"]
    reserve = L1_RESERVE_PRADHA / 1e8
    print("== ringkasan ==")
    print(f"suplai L2 terukur : {live / 1e18:.9f} CEN (genesis 1,6 CEN; selisih baseFee terbakar)")
    print(f"aktif (bisa jalan) : {active / 1e18:.9f} CEN")
    print(f"terkunci + beku    : {(totals['sisa_premine'] + totals['beku_kontrak']) / 1e18:.9f} CEN")
    print(f"terbakar           : {totals['terbakar'] / 1e18:.9f} CEN")
    print(f"cadangan L1        : {reserve:.6f} CEN ({L1_RESERVE_PRADHA} pradha)")
    if reserve <= 0:
        print("STATUS B-5: TERBUKA (cadangan L1 nol)")
        return 1
    cov = reserve / (active / 1e18) if active else float("inf")
    print(f"coverage aktif     : {cov:.2f}x")
    if active / 1e18 <= reserve:
        print("STATUS B-5: HIJAU — cadangan L1 menutupi seluruh suplai L2 aktif")
        return 0
    print(f"STATUS B-5: TERBUKA — aktif melebihi cadangan {active / 1e18 - reserve:.9f} CEN")
    return 1


if __name__ == "__main__":
    sys.exit(main())
