#!/usr/bin/env python3
"""Sequencer minimal untuk chain reth tanpa --dev.

Kenapa engine API, bukan `--dev`: `--dev` membuat reth menyegel blok sendiri
dengan 20 akun Anvil terbuka dan discovery mati, jadi itu bukan chain.
Driver ini menyegel blok lewat jalur resmi konsensus-mesin:

    forkchoiceUpdatedV3(payloadAttributes) -> getPayloadV3 -> newPayloadV3 -> forkchoiceUpdatedV3

Blok hanya berisi transaksi yang benar-benar ada di txpool. Tidak ada kunci
privat di sisi node: penanda tangan transaksi tetap pemilik dana masing-masing.

Dipakai hanya untuk pengujian lokal: satu sequencer = satu titik kegagalan.
"""
import hashlib
import hmac
import json
import os
import sys
import time
import urllib.request

ENGINE = os.environ.get("SEQ_ENGINE", "http://127.0.0.1:8551")
RPC = os.environ.get("SEQ_RPC", "http://127.0.0.1:8546")
PEER_RPC = os.environ.get("SEQ_PEER_RPC", "")  # node standby (WSL) via tunnel -R 18546
BLOCK_TIME = 2
ZERO32 = "0x" + "00" * 32


def jwt_token(path):
    """Token HS256 sesuai spec engine API: iat sekarang, exp +60 detik."""
    secret = bytes.fromhex(open(path).read().strip().removeprefix("0x"))
    b64 = lambda b: __import__("base64").urlsafe_b64encode(b).rstrip(b"=").decode()
    header = b64(json.dumps({"alg": "HS256", "typ": "JWT"}).encode())
    now = int(time.time())
    claims = b64(json.dumps({"iat": now, "exp": now + 60}).encode())
    signing = f"{header}.{claims}".encode()
    sig = b64(hmac.new(secret, signing, hashlib.sha256).digest())
    return f"{header}.{claims}.{sig}"


def call(url, method, params, token=None):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
    req = urllib.request.Request(url, body, {"Content-Type": "application/json"})
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    with urllib.request.urlopen(req, timeout=15) as r:
        out = json.loads(r.read())
    if "error" in out:
        raise RuntimeError(f"{method}: {out['error']}")
    return out["result"]


def peer_height():
    """Tinggi node standby (WSL) lewat tunnel. None bila tak diset/tak dijawab."""
    if not PEER_RPC:
        return None
    body = b'{"jsonrpc":"2.0","id":1,"method":"eth_blockNumber","params":[]}'
    try:
        req = urllib.request.Request(PEER_RPC, body, {"Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=3) as r:
            return int(json.loads(r.read())["result"], 16)
    except Exception:
        return None


def main():
    jwt_path = sys.argv[1]
    head = call(RPC, "eth_getBlockByNumber", ["latest", False])
    my_h = int(head["number"], 16)
    while True:
        # Standby (WSL) lebih tinggi = kita pernah mati dan dia mengambil alih.
        # Tunggu replikator menyetor bloknya ke node ini sampai tinggi sama.
        ph = peer_height()
        if ph is not None and ph > my_h:
            head = call(RPC, "eth_getBlockByNumber", ["latest", False])
            my_h = int(head["number"], 16)
            time.sleep(1)
            continue
        token = jwt_token(jwt_path)
        ts = int(head["timestamp"], 16) + BLOCK_TIME
        attrs = {
            "timestamp": hex(ts),
            "prevRandao": ZERO32,
            "suggestedFeeRecipient": "0x0000000000000000000000000000000000000000",
            "withdrawals": [],
            "parentBeaconBlockRoot": ZERO32,
        }
        state = {"headBlockHash": head["hash"], "safeBlockHash": head["hash"],
                 "finalizedBlockHash": head["hash"]}
        fc = call(ENGINE, "engine_forkchoiceUpdatedV3", [state, attrs], token)
        pid = fc["payloadId"]
        payload = call(ENGINE, "engine_getPayloadV3", [pid], token)["executionPayload"]
        res = call(ENGINE, "engine_newPayloadV3", [payload, [], ZERO32], token)
        if res["status"] != "VALID":
            print(f"blok {payload['number']} ditolak: {res['status']}", flush=True)
            time.sleep(BLOCK_TIME)
            continue
        canary = {"headBlockHash": payload["blockHash"], "safeBlockHash": payload["blockHash"],
                  "finalizedBlockHash": payload["blockHash"]}
        call(ENGINE, "engine_forkchoiceUpdatedV3", [canary, None], token)
        head = {"hash": payload["blockHash"], "timestamp": payload["timestamp"]}
        my_h = int(payload["blockNumber"], 16)
        print(f"blok {int(payload['blockNumber'], 16)} txs={len(payload['transactions'])} "
              f"gas={int(payload['gasUsed'], 16)}", flush=True)
        time.sleep(BLOCK_TIME)


if __name__ == "__main__":
    main()
