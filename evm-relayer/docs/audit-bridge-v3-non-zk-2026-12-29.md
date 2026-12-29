# Audit Mekanisme Pengganti ZK — Bridge V3 (2-dari-2 EIP-712) + Payout L1

Tanggal: 29 Des 2026 (UTC) · Auditor: internal · Status: **selesai — temuan operasional ditambal 29 Des; sisa temuan tercatat**

## 1. Mekanisme yang ditemukan (pengganti ZK)

Jalur ZK ada di `contracts/zk/CeleniumBridgeV2.sol` — `depositWithProof(bytes,bytes)` + `ISP1Verifier`
(SP1 Groth16). `docs/fase-a-c-plan.md:25-26` menyatakan **belum deploy, belum ada SP1Verifier asli** →
ZK tidak pernah aktif di chain. Yang aktif di produksi adalah **CeleniumBridgeV3**
`0xbAd110112C97d6A3Fd577aB0F041CedFD5783483` (cutover 15 Des):

| Lapisan | Mekanisme | Kode |
|---|---|---|
| Kredit deposit | `deposit(l1Txid,to,amount,nonce,sig)` — `onlyRelayer` + tanda tangan EIP-712 `signer` (2-dari-2); replay guard `processedL1Tx[l1Txid]` | `contracts/bridge0824/CeleniumBridgeV3.sol:86-103` |
| Digest | `keccak256("\x19\x01" ‖ domain(chainid, address(this)) ‖ structHash(l1Txid,to,amount,nonce))` | `CeleniumBridgeV3.sol:129-138` |
| Exit | `requestExit(amount,l1Address)` payable; `totalLocked -= amount`; `exitNonce++`; event `ExitRequested` | `CeleniumBridgeV3.sol:107-120` |
| Payout L1 | manual: `sudo cel-spend exits <from_block> --submit` (stop service + flock + decrypt credstore) | `/usr/local/bin/cel-spend` |
| DA | relayer kirim Anchor payload ke L1 tiap N blok | `relayer.rs` anchor |

Kontrak tidak memverifikasi bukti L1 apa pun: keabsahan deposit = kepercayaan pada 2 kunci operator.
Ini **trusted bridge**, bukan trustless; "canonical/real-asset" hanya penamaan aset (CEN native, tanpa
wCEN), bukan jaminan suplai.

## 2. Snapshot on-chain (29 Des, blok 348.317)

- owner `0xE4FA…46a3` · relayer `0x84a7…3527` · signer `0x2Aaa046Ec8c36eed6c5F381Cb5F72C66913aC0d1` (3 alamat beda)
- `paused=false` · `accountingOk=true` · `totalLocked=0` · `fundedTotal=0,06 CEN` (6e16 wei)
- `maxPerDeposit=0,1 CEN` · `totalCap=1.000 CEN` · `exitNonce=1`
- saldo kontrak 0,06 CEN · saldo L2 relayer 0,0604 CEN (`60.403.834.928.056.449 wei`)
- event `ExitRequested` sepanjang riwayat: **1** (blok 97.936, 0,05 CEN)
- DB `/var/lib/celenium/relayer-prod.db`: `processed=6`, `paid_exits=[1,2]`, `pending=[]`

## 3. Temuan

| ID | Sev | Temuan | Bukti | Status |
|---|---|---|---|---|
| A-1 | HIGH (ops) | `cel-spend` men-`source` `/opt/celenium-l2/relayer-prod.env` yang sudah di-shred → semua perintah cel-spend gagal setelah service di-stop | `test -f` → hilang | **DITAMBAL 29 Des**: decrypt `systemd-creds` ke process substitution; diuji `cel-spend utxo` OK |
| A-2 | HIGH (ops) | `cel-spend` berakhir `exec "$BIN"` → trap `EXIT` tidak jalan → service relayer tetap mati setelah setiap spend (deposit berhenti) | `exec` mengganti shell; `systemctl is-active` = inactive pasca cel-spend | **DITAMBAL 29 Des**: jalankan sebagai child + `exit`; diuji → `active`, log "relayer jalan: …" |
| B-1 | MEDIUM | Concurrency state DB: `State::save` DELETE+INSERT semua tabel dari snapshot in-memory; `run` memuat state sekali saat start lalu save tiap tick; CLI `exits` memuat/menulis snapshot sendiri. Hanya wrapper `cel-spend` (stop service) yang mencegah lost-update; CLI langsung = `paid_exits`/`pending_exits` terhapus → risiko dobel-bayar; `processed` hilang → deposit replay → revert "replay" → `last_sink` macet | `relayer.rs:63-85,109-131,141-149`; `main.rs:278,326-334` | **DITAMBAL di kode 29 Des**: `lock_state()` (flock), loop `run` kunci + `State::load` ulang tiap putaran, CLI `exits` ikut kunci; 56 test lulus. Binary ter-deploy ke VPS 29 Des (sha256 `cd7605a3…`, backup `/root/celenium-evm-relayer.bak-20261229`), unit `active`. |
| B-2 | MEDIUM | Kunci tunggal: `RELAYER_EVM_KEY` = alamat L1 `cen69:qpgwpcm6…79w43` (deposit + payout) = relayer L2; `SIGNER_EVM_KEY` di credential & host yang sama → "2-dari-2" tidak terkompartemen; kompromi host = semua | `cel-spend utxo` → alamat = `BRIDGE_L1_ADDRESS`; `main.rs:258`; `relayer.rs:170-193` | BELUM (desain) |
| B-3 | MEDIUM (ops) | Saldo L1 0 UTXO → `anchor gagal: saldo L1 kosong untuk anchor` sejak 28 Des 20:58 UTC; payout exit juga mustahil sampai diisi | journal + `cel-spend utxo` (0 utxo) | **DITAMBAL 29 Des**: isi 0,5 CEN dari faucet (`5a9ac977…`), anchor blok 350.100 terkirim `10baaf1c…` |
| B-4 | MEDIUM (ops) | Payout exit 100% manual; tidak ada timer/loop → exit user tidak terbayar tanpa operator | `main.rs:278-334`; `list-timers` → tidak ada | BELUM |
| B-5 | MEDIUM | Suplai L2 tidak direkatkan ke lock L1: `l2/genesis-prod.json` premine 1,6 CEN (4 akun: 1,0 / 0,5 / 0,1 / 0) | `alloc` genesis | catatan klaim |
| B-6 | LOW | Drift state: `exitNonce=1` (1 event) tapi `paid_exits=[1,2]` | eth_getLogs semua rentang; DB | periksa |
| C-1 | LOW | `deposit` kirim ke `to` dengan 100k gas; receiver revert → deposit terkunci permanen (tak ada penerima alternatif/refund) | `CeleniumBridgeV3.sol:100-101` | — |
| C-2 | LOW | `requestExit`: `amount` wei dipotong `/1e10` ke pradha (debu <1 pradha hilang); amount <1 pradha di-skip | `main.rs:313` | **DITAMBAL**: peringatan sisa wei di CLI `exits` |
| C-3 | LOW | `paid_exits` ditandai setelah submit Ok tanpa tunggu konfirmasi L1; tx drop = tercatat paid padahal belum | `main.rs:326-334` | — |
| C-4 | LOW | `nonce` EIP-712 ditandatangani tapi tidak di-enforce kontrak (tak ada urutan); replay guard hanya `processedL1Tx` | `CeleniumBridgeV3.sol:92` | info |
| C-5 | LOW | `ecrecover` tanpa cek low-s (malleability) — sudah tercatat 15 Des; impak nihil karena replay per txid | `CeleniumBridgeV3.sol:140-151` | info |
| C-6 | LOW | relayer tidak memvalidasi `l2_chain_id` payload L1 → cross-chain replay bila kelak ada 2 L2 dengan bridge address sama | `l1.rs` entry | **DITAMBAL**: deposit dengan `l2_chain_id` salah diabaikan |
| C-7 | LOW | `exits` scan `from_block=0` satu panggilan `eth_getLogs`; RPC publik membatasi 100k blok (terbukti error) — aman hanya karena prod pakai RPC lokal | `main.rs` exits | info |
| D-1 | INFO | `0x22aa…99A9` (bridge lama) masih `paused=false`, saldo 0,05 CEN, `totalLocked=0`, owner/relayer sama | `cast call` | **DONE 29 Des**: `setPaused(true)` tx `0xaf9e0457…`, `paused()=true` |

## 4. Yang diverifikasi benar (29 Des)

- `forge test` `contracts/bridge0824`: **15 passed, 0 failed** (termasuk 2-dari-2, replay txid, timelock rotasi, interop digest).
- Kontrak: CEI + `nonReentrant` di deposit; `requestExit` tidak ikut pause (dana user tak bisa dibekukan admin); rotasi relayer/signer 2 tahap, timelock 2 hari; domain EIP-712 memuat `chainid` + `address(this)`.
- `accountingOk()` true dengan invariant `balance + totalLocked == poolSeed + fundedTotal`.
- DB `synchronous=FULL`, WAL (`relayer.rs:141-149`).
- Setelah tambalan cel-spend: `sudo cel-spend utxo` → jalan, service kembali `active`, log `relayer jalan: L1 ws://127.0.0.1:27110 | L2 chain 13371 | sink b41f28df…`.
- `cargo test -p celenium-evm-relayer` pasca-tambalan B-1/C-2/C-6: **56 passed, 0 failed** (24 + 32).

## 5. Rekomendasi prioritas

1. ~~Tambal B-1~~ (DONE di kode 29 Des: lock + reload; deploy menyusul).
2. Pisahkan kunci: kunci L1 vault/payout beda dari `RELAYER_EVM_KEY`; signer EIP-712 di host/credential terpisah.
3. ~~Isi saldo L1 dompet relayer (`cen69:qpgwpcm6…`)~~ (DONE 29 Des: 0,5 CEN; anchor blok 350.100).
4. Pemicu payout (timer/alarm) supaya `ExitRequested` tak menunggu tangan operator.
5. ~~Pause `0x22aa…99A9`~~ (DONE 29 Des); putuskan nasib 0,05 CEN.
6. ~~Perbaiki penanganan revert "replay"~~ (DONE di kode 29 Des: cek `processedL1Tx` on-chain).

## 6. Tambahan pasca-audit (29 Des)

- Replay tolerance: bila tx deposit revert, relayer mengecek `processedL1Tx(l1Txid)` on-chain; bila
  sudah true, deposit ditandai selesai (kursor maju).
- Unit legacy `celenium-l2-relayer` (chain 13370) dihentikan; unit prod aktif.
- Saldo L1 relayer: 0,5 CEN dari faucet `cen69:qqh6qz…g90e6` (tx `5a9ac977…`, fee 9.128 pradha).
- Anchor pulih: blok 350.100 terkirim `10baaf1c…`.


## Addendum 29 Des 2026 (sore)

- **C-3 DITAMBAL:** `cel-spend exits` tidak lagi menandai `paid` saat submit Ok; entri tetap `pending`, lalu `reconcile_pending_exits` (loop `run` + CLI `exits`) memindahkan ke `paid` setelah tx payout terlihat di UTXO set L1.
- **C-7 DITAMBAL:** `evm.rs::logs` memecah `eth_getLogs` per 90.000 blok (RPC menolak >100.000; `exits 0` dari blok 0 sebelumnya panic).
- **X-1 DITAMBAL:** `State::load` fail-closed; error DB tidak lagi fallback ke `State::default()` (yang menghapus state saat save).
- **X-2 DITAMBAL:** `network_from_env()` default Mainnet; testnet/simnet/devnet eksplisit via `L1_NETWORK`.
- **X-5 DITAMBAL:** trap `cel-spend` retry `systemctl start` + peringatan bila gagal.
- **B-4 DITAMBAL:** `cel-auto-exit` + timer 5 menit (dry-run → `cel-spend exits 0 --submit` bila ada exit siap bayar).
- **Belum:** C-1/C-4/C-5 (deploy V4), B-2, B-5, X-3 (fallback scan hanya `depth` blok), X-9 (reorg/rollback cursor), Fase A/C.
- Bukti: 58 test lulus (25+33), binary VPS sha `96e6fa6f…`, unit `active`, timer `active`, `docs/audit-external-panel-2026-12-29.md`.
