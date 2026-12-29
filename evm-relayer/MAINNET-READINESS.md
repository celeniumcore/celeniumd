# Kesiap-mainnet L2 CEN — status nyata (29 Des 2026)

Dokumen ini mencatat apa yang **sudah terbukti dengan bukti**, apa yang **belum**, dan gerbang
yang harus hijau sebelum CEN L2 dipakai orang lain. Tidak ada klaim tanpa perintah/output.

## Identitas rantai (diverifikasi on-chain 29 Des 2026)

| Item | Nilai |
|---|---|
| Chain ID | 13371 (`0x343b`) — RPC `https://celenium.web.id/rpc` |
| Block (29 Des) | 345.606 |
| Bridge aktif | CeleniumBridgeV3 `0xbAd110112C97d6A3Fd577aB0F041CedFD5783483` (cutover 15 Des 2026) |
| Owner | `0xE4FA7CB8D41c1Df97dde76CC7eB5aaA7A54046a3` (kunci offline `~/.celenium-keys/l2-owner.key`) |
| Relayer | `0x84a7bDff7aC5591C3Bfd6bfA8ebd19cd4f9F3527` |
| Signer (EIP-712) | `0x2AAa046EC8c36eEd6c5f381CB5F72C66913AC0d1` — deposit 2-dari-2 |
| paused / accountingOk | `false` / `true` |
| totalLocked / fundedTotal | 0 / 0,06 CEN (6e16 wei) |
| maxPerDeposit / totalCap | 0,1 CEN / 1.000 CEN |
| exitNonce | 1 |

> Verdict (`docs/trust-root.md`): EVM L2 = **public testnet yang sehat, belum mainnet**.

## Sudah terbukti

| Jalur | Bukti |
|---|---|
| Deposit L1→L2 2-dari-2 | relayer + signer EIP-712; loop E2E penuh di V3 (15 Des 2026) |
| Exit L2→L1 | `requestExit` → payout L1 ke penerima; idempotensi `paid_exits` |
| Anchor DA L2→L1 | payload `Anchor` + `last_anchor`; `ANCHOR_EVERY=100` |
| Covenant pool L1 | P2SH `c29e3c49` live; menolak spend nakal |
| Failover sequencer (g4a) | 28 Des: stop sequencer VPS → 45 dtk → WSL ambil alih |
| Explorer (g4c) | `https://celenium.web.id/explorer` (14 Des) |
| readiness.html (g5) | `https://celenium.web.id/readiness.html` (15 Des) |
| Preflight | `scripts/preflight-mainnet.sh` hijau untuk genesis prod |

## Gerbang tersisa (29 Des 2026)

| Gerbang | Status | Catatan |
|---|---|---|
| Fase A — verifikasi bukti L1 di kontrak | BELUM | Verifikasi PoW kHeavyHash di Solidity tidak praktis (rank matriks f64 + DAA DAG) → jalur bukti SP1 (`depositWithProof`, test lokal 7/7, belum deploy). Lihat `docs/fase-a-c-plan.md`. |
| Fase C — payout L2→L1 hanya untuk exit di state root L2 yang di-anchor | BELUM | — |
| Fase B — pemisahan peran kunci | SELESAI | V3 2-dari-2; owner/relayer/signer = 3 alamat berbeda |
| Bukti Groth16 SP1 | BELUM | 29 Des: prove crash di WSL (5,9 GB RAM + 31 GB swap → proses mati, log 0 B, WSL reboot). Butuh mesin ≥16–32 GB RAM. |
| Audit pihak ketiga | BELUM | eksternal (aktor: owner); fuzz/invariant internal bukan pengganti |
| Kunci relayer tidak di disk polos | SEBAGIAN | 29 Des: systemd credential terenkripsi (`/etc/credstore.encrypted/relayer-prod.env.cred` + `LoadCredentialEncrypted`), plaintext di-`shred`. Bukan KMS/HSM. |
| Sequencer/finality publik | SEBAGIAN | failover kedua ada (g4a); model multi-sequencer + finality belum disepakati |
| Anchor DA hidup | GANGGUAN | sejak 28 Des 20:58 UTC log: "anchor gagal: saldo L1 kosong untuk anchor" (retry 1 jam) |
| Keputusan dana kontrak lama (g2a) | SELESAI | Opsi A (29 Des) — `docs/stranded-funds-decision.md` |

Catatan operasional 29 Des: unit legacy `celenium-l2-relayer.service` (config chain 13370) yang
crash-loop dihentikan; unit prod `celenium-l2-relayer-prod.service` tetap aktif.

## Perintah operasional

```bash
# gerbang lokal
cd evm-relayer && ./scripts/preflight-mainnet.sh

# gerbang + on-chain
EVM_RPC=http://127.0.0.1:8546 RELAYER_STATE=/tmp/relayer-simnet.json ./scripts/preflight-mainnet.sh

# verifikasi anchor on-chain
celenium-evm-relayer anchors            # dari last_sink tersimpan
celenium-evm-relayer anchors <blockhash> # dari titik tertentu

# relayer + anchoring
ANCHOR_EVERY=100 ANCHOR_CONFIRMATIONS=12 celenium-evm-relayer run
```

## Catatan jujur

- Konsensus L2 masih sequencer tunggal + failover manual; mainnet publik butuh model sequencer +
  finality yang disepakati.
- Fase A–C belum ada; tanpa itu bridge = trust root relayer/owner.
- Status di atas diverifikasi lewat `eth_call`/`eth_getCode` ke RPC publik dan log systemd VPS,
  29 Des 2026.
