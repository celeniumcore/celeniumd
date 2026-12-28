# Struktur EVM L2 CEN — apa adanya, untuk audit

Ditulis untuk dibantah. Setiap klaim di sini punya perintah pembuktian; kalau tidak ada
perintahnya, berarti itu belum terbukti dan saya sebut begitu.

---

## 1. Topologi nyata

```
        L1 CEN (BlockDAG)                         L2 (EVM)
   ┌──────────────────────────┐            ┌──────────────────────────┐
   │ celeniumd (mainnet)      │            │ reth --dev (chain 13370) │
   │  P2P 26111 / wRPC 27110  │            │  HTTP 127.0.0.1:8545     │
   │  UTXO set, DAG           │            │  41x blok (saat audit)   │
   └─────────┬────────────────┘            └───────────┬──────────────┘
             │ ws                                  JSON-RPC
             │                                          │
             ▼                                          ▼
   ┌──────────────────────────────────────────────────────────────┐
   │ celenium-evm-relayer (Rust, 1 proses, 1 kunci)              │
   │  scan L1 → deposit payload → deposit() di L2                 │
   │  baca log ExitRequested → kirim UTXO L1 ke alamat tujuan     │
   │  anchor: tulis (chainId, blok, hash, stateRoot) ke L1        │
   └─────────┬────────────────────────────────────────────────────┘
             │ UTXO L1 (vault = alamat relayer sendiri)
             ▼
   ┌──────────────────────────────────────────────────────────────┐
   │ nginx celenium.web.id                                        │
   │  /rpc → 127.0.0.1:8545 (limit 20r/s, admin_ 403)             │
   └──────────────────────────────────────────────────────────────┘
```

Tidak ada komponen lain. Tidak ada sequencer terpisah, tidak ada prover, tidak ada
bridge validator, tidak ada token wCEN.

---

## 2. Komponen & ukuran sebenarnya

| Komponen | Berkas | Baris | Isi |
|---|---|---|---|
| Relayer | `src/relayer.rs` | 223 | loop tick, gate konfirmasi, anchor |
| Klien L2 | `src/evm.rs` | 549 | NonceManager, RBF, log, gas |
| Klien L1 | `src/l1.rs` | 316 | UTXO select, fee, scan, scan_anchors, build tx |
| Payload | `src/payload.rs` | 197 | encode/decode deposit, exit receipt, anchor |
| CLI | `src/main.rs` | 328 | `run`, `scan`, `exits`, `anchors`, `build-tx`, `balance`, `keygen` |
| Kontrak | `contracts/CeleniumBridge.sol` | 167 | pool, deposit, exit, relayer 2-tahap, pause |
| Multicall3 | `contracts/Multicall3.sol` | 86 | alamat kanonik `0xcA11…CA11` |
| Create2 | `contracts/Create2Factory.sol` | 26 | deterministic deploy |
| Test kontrak | `contracts/test/*.sol` | 210 | 7 test + fuzz 500 + invariant 64×40 |
| Genesis | `contracts/genesis_gen.py` | 91 | alloc pool, MC3, gas relayer |
| Preflight | `scripts/preflight-mainnet.sh` | 101 | 6 gerbang mainnet |
| Deploy | `scripts/deploy-l2-vps.sh` | 44 | backup + ganti genesis + wipe |

Total ±2.344 baris. Ini kecil — cukup kecil untuk dibaca penuh dalam satu duduk, dan itu
disengaja.

---

## 3. Alur deposit (L1 → L2)

1. Pengguna mengirim CEN di L1 ke **alamat vault** = alamat UTXO relayer
   (`cen69:qpgwpcm6rkzt…`). Output-0 **wajib** membayar skrip vault; kalau tidak, relayer
   menolaknya (`entry_from_tx(tx, bridge_script)`).
2. Pengirim menempelkan **payload** `CELVM | ver=1 | kind=1 | chainId(8 LE) | amount(8 LE) |
   l2recipient(32)` — 58 byte.
3. Relayer memindai rantai virtual L1 dari `last_sink`, hanya tx dengan `depth ≥ 6`.
4. Untuk setiap deposit sah: `deposit(l1Txid, to, amount, nonce)` di L2, dengan
   `processedL1Tx[l1Txid] = true` **sebelum** transfer (anti-replay).
5. `last_sink` disimpan di `RELAYER_STATE`.

Kelemahan nyata: pengguna harus membentuk payload sendiri. Belum ada UI/wallet yang
melakukannya otomatis. Itu bukan bug kontrak, tapi itu berarti alur ini **belum bisa dipakai
orang awam**.

## 4. Alur exit (L2 → L1)

1. Pengguna memanggil `requestExit(amount, l1Address)` dan **mengirim `msg.value = amount`**
   (kontrak memindahkan nilai L2 ke pool; `totalLocked += amount`).
2. Event `ExitRequested(from, amount, l1Address, blockNumber)` masuk log L2.
3. Relayer menunggu `L2_CONFIRMATIONS=12`, lalu membangun UTXO L1 ke alamat tujuan.
4. `paid_exits[id]` ditandai **sebelum** submit (fail-closed: kalau proses mati di tengah,
   exit dianggap sudah dibayar — pilih aman daripada dobel bayar).
5. Bukti: penerima baru 0 → 1 UTXO / 500.000 pradha; run kedua melewati exit yang sama.

Kelemahan nyata: exit **tidak** membuktikan apa pun ke L1. Tidak ada fraud proof, tidak ada
challenge period. Relayer adalah otoritas tunggal yang memutuskan exit dibayar. Kalau kunci
relayer hilang, dana vault hilang.

## 5. Anchor / DA

Setiap `ANCHOR_EVERY` blok L2, relayer menulis tx L1 berisi
`CELVM | ver=1 | kind=3 | chainId(8) | number(8) | blockHash(32) | stateRoot(32)` = 87 byte.

Verifikasi: `celenium-evm-relayer anchors [from]` memindai rantai virtual L1, men-decode
payload, dan mencetak chainId/blok/hash/root. Sudah terbukti: blok 2581, hash `0x8d0c7a05…`.

Kelemahan nyata: anchor adalah **catatan**, bukan jaminan. Tidak ada yang memaksa L2 mengikuti
stateRoot, dan tidak ada yang menghukum kalau tidak cocok. DA di sini = "bukti pernah ada",
bukan "ketersediaan data yang bisa dipulihkan".

---

## 6. Model kepercayaan (bagian paling penting)

| Aset | Siapa yang bisa memindahkan | Kenyataan |
|---|---|---|
| Vault L1 (semua CEN yang di-deposit) | kunci relayer `0x84a7bDff…` (file `/opt/celenium-l2/relayer.key`, 0600) | **satu kunci, tanpa multisig, tanpa HSM** |
| Pool L2 | kontrak `CeleniumBridge`, hanya lewat `requestExit` | kode publik, 4128 byte, `nonReentrant` |
| Upgrade kontrak | tidak ada (bukan proxy) | jujur: tidak bisa di-upgrade, tapi juga tidak bisa diperbaiki |
| Sequencer L2 | reth `--dev` | **satu node**. Mati = L2 mati. Tidak ada konsensus |
| Owner kontrak | `0xE4FA7CB8…`, kunci offline di WSL | bisa pause, ganti relayer (2 hari delay) |

Kesimpulan jujur: ini **bukan** rollup, bukan sidechain dengan konsensus, dan bukan bridge
trust-minimized. Ini **custodial bridge dengan kontrak publik** — lebih baik daripada
"percaya saja", jauh dari L2 yang bisa dipakai uang orang lain.

---

## 7. Permukaan serangan (dan status)

| Vektor | Mitigasi | Status |
|---|---|---|
| Replay deposit | `processedL1Tx[l1Txid]` sebelum transfer | ada, teruji |
| Deposit palsu (output bukan ke vault) | `entry_from_tx` cek output-0 | ada, teruji (`BRIDGE_L1_ADDRESS` ngawur → ditolak) |
| Exit dobel | `paid_exits` + `exited` mapping | teruji (run kedua dilewati) |
| Exit prematur | `L2_CONFIRMATIONS=12` | ada; **belum** diuji dengan hitung blok |
| Reentrancy payout | `nonReentrant` + `call{gas:100_000}` | ada, teruji forge |
| Nonce macet | `NonceManager` + RBF fee bump | ada, 16 test Rust |
| Owner jahat / kunci bocor | 2 langkah ownership, `proposeRelayer` + 2 hari | ada, tapi tetap single EOA |
| RPC publik disalahgunakan | nginx `limit_req 20r/s`, `admin_` 403 | aktif, terbukti 503 & 403 |
| Genesis dev bocor ke mainnet | preflight menolak alamat anvil/premine >1 CEN | ada, terbukti |
| Relayer tanpa gas L2 | genesis `RELAYER_GAS` 0.05 CEN | ada |
| Anchor gagal diam-diam | eror dicetak tiap tick, tidak menghentikan deposit | ada (tapi berisik, lihat §9) |

---

## 8. Cara mengaudit (perintah nyata)

```bash
# 1. baca kontrak + test
cd ~/celenium-build/evm-relayer
sed -n '1,167p' contracts/CeleniumBridge.sol
cd contracts && forge test -vv

# 2. tes relayer
cd .. && cargo test

# 3. gerbang mainnet
./scripts/preflight-mainnet.sh

# 4. cek on-chain di L2 (via RPC publik)
cast call 0x9fE46736679d2D9a65F0992F2272dE9f3c7fa6e0 "accountingOk()(bool)" \
  --rpc-url https://celenium.web.id/rpc
cast call 0x9fE46736679d2D9a65F0992F2272dE9f3c7fa6e0 "owner()(address)" \
  --rpc-url https://celenium.web.id/rpc

# 5. bukti anchor ada di L1
L1_NETWORK=mainnet celenium-evm-relayer anchors

# 6. lihat state relayer
cat /opt/celenium-l2/relayer-state.json   # paid_exits, last_sink, last_anchor
```

Tiga hal yang **paling perlu** dibantah auditor:
1. Apakah `deposit()` bisa mencetak saldo tanpa CEN nyata masuk vault?
2. Apakah `requestExit` bisa dibayar dua kali lewat jalur mana pun (termasuk restart relayer)?
3. Apakah `poolSeed` bisa membuat `accountingOk()` benar padahal saldo L1 vault kurang?

Jawaban saya untuk (3): **bisa** — `poolSeed` adalah seed genesis, bukan bukti lock. Itu
sebabnya dokumen ini menyebut pool 1 CEN sebagai treasury, bukan jaminan.

---

## 9. Masalah yang ditemukan saat uji mainnet (dan statusnya)

1. **Gas L2 deposit() kurang.** `gas_limit` 120.000 habis (receipt: `status 0`, `gasUsed 120000`),
   deposit pertama mainnet gagal. → dinaikkan ke 300.000; deposit 3ee945ca… ter-kredit
   (`totalLocked` 0 → 5.000.000, `accountingOk() = true`).
2. **Anchor dust.** Output 1 pradha → `storage mass 1000000000017 > 500000`. → `build_self_tx`
   satu output tanpa change; anchor blok 1210 terkirim di mainnet (`865097ce…`).
3. **Backfill hilang.** State kosong dulu mulai dari sink, jadi deposit yang sudah masuk vault
   tidak pernah dikreditkan. → mulai dari pruning point (atau `L1_START`).
4. **Change receh.** Change < 1.000 pradha dijadikan output → storage mass melewati batas
   (`500031 > 500000`). → change < `MIN_CHANGE` dijadikan fee.
5. **Batas nominal deposit nyata.** Karena storage mass dihitung dari nilai output, deposit di
   bawah ±0,021 CEN ditolak node. Builder sekarang menolak lebih awal dengan pesan jelas.
6. **`build-tx` selalu menempelkan payload deposit.** Transfer biasa (mis. isi kas relayer)
   otomatis menjadi klaim deposit L2. **Belum diperbaiki** — butuh flag `--plain`.
7. **`paid_exits` fail-closed.** Sudah diperbaiki: `pending_exits` ditulis sebelum submit,
   dipromosikan sesudah node menerima, tidak diulang otomatis, dan dicetak saat startup.
8. **Anchor retry tiap tick.** Sudah diberi backoff 60 detik saat gagal.
9. **Vault = alamat relayer.** Satu kunci memegang seluruh dana. Belum berubah; butuh
   pemisahan (vault multisig / covenant) sebelum dana orang lain masuk.
10. **CEN bukan native level protokol** — Reth memakai semantik ETH untuk gas; yang dibangun
    adalah saldo CEN asli sebagai gas, tanpa token terbungkus.
11. **Chain 13370 belum terdaftar** di Chainlist.

---

## 10. Status operasional (terakhir diverifikasi)

- Genesis prod `7469f14337b5a11b`, chain 13370, datadir L2 dihapus & dibuat ulang.
- `owner()` `0xE4FA7CB8…` (0,1 CEN L2), `relayer()` `0x84a7bDff…` (0,5 CEN L2),
  base fee blok awal 138.666 wei.
- **Deposit mainnet terbukti:** tx L1 `3ee945ca…` (5.000.000 pradha) → L2
  `totalLocked = 5.000.000`, `processed` berisi txid itu, `accountingOk() = true`.
- **Anchor mainnet terbukti:** blok L2 1210 → tx L1 `865097ce…`, `last_anchor = 1210`.
- Vault L1 berisi 6.000.000 pradha dari tx `7e90fb55…` (deposit uji berikutnya).
- RPC publik `https://celenium.web.id/rpc` hidup: `eth_chainId` 0x343a, `admin_*` 403.
- Sisa gerbang mainnet: kunci vault tunggal, tanpa KMS, tanpa audit pihak ketiga,
  sequencer tunggal (`--dev`), pool L2 masih seed genesis bukan hasil lock penuh.
