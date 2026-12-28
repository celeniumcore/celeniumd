# Celenium L2 (chain ID 13371)

Celenium's L2 is an EVM-compatible chain that anchors its state on the Celenium L1.
This directory holds the chain specification and the two scripts that drive an L2 node:

| File | Role |
| --- | --- |
| `genesis-prod.json` | Chain spec for chain ID 13371, consumed by the execution client (reth) via `--chain`. |
| `follow-l2.py` | Follower: reads blocks from the public L2 feed (`L2_FOLLOW_SRC`) and inserts them into the local engine via the Engine API, then advances forkchoice. |
| `sequencer.py` | Single-node sequencer for local testing: seals blocks through the Engine API (`forkchoiceUpdatedV3` → `getPayloadV3` → `newPayloadV3`) from whatever is in the txpool. Not for production. |

## How the pieces fit

```
        L1 node (celeniumd)                     L2 node (reth, chain 13371)
   ┌──────────────────────────┐            ┌──────────────────────────────────┐
   │ consensus · mempool · P2P │◄── relayer ─►  JSON-RPC :8545 · engine :8551 │
   └──────────────────────────┘  (evm-      └──────────────────────────────────┘
                    ▲             relayer)         ▲ follow-l2.py / sequencer.py
                    │                               │
                    └─── bridge contracts ──────────┘
                           (evm-relayer/contracts)
```

- The **relayer** (`evm-relayer/`, binary `celenium-evm-relayer`) watches L1 payment
  outputs and submits the corresponding actions to the bridge contracts on L2, and
  relays L2 withdrawals back to L1.
- The **bridge contracts** live in `evm-relayer/contracts/` (Foundry project).
- The **L2 execution client** is [reth](https://github.com/paradigmxyz/reth); it is a
  separate binary and is not built from this repository. `packaging/pack.sh` expects
  `RETH_BIN` to point at it.

## Environment variables

Follower (`follow-l2.py`):

| Variable | Default in `packaging/celeniumd` | Meaning |
| --- | --- | --- |
| `FOLLOW_SRC` | `https://celenium.web.id/rpc` | Public L2 JSON-RPC feed to follow |
| `FOLLOW_DST_RPC` | `http://127.0.0.1:8545` | Local L2 JSON-RPC |
| `FOLLOW_ENGINE` | `http://127.0.0.1:8551` | Local L2 Engine API |
| `FOLLOW_JWT` | `~/.celeniumd/l2/jwt.hex` | JWT secret shared with the engine |

Sequencer (`sequencer.py`): `SEQ_ENGINE`, `SEQ_RPC`, `SEQ_PEER_RPC`, `SEQ_BLOCK_TIME`
(see the script header).

## Running with the bundled CLI

```bash
./celeniumd init    # copies genesis-prod.json + follow-l2.py into ~/.celeniumd/l2
./celeniumd start   # starts L1, L2 (reth), and the L2 follower
./celeniumd status  # reports L1, L2 block height, follower, mining
```
