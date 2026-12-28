#!/usr/bin/env python3
"""Follower L2 Celenium — dipakai celenium-node.

Menarik blok L2 dari RPC publik (HTTPS) lalu menyetornya ke engine reth lokal:
newPayloadV3 → status harus VALID → forkchoiceUpdatedV3. reth tidak meng-gossip
blok yang diimpor lewat Engine API, jadi blok baru disetor lewat jalur ini.

Env: FOLLOW_SRC, FOLLOW_DST_RPC, FOLLOW_ENGINE, FOLLOW_JWT
"""
import base64
import hashlib
import hmac
import http.client
import json
import os
import time
from urllib.parse import urlparse

SRC = os.environ.get("FOLLOW_SRC", "https://celenium.web.id/rpc")
DST_RPC = os.environ.get("FOLLOW_DST_RPC", "http://127.0.0.1:8545")
ENGINE = os.environ.get("FOLLOW_ENGINE", "http://127.0.0.1:8551")
JWT = os.environ.get("FOLLOW_JWT", os.path.expanduser("~/.celenium-node/l2/jwt.hex"))
ZERO32 = "0x" + "00" * 32


def jwt_token(path):
    secret = bytes.fromhex(open(path).read().strip().removeprefix("0x"))
    b64 = lambda b: base64.urlsafe_b64encode(b).rstrip(b"=").decode()
    header = b64(json.dumps({"alg": "HS256", "typ": "JWT"}).encode())
    now = int(time.time())
    claims = b64(json.dumps({"iat": now, "exp": now + 60}).encode())
    signing = f"{header}.{claims}".encode()
    sig = b64(hmac.new(secret, signing, hashlib.sha256).digest())
    return f"{header}.{claims}.{sig}"


class Rpc:
    def __init__(self, url):
        u = urlparse(url)
        self.https = u.scheme == "https"
        self.host = u.hostname
        self.port = u.port or (443 if self.https else 80)
        self.path = u.path or "/"
        self.conn = None

    def call(self, method, params, token=None, timeout=20):
        body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = f"Bearer {token}"
        for attempt in (0, 1):
            try:
                if self.conn is None:
                    cls = http.client.HTTPSConnection if self.https else http.client.HTTPConnection
                    self.conn = cls(self.host, self.port, timeout=timeout)
                self.conn.request("POST", self.path, body, headers)
                r = self.conn.getresponse()
                data = r.read()
                out = json.loads(data)
                if "error" in out:
                    raise RuntimeError(f"{method}: {out['error']}")
                return out["result"]
            except Exception:
                try:
                    self.conn.close()
                except Exception:
                    pass
                self.conn = None
                if attempt:
                    raise


def to_payload(b):
    """Blok JSON (eth_getBlockByNumber) → ExecutionPayloadV3."""
    return {
        "parentHash": b["parentHash"],
        "feeRecipient": b["miner"],
        "stateRoot": b["stateRoot"],
        "receiptsRoot": b["receiptsRoot"],
        "logsBloom": b["logsBloom"],
        "prevRandao": b["mixHash"],
        "blockNumber": b["number"],
        "gasLimit": b["gasLimit"],
        "gasUsed": b["gasUsed"],
        "timestamp": b["timestamp"],
        "extraData": b["extraData"],
        "baseFeePerGas": b["baseFeePerGas"],
        "blockHash": b["hash"],
        "transactions": b["transactions"],
        "withdrawals": b.get("withdrawals", []),
        "blobGasUsed": b.get("blobGasUsed", "0x0"),
        "excessBlobGas": b.get("excessBlobGas", "0x0"),
    }


def feed(block, eng, token):
    res = eng.call("engine_newPayloadV3", [to_payload(block), [], block.get("parentBeaconBlockRoot", ZERO32)], token)
    if res.get("status") != "VALID":
        print(f"blok {int(block['number'], 16)} ditolak: {res.get('status')} {res.get('validationError', '')}", flush=True)
        return False
    h = block["hash"]
    eng.call("engine_forkchoiceUpdatedV3", [{"headBlockHash": h, "safeBlockHash": h, "finalizedBlockHash": h}, None], token)
    return True


def main():
    src, dst, eng = Rpc(SRC), Rpc(DST_RPC), Rpc(ENGINE)
    print(f"follow-l2 mulai: src={SRC}", flush=True)
    while True:
        try:
            src_h = int(src.call("eth_blockNumber", [], timeout=20), 16)
            dst_h = int(dst.call("eth_blockNumber", []), 16)
            if src_h > dst_h:
                b = src.call("eth_getBlockByNumber", [hex(dst_h + 1), False])
                if b is None:
                    time.sleep(1)
                    continue
                if feed(b, eng, jwt_token(JWT)) and (dst_h + 1) % 500 == 0:
                    print(f"follow blok {dst_h + 1} ok", flush=True)
                continue  # catch-up tanpa jeda
            time.sleep(0.5)
        except Exception as e:
            print("follow error:", e, flush=True)
            time.sleep(2)


if __name__ == "__main__":
    main()
