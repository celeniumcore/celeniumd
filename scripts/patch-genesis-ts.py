#!/usr/bin/env python3
"""Patch the genesis timestamp inside a built celenium binary.

The timestamp is stored as a raw `u64` (little-endian) in each of the four
network genesis blocks, not as text, so it cannot be found with a decimal
string search. Expect exactly 4 occurrences; anything else means the binary
predates the current constants or was built from different source.

Usage:
    patch-genesis-ts.py <binary> [<new-ts-ms> | --now]

Without a value it reports the occurrences it finds and exits.
"""
import re
import struct
import sys
import time
from pathlib import Path

# The timestamp baked into the last build, read from genesis.rs at run time.
# (A hardcoded constant went stale when the source timestamp moved to
# 1794081600000 and the patch silently found 0 occurrences.)
EXPECTED = 4
GENESIS_RS = Path(__file__).resolve().parent.parent / "consensus/core/src/config/genesis.rs"


def source_ts() -> int:
    """Return the genesis timestamp currently written in genesis.rs."""
    text = GENESIS_RS.read_text()
    vals = set(int(v) for v in re.findall(r"timestamp:\s*(\d+)", text))
    if len(vals) != 1:
        raise SystemExit(f"error: genesis.rs holds {len(vals)} distinct timestamps: {sorted(vals)}")
    return vals.pop()


def find(data: bytes, value: int) -> list[int]:
    needle = struct.pack("<Q", value)
    offsets, i = [], 0
    while True:
        j = data.find(needle, i)
        if j < 0:
            return offsets
        offsets.append(j)
        i = j + 1


def main() -> int:
    if len(sys.argv) < 2:
        print((__doc__ or "").strip())
        return 2

    path = Path(sys.argv[1])
    data = path.read_bytes()
    cur = source_ts()

    if len(sys.argv) == 2:
        offs = find(data, cur)
        print(f"{path}: {len(offs)} occurrence(s) of ts {cur} at {[hex(o) for o in offs]}")
        print(f"expected {EXPECTED}: {'OK' if len(offs) == EXPECTED else 'MISMATCH — binary is stale'}")
        return 0 if len(offs) == EXPECTED else 1

    new_ts = int(time.time() * 1000) if sys.argv[2] == "--now" else int(sys.argv[2])
    if not 1_600_000_000_000 < new_ts < 4_000_000_000_000:
        print(f"refusing: {new_ts} is not a plausible ms timestamp")
        return 1

    offs = find(data, cur)
    if len(offs) != EXPECTED:
        print(f"error: found {len(offs)} occurrence(s), expected {EXPECTED}; aborting")
        return 1

    new_bytes = struct.pack("<Q", new_ts)
    out = bytearray(data)
    for off in offs:
        out[off : off + 8] = new_bytes

    path.write_bytes(bytes(out))
    print(f"patched {path}: ts {cur} -> {new_ts} at {[hex(o) for o in offs]}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
