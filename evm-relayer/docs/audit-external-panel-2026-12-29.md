# Audit Eksternal (Panel AI) — Bridge V3 + Relayer L2 CEN

Tanggal: 29 Des 2026 · Peran: auditor eksternal · Status: **selesai; temuan terbukti ditambal di kode 29 Des**

## 1. Lingkup & metode

- **Paket audit** (≈80 KB, tanpa kunci/rahasia): `contracts/bridge0824/CeleniumBridgeV3.sol`,
  `src/relayer.rs`, `src/payload.rs`, `src/l1.rs`, `scripts/cel-spend`, fakta deployment on-chain
  (chain 13371, V3 `0xbAd110…3483`, saldo/kap, 1 event `ExitRequested`), dan dokumen audit internal
  `docs/audit-bridge-v3-non-zk-2026-12-29.md`.
- **Panel 7 model** lewat API OpenAI-compatible ciprouter.com, satu prompt identik:
  - laporan penuh terstruktur: `gpt-6-luna`, `solar-mini-4-5`;
  - trace analisis (output reasoning terpotong batas token, dipakai pembanding): `glm-5-3-flash`,
    `qwen-3.8-27b`, `deepseek-v4-flash-0731`, `nemotron-3.5-super`, `sensenova-6.9-flash`.
- Output mentah (tidak diedit): `~/celenium-build/external-audit/audit-*.md`.
- **Aturan adjudikasi:** setiap klaim diverifikasi manual ke kode + state on-chain sebelum
  diterima. Klaim panel yang salah ditolak eksplisit (lihat X-D1, X-D2).

## 2. Temuan panel — adjudikasi

| ID | Sev | Sumber | Temuan | Verifikasi | Status |
|---|---|---|---|---|---|
| X-1 | HIGH | GPT F-3, Solar F-3 | `State::load` menelan error SQLite → `State::default()` lalu di-save → `processed`/`paid_exits`/`pending_exits` terhapus (dobel bayar / deposit macet) | `relayer.rs:63-85` memang `Err → eprintln → default` | **DITAMBAL**: `State::load` → `Result`; loop & CLI berhenti/retry tanpa menimpa DB; test `state_load_db_korup_gagal_tidak_reset` |
| X-2 | MEDIUM | GPT F-4 | `network_from_env()` default Testnet padahal RPC L1 mainnet; `L1_NETWORK` kosong/salah ketik → alamat turunan salah tanpa error | `l1.rs:428-436` | **DITAMBAL**: default `Mainnet`; `testnet`/`simnet`/`devnet` harus eksplisit |
| X-3 | HIGH | GPT F-1 | Fallback `scan_recent` (cursor kosong/pruned) hanya memindai `depth` blok lalu memajukan `last_sink` → deposit lebih lama tidak pernah dikredit | `relayer.rs:352-363` | **BELUM** — butuh rescan dari pruning point + recovery watermark; mitigasi sementara: backup DB berkala, jangan hapus state |
| X-4 | MEDIUM | GPT F-2 | `anchor_tick` tidak memegang `l1-spend.lock` → UTXO bisa bentrok dengan `cel-spend` | `cel-spend` menghentikan unit relayer lebih dulu (anchor tidak bisa jalan bersamaan); auto-exit juga lewat `cel-spend` | **DIMITIGASI** (prosedur); lock bersama diusulkan untuk V4 |
| X-5 | LOW | GPT F-5 | Trap `cel-spend` menelan kegagalan `systemctl start` → relayer mati tanpa sinyal | `scripts/cel-spend` | **DITAMBAL**: retry sekali + `PERINGATAN` ke stderr |
| X-6 | LOW | Solar F-8 (=C-3) | `paid_exits` ditandai setelah submit Ok tanpa konfirmasi L1 | `main.rs:326-341` | **DITAMBAL**: submit hanya menyisakan `pending`; `reconcile_pending_exits` memindah ke `paid` setelah tx payout terlihat di UTXO set L1 (dipanggil loop `run` + CLI `exits`) |
| X-7 | MEDIUM | Solar F-9 (=B-4) | Payout exit 100% manual | tidak ada timer | **DITAMBAL**: `scripts/cel-auto-exit` + `systemd/celenium-l2-auto-exit.{service,timer}` tiap 5 menit (dry-run dulu; hanya memanggil `cel-spend` bila ada exit siap bayar) |
| X-8 | LOW | Solar F-12 | `state.processed` dipangkas (`drain(..5000)` saat >10.000) → replay guard lama hilang | `relayer.rs` | **DIMITIGASI**: replay revert dicek on-chain `processedL1Tx(l1Txid)` (tambalan 29 Des) |
| X-9 | HIGH | Solar F-4 | `last_sink` maju monoton; blok yang kemudian orphan tidak pernah di-rescan | desain `tick`/`added_since` | **BELUM** — butuh rollback ke common ancestor / `min_conf` depth; saat ini `L1_CONFIRM_DEPTH` adalah satu-satunya perisai |
| X-10 | LOW | Solar F-3 | Instans relayer kedua / restart tumpang tindih bisa menulis state bersamaan | `flock` hanya menyerialisasi, tidak menolak instan kedua | **SEBAGIAN**: `flock` + reload per tick sudah ada; singleton check diusulkan |
| X-D1 | — | Solar F-1 (klaim Critical) | "`totalLocked` tidak pernah turun / `accountingOk` rusak setelah exit" | **SALAH BACA**: `deposit` mengirim `amount` keluar (`to.call{value: amount}`) sambil `totalLocked += amount`, dan `requestExit` menambah `msg.value` sambil `totalLocked -= amount` → `balance + totalLocked` tetap; `accountingOk()=true` on-chain | **DITOLAK** (false positive) |
| X-D2 | — | Solar F-5 | "deposit hanya memeriksa output-0, nilai total tidak dicek" | `entry_from_tx` (`l1.rs:412-427`) mensyaratkan output-0 = `amount` DAN skripnya = skrip bridge; output lain = kembalian pengirim | **DITOLAK** (bukan temuan) |

Konfirmasi ulang temuan internal yang masih terbuka: **C-1** (gas 100k ke `to` → deposit bisa
terkunci; ditambah X-3), **C-4** (`nonce` tidak di-enforce), **C-5** (`ecrecover` tanpa low-s),
**B-2** (relayer+signer satu host/credstore), **B-5** (premine genesis 1,6 CEN), **C-7** — **DITAMBAL** 29 Des: paginasi 90.000 blok di `evm.rs::logs`
(terbukti: `exits 0` panic "max block range 100000" → lolos setelah paginasi), **Fase A/C** (kontrak tak memverifikasi bukti L1 → trusted bridge).

## 3. Verdict

**Belum layak mainnet.** Yang sudah terbukti: jalur deposit 2-dari-2, anchor DA, payout exit
idempoten, state DB ber-lock, fail-closed state, payout otomatis bertimer. Blokir utama yang tersisa:

1. **X-3** — kehilangan deposit saat cursor kosong/pruned (butuh rescan penuh);
2. **X-9** — reorg L1 belum ditangani (cursor monoton);
3. **C-1/C-4/C-5** — perbaikan kontrak butuh deploy V4 (pull-pattern / `try` + gas, enforcement nonce, low-s);
4. **B-2** — 2-dari-2 belum terkompartemen (relayer & signer satu host);
5. **B-5** — suplai L2 belum terikat ke lock L1;
6. **Fase A/C** — sifat bridge tetap trusted (2 kunci operator), bukan trustless;
7. **Audit pihak ketiga manusia** + sequencer/finality + liveness L1.

> Catatan: panel AI ini adalah alat bantu audit eksternal, bukan pengganti audit manusia/BRIN.
> Temuan yang diterima di atas diverifikasi ke kode dan state on-chain sebelum ditambal.
