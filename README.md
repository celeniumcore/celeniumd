# Celeniumd

[![ISC License](https://img.shields.io/badge/license-ISC-blue.svg)](https://choosealicense.com/licenses/isc/)

Celeniumd is the reference full node implementation of Celenium (CEN), a proof-of-work blockDAG network — the node, the L2 chain, and the mining server in one binary set. One node runs the whole stack:

- **L1** — the Celenium blockDAG node: GHOSTDAG consensus, rafflesiaHash proof-of-work, UTXO ledger, mempool, P2P networking, and JSON-RPC / wRPC / gRPC services.
- **L2** — an EVM-compatible chain (chain ID 13371): chain spec, bridge contracts, L1 ⇄ L2 relayer, and an L2 follower/sequencer.
- **Mining** — a Stratum server with a built-in CPU miner that submits blocks to the local L1 node.

## What is Celenium

Celenium is a proof-of-work blockDAG network built on GHOSTDAG and rafflesiaHash, developed from Kaspa's Rust codebase. It targets 10 blocks per second and uses the `cen69` address prefix. Project information is published at [celenium.web.id](https://celenium.web.id).

## Repository layout

| Path | Component | Role |
| --- | --- | --- |
| `celeniumd/` | L1 daemon | Celenium node binary: consensus, mempool, P2P, RPC |
| `consensus/` | Consensus | GHOSTDAG, PoW, DAG references, commitments |
| `core/` | Core | UTXO ledger, mempool, block builder |
| `crypto/` | Crypto | Hashes, addresses, merkle, txscript |
| `database/` | Database | Storage engine |
| `mining/` | Mining | Mining manager, block templates |
| `protocol/` | P2P | Wire protocol, flows, mining notifications |
| `rpc/` | RPC | JSON-RPC, wRPC, gRPC services |
| `components/` | Services | Connection, address, and consensus managers |
| `indexes/` | Indexes | UTXO index and index processor |
| `bridge/` | Stratum bridge | Stratum server that feeds miners and submits blocks to the local node |
| `evm-relayer/` | L2 relayer | L1 ⇄ L2 relayer, bridge contracts (Foundry), bridge tests |
| `l2/` | L2 chain | Chain spec (chain ID 13371), follower, sequencer |
| `packaging/` | CLI | `celeniumd` lifecycle CLI and `pack.sh` tarball builder |
| `docs/` | Docs | Protocol, emission, mining, tokenomics |
| `docker/` | Docker | Dockerfiles for the node and the stratum bridge |

## Requirements

- Linux x86_64 or WSL2 (Ubuntu)
- Rust 1.95 or newer to build from source
- `python3` and `curl`
- An L2 execution client ([reth](https://github.com/paradigmxyz/reth)) binary for the L2 node; it is distributed separately from this repository

## Building from source

```bash
# L1 node
cargo build --release -p celeniumd

# Stratum bridge with the built-in CPU miner
cargo build --release -p celenium-stratum-bridge --features rkstratum_cpu_miner

# L2 relayer
cargo build --release -p celenium-evm-relayer
```

The binaries land in `target/release/`: `celeniumd` (L1 node), `stratum-bridge` (mining), `celenium-evm-relayer` (L2 relayer).

To assemble the distribution tarball (CLI + binaries + L2 files):

```bash
RETH_BIN=/path/to/reth bash packaging/pack.sh
```

`packaging/pack.sh` refuses to run if the bridge was built without the `rkstratum_cpu_miner` feature.

## Running a node

From the repository tree, after building:

```bash
packaging/celeniumd init      # prepare ~/.celeniumd and fetch the L2 snapshot (once)
packaging/celeniumd start     # start L1, L2, and the L2 follower
packaging/celeniumd status    # L1, L2, follower, mining
```

In the distribution tarball the same CLI sits at the root:

```bash
./celeniumd mine cen69:q... [threads]
./celeniumd stop
```

`mine` starts the Stratum server on `0.0.0.0:5556` for local workers plus the built-in CPU miner (default 1 thread), which submits blocks to the local L1 node. Mining can start while the L1 node is still syncing; rewards are paid to the address passed to `mine`.

## Commands

| Command | Description |
| --- | --- |
| `init` | Create `~/.celeniumd` and download the L2 snapshot |
| `start` | Start L1, L2, and the L2 follower |
| `mine <address> [threads]` | Start the Stratum server and CPU miner |
| `stop` | Stop L1, L2, follower, and miner |
| `restart` | Stop, then start |
| `status` | Report the status of every component |
| `logs [l1\|l2\|follow\|mine]` | Tail component logs |
| `version` | Print the version |

## Data directory

`init` prepares `~/.celeniumd` (override with `CELENIUMD_HOME`):

- `l1/` — L1 node data
- `l2/` — L2 data, genesis, and JWT secret
- `mining/` — Stratum configuration
- `logs/` — component logs

## Ports and configuration

| Service | Default | Environment variable |
| --- | --- | --- |
| L1 JSON-RPC | `127.0.0.1:26110` | `L1_RPC_PORT` |
| L1 P2P | `0.0.0.0:26111` | `L1_P2P_PORT` |
| L1 wRPC (borsh) | `127.0.0.1:27110` | `L1_BORSH_PORT` |
| L2 JSON-RPC | `127.0.0.1:8545` | `L2_RPC_PORT` |
| L2 Engine API | `127.0.0.1:8551` | `L2_ENGINE_PORT` |
| L2 P2P | `0.0.0.0:30303` | `L2_P2P_PORT` |
| L2 metrics | `127.0.0.1:9009` | `L2_METRICS_PORT` |
| Stratum | `0.0.0.0:5556` | `MINING_PORT` |
| Mining dashboard | `:3032` | `MINING_DASH_PORT` |
| Mining Prometheus | `:2115` | `MINING_PROM_PORT` |

Other variables: `L1_SEED` (default mainnet seed `109.123.235.168:30026`), `L2_FOLLOW_SRC` (default `https://celenium.web.id/rpc`), `SNAPSHOT_URL`, `MINING_THREADS`, `CELENIUMD_HOME`, `RETH_BIN` (build-time only, for `packaging/pack.sh`).

## Running as a service

Example systemd unit (`/etc/systemd/system/celeniumd.service`):

```ini
[Unit]
Description=Celenium full node (celeniumd)
After=network-online.target

[Service]
Type=forking
User=<user>
ExecStart=/opt/celeniumd/celeniumd start
ExecStop=/opt/celeniumd/celeniumd stop
RemainAfterExit=yes

[Install]
WantedBy=multi-user.target
```

## Mining

Miners connect to the local Stratum server (`:5556`) or let the built-in CPU miner do the work:

```bash
./celeniumd mine cen69:q... 4
```

The `bridge/` crate implements the Stratum server, share accounting, and block submission to the local node over its JSON-RPC. Mining payouts go to the address passed to `mine`.

## Releases

Prebuilt Linux x86_64 tarballs (CLI + `celeniumd` + `stratum-bridge` + `reth` + L2 files) are published under [Releases](https://github.com/celeniumcore/celeniumd/releases). The latest is `celeniumd-2.1.0-linux-x64.tar.gz` with a matching `.sha256` file.

## Documentation

- Protocol and release notes: [celeniumcore/celenium](https://github.com/celeniumcore/celenium)
- Website and mining guide: [celenium.web.id](https://celenium.web.id) · [celenium.web.id/mining](https://celenium.web.id/mining)
- L2 chain spec and follower/sequencer: [`l2/README.md`](l2/README.md)
- L2 relayer architecture: [`evm-relayer/EVM-ARCHITECTURE.md`](evm-relayer/EVM-ARCHITECTURE.md)

## Issue tracker

The [integrated GitHub issue tracker](https://github.com/celeniumcore/celeniumd/issues) is used for this project.

## License

Celeniumd is licensed under the copyfree [ISC License](LICENSE). Celenium is developed from [Kaspa's Rust codebase](https://github.com/kaspanet/rusty-kaspa); the original Kaspa copyright and license are retained.
