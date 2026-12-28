# Kesiap-mainnet L2 CEN — status nyata

Dokumen ini mencatat apa yang **sudah terbukti dengan bukti**, apa yang **belum**, dan gerbang
yang harus hijau sebelum CEN L2 dipakai orang lain. Tidak ada klaim tanpa perintah/output.

## Sudah terbukti (bukti ada di sesi)

| Jalur | Bukti |
|---|---|
| Deposit L1→L2 | tx L1 `de20f373…` → L2 tx `0x9388eac5…`, `totalLocked` 2.000.000 |
| Exit L2→L1 | `requestExit(1e6)` → payout L1 `02aeb14c…` |
| Exit ke dompet baru | `requestExit(5e5)` → payout `ad47b51f…` → penerima **0 → 1 UTXO / 500.000 pradha** |
| Idempotensi payout | run kedua: `exit 1: sudah dibayar, dilewati`, state `paid_exits [1,2]` |
| Anchor DA | payload `Anchor` blok 2581 ditemukan di L1 (tx `2ad76467…`), verifikasi `anchors` |
| Anchor terjadwal | `ANCHOR_EVERY=100` → `anchor blok 3593 terkirim` + `last_anchor 3593` |
| Kontrak | `accountingOk()` true, runtime 4128 byte, `nonReentrant`, relayer 2-tahap |
| Tes | Rust 16/16, Foundry 7/7 (fuzz 500, invariant 64×40) |
| Preflight | `scripts/preflight-mainnet.sh` hijau untuk `genesis.prod.json` |

## Gerbang sebelum mainnet (semua wajib)

1. **Genesis prod di node L2** — VPS masih genesis lama dengan owner/relayer akun anvil publik
   (`0xf39Fd6e5…`, `0x70997970…`) dan runtime 3274 byte. Ini **celah drain**, bukan kosmetik.
   Perbaikan: `scripts/deploy-l2-vps.sh <host> <port> --yes` (backup datadir dulu).
2. **Preflight on-chain hijau di VPS** — `owner`/`relayer` bukan akun anvil, `accountingOk` true.
3. **Kunci relayer tidak di disk polos** — minimal file 0600 di luar repo; target: KMS/HSM.
4. **RPC publik** — pasang `scripts/nginx-celenium-rpc.conf` (rate limit 20 r/s, tolak
   `admin_/debug_/txpool_inspect`). Jangan buka `/rpc` sebelum gerbang 1–2 hijau.
5. **ANCHOR_EVERY diset** di unit relayer (mis. 600 blok) supaya DA tidak mati diam.
6. **Chain id 13370** masuk Chainlist + dokumentasi publik.
7. **Audit pihak ketiga** — fuzz/invariant internal bukan pengganti audit eksternal.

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


## Status VPS — SUDAH redeploy (2026-12-11 04:2x)

- **Genesis prod terpasang:** sha `b0757ed274f76c0f`, chainId 13370, datadir lama dihapus
  (backup `/opt/celenium-l2/backup/20261211-040339/`).
- **owner** `0xE4FA7CB8D41c1Df97dde76CC7eB5aaA7A54046a3` — kunci offline di
  `~/.celenium-keys/l2-owner.key` (0600), tidak ada di VPS.
- **relayer** `0x84a7bDff7aC5591C3Bfd6bfA8ebd19cd4f9F3527` — kunci `/opt/celenium-l2/relayer.key` (0600);
  kunci anvil lama dipindah ke `backup/.../deployer.anvil.key.bak` (0400).
- **On-chain:** `accountingOk() = true`, bridge 4128 byte, MC3 3442 byte, pool 1 CEN,
  gas relayer L2 0.05 CEN. Blok berjalan (0x411 saat verifikasi).
- **RPC publik:** `https://celenium.web.id/rpc` → `eth_chainId` 0x343a, `accountingOk` 1,
  `admin_*` 403, `limit_req` 20 r/s (terbukti mengembalikan 503 saat burst).
- **Unit relayer:** `celenium-l2-relayer.service` **active**, alamat L1-nya
  `cen69:qpgwpcm6rkzt…` sudah menerima CEN (vault), jadi biaya tx L1 untuk payout dan anchor
  tersedia.

## Biaya (diukur, bukan perkiraan)

| Jalur | Siapa yang bayar | Tarif | Contoh |
|---|---|---|---|
| Deposit L1 → vault | pengguna, di L1 | 0,2 pradha/gram, lantai **408 pradha** | deposit 5.000.000 pradha → fee 408 (0,008 %) |
| Kredit `deposit()` di L2 | relayer | gas L2 × (base fee + tip) | 300.000 gas × 1,000,007 wei ≈ **13 pradha** |
| Anchor DA tiap 600 blok | relayer | gas L2 + 408 pradha di L1 | ≈ 13 pradha (L2) + 408 (L1) |
| `requestExit` | pengguna, di L2 | gas L2 | ±100.000 gas × harga yang dipilih pengguna |
| Payout exit ke L1 | relayer | 408 pradha (lantai) | fee L1 per payout |

Catatan: sebelum `EVM_TIP` diturunkan ke 1.000.000 wei, satu tx L2 menelan ±13.000 pradha
(tip 1 gwei). Setelah diturunkan, ±13 pradha — 1000× lebih murah.

## Status VPS — redeploy genesis `7469f14337b5a11b` + uji end-to-end

- `celenium-l2-relayer.service` **active**; deposit L1 **terbukti ter-kredit** di L2:
  `3ee945ca…` (5.000.000) dan `7e90fb55…` (6.000.000) → `totalLocked = 11.000.000`,
  `accountingOk() = true`.
- Anchor L2 → L1 **terbukti**: blok 1210, tx `865097ce…`, `last_anchor = 1210`.
- Gas L2 relayer: 0,5 CEN dialokasikan di genesis; saldo setelah 3 tx: 0,4988 CEN
  (terpakai 114.562 pradha dengan tip lama).
- `build-tx --plain` **terverifikasi**: payload `""`, fee 408 pradha — transfer biasa tidak
  lagi menciptakan klaim deposit.
- `EVM_TIP=1000000` di `/opt/celenium-l2/relayer.env`.

## State & backoff (poin 1–2 roadmap)

- **State relayer = SQLite WAL.** `RELAYER_STATE=/opt/celenium-l2/relayer.db`,
  `journal_mode=wal`, `synchronous=FULL`, tabel `meta`/`processed`/`paid_exits`/`pending_exits`.
  Migrasi otomatis dari JSON lama (`RELAYER_STATE_JSON`) — terbukti di VPS:
  `migrasi state dari /opt/celenium-l2/relayer-state.json`, sink tidak berubah,
  `last_anchor = 16390`, `journal_mode = wal`.
- **Backoff anchor eksponensial:** 60 → 120 → 240 … maksimum 1 jam, reset ke 60 setelah sukses.
- **Tes relayer:** 18/18 lulus (termasuk roundtrip SQLite).
- **`zk-prover/zk-core`:** logika validasi deposit (payload CELVM → public values) 5/5 tes lulus;
  toolchain SP1 sudah terpasang, bukti Groth16 belum pernah digenerate.

## ZK (Fase 2–3) — status nyata

- **Toolchain SP1 terpasang**: `cargo-prove sp1 (d83ed91, 2026-10-23)`, rust toolchain succinct.
- **`zk-prover/zk-core`**: logika validasi + `PublicValues::encode` (108 byte), 5/5 tes lulus.
- **`zk-prover/guest-l1-deposit`**: source guest zkVM (sp1-zkvm 6.0.1) ada; build zkVM dijalankan
  di latar, ELF belum dikonfirmasi.
- **`contracts/zk/CeleniumBridgeV2.sol`**: `depositWithProof` (tanpa relayer) + `ISP1Verifier`
  + `MockSP1Verifier`; `forge test` **7/7 lulus** (valid, bukti palsu, replay, konfirmasi,
  chainId, panjang, cap). Belum di-deploy.
- **Belum ada bukti Groth16 SP1 yang digenerate**, belum ada `SP1Verifier` asli, covenant vault L1
  belum diuji end-to-end.

## Catatan jujur

- **CEN belum native di level protokol** — Reth masih memakai semantik ETH sebagai gas; yang
  sudah terbukti adalah model *canonical bridge*: saldo asli CEN dipakai untuk gas, tanpa token
  terbungkus.
- **`workdir` VPS tidak disentuh sesi ini.** Butuh izin eksplisit untuk wipe datadir L2.
- Konsensus L2 masih `--dev` (satu sequencer). Mainnet publik butuh model sequencer + finality
  yang disepakati, bukan hanya genesis prod.
