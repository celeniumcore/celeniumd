# Self-audit mandiri 30 Des 2026 — pengganti terbatas audit pihak ketiga

Dokumen ini mencatat pekerjaan verifikasi mandiri setelah keputusan owner: **tidak ada auditor
pihak ketiga dan tidak ada dana bug bounty**. Ini **bukan** audit independen dan tidak mengubah
label "unaudited" pada bridge. Tujuannya: menutup temuan yang bisa dibuktikan sendiri dengan
tooling gratis, test deterministik, dan invariant/fuzzing.

## Lingkup

- Kontrak live: `contracts/bridge0824/CeleniumBridgeV4.sol` (V4 `0xaD69E2ff5cf8516DB670452e8Ed0260d876D466d`).
- Kandidat rate limit: `contracts/bridge0824/CeleniumBridgeV5.sol` + `test/BridgeV5*.t.sol`.
- Relayer: `evm-relayer/src/relayer.rs` (window rate-limit 24 jam).
- Bukan lingkup: konsensus L1 Celenium, konfigurasi nginx/VPS, kunci L1, SP1 guest/host.

## Metode dan hasil

### 1. Static analysis gratis (Slither 0.11.6, solc 0.8.24)

Perintah:

```bash
cd evm-relayer/contracts/bridge0824
slither CeleniumBridgeV4.sol --solc ~/.svm/0.8.24/solc-0.8.24
slither CeleniumBridgeV5.sol --solc ~/.svm/0.8.24/solc-0.8.24
```

Temuan V5 setelah perbaikan (tidak ada High/Critical):

- `dangerous-strict-equalities` — `accountingOk()` sengaja memakai `==` sebagai invariant
  akuntansi; bukan bug.
- `block-timestamp` — jendela rate-limit 24 jam memang berbasis timestamp EVM; miner bisa
  menggeser waktu kecil, tidak bisa memalsukan total cap.
- `low-level-calls` — `payable(to).call{value: amount}("")` disengaja (C-1: penerima kontrak
  dengan `receive()` >100k gas tidak boleh gagal permanen); state diperbarui sebelum call
  (CEI) dan dilindungi `nonReentrant`.

Perbaikan V5 dari temuan low:

- `maxPerDeposit`, `totalCap`, `poolSeed`, `windowLimit` dijadikan `immutable`.
- `RelayerSet` / `SignerSet` memakai parameter `indexed`.

V4 tidak diubah karena bytecode live sudah ter-deploy; temuan low V4 (immutable/event index)
tidak berdampak keamanan dan akan ikut di V5 bila di-deploy.

### 2. Forge test + invariant V5

```bash
cd evm-relayer/contracts/bridge0824
forge test --match-path 'test/BridgeV5*' -vv
```

Hasil:

- `BridgeV5Test`: 4/4 lulus (constructor window invalid, cap total + window limit, tolak
  overflow window, reset setelah 24 jam).
- `BridgeV5InvariantTest`: 5 invariant lulus, **256 run × depth 100 = 25.600 panggilan,
  0 revert** — `accountingOk`, `totalLocked <= totalCap`, `saldo + locked == seed + funded`,
  `saldo <= sumber dana`, sisa jendela efektif <= `windowLimit`.
- Handler acak menjalankan `deposit`, `exit`, `fund`, `pause`, dan `warp` hingga 2 hari.

### 3. Rate-limit 24 jam di relayer

Kode (`src/relayer.rs`, `src/main.rs`):

- Tabel `processed_deposits` mendapat kolom `amount_wei` dan `relayed_at` (migrasi otomatis
  untuk DB lama; kolom default 0 = data lama tidak dihitung).
- Sebelum alokasi nonce, relayer menjumlahkan nilai deposit sukses dalam jendela
  `DEPOSIT_WINDOW_SECS` (default 86.400) dan menolak-menunda deposit baru bila melewati
  `DEPOSIT_WINDOW_LIMIT_WEI` (0 = nonaktif). Deposit yang tertunda tidak memajukan kursor,
  dicoba lagi di tick berikutnya (fail-closed, tidak ada drop).
- Nilai dan waktu relay disimpan setelah tx L2 sukses; tetap terhitung setelah restart/DB load.
- Test Rust: **37 passed, 0 failed** (`cargo test -p celenium-evm-relayer --lib`), termasuk
  test jendela, data lama diabaikan, dan roundtrip SQLite.

Konfigurasi produksi yang dipasang (30 Des 2026 04:39 UTC): `DEPOSIT_WINDOW_LIMIT_WEI=500000000000000000`
(0,5 CEN / 24 jam) dan `DEPOSIT_WINDOW_SECS=86400`. Binary produksi baru
`/opt/celenium-l2/celenium-evm-relayer` SHA-256
`85453e434763fb739a389241f54af21bf13500cd609ff1d4721a9871d99330d8`; service active;
`/proc/<pid>/environ` memuat kedua variabel; DB sudah punya kolom `amount_wei` dan
`relayed_at`. Produksi tetap V4; V4 tidak bisa diubah on-chain, jadi ini pertahanan
berlapis operasional, bukan pengganti V5.

### 4. Kenapa V5 belum bisa di-deploy sekarang

Pool V4 berisi 0,06 CEN (`0xb09122f6…`), tetapi V4 tidak punya fungsi rescue/withdraw; saldo
itu hanya bisa keluar lewat `requestExit` pengguna setelah ada `totalLocked`, dan saat ini
`totalLocked=0`. Saldo owner L2 hanya ~0,000999 CEN (float gas), tidak cukup untuk mengisi
pool V5 dengan batas yang sama. Opsi yang tersedia tanpa dana baru:

1. Tetap V4 + rate-limit relayer (dipilih, live).
2. Deploy V5 kosong lalu tunggu `fund()` dari owner/pihak lain — tidak fungsional untuk
   deposit karena saldo pool 0.
3. Hapus `totalLocked` bias lewat jalur tidak sah — ditolak.

V5 dipertahankan sebagai kandidat siap deploy di repo; gate "V5 on-chain" tetap terbuka
sampai ada saldo pool yang sah.

## Yang tetap terbuka (jujur)

- **Bukan audit pihak ketiga**: ini self-review + tooling otomatis; tidak boleh disebut
  "audited".
- **Trust root belum trustless**: SP1 guest masih memakai fixture; belum verifikasi header /
  rafflesiaHash / inclusion L1; payout produksi masih gerbang anchor C-lite + 2-dari-2.
- **V5 on-chain belum deploy** (lihat di atas); cap V4 on-chain tidak berubah.
- **HSM/KMS**: signer sudah lintas host (WSL + tunnel), tetapi kunci masih software di desktop,
  belum HSM/KMS.
- **Sequencer/finality**: masih satu sequencer + failover manual.
- **Liveness L1**: blok L1 berketak-ketak; pemantauan tetap diperlukan.
