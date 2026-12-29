# Keputusan dana kontrak bridge lama (g2a) — stranding publik

**Status:** DIPUTUSKAN — **Opsi A (29 Des 2026)**. Dokumen ini mencatat fakta on-chain (14 Des 2026, verifikasi `cast` ke RPC L2 `celenium.web.id/rpc`, chainId 13371). Keputusan owner tercatat di bagian akhir dokumen; tidak ada tx/state yang berubah sesudahnya.

> Koreksi 29 Des 2026: bridge aktif saat ini **V3 `0xbAd110112C97d6A3Fd577aB0F041CedFD5783483`** (cutover 15 Des 2026). `0x22aa…99A9` (V2) adalah pendahulunya — masih `paused=false`, saldo 0,05 CEN, `totalLocked=0` — dan tidak dipakai relayer.

## Fakta on-chain (dibaca langsung, bukan asumsi)

| Kontrak | Saldo (wei) | Saldo (CEN) | owner | paused | totalLocked | MIN_EXIT | accountingOk |
|---|---|---|---|---|---|---|---|
| `0x04942775e837DF165A888DCEFC59F4876596615b` | 210.372.120.000.000.000 | ±0,210 | `0xE4FA…46a3` | true | 39.627.880.000.000.000 (±0,0396 CEN) | revert (absen) | true |
| `0xdD1B503DAeD88Ac618d629f3E359cbaF40A33a8B` | 200.999.999.989.036.804 | ±0,201 | `0xE4FA…46a3` | true | 10.963.196 (≈0) | revert (absen) | revert (absen) |

Catatan: owner kedua kontrak = owner bridge baru (`0xE4FA7CB8D41c1Df97dde76CC7eB5aaA7A54046a3`).

## Fakta teknis (audit ABI/bytecode, 14 selector diekstrak 12 Des)

- Keduanya TIDAK punya `MIN_EXIT()` (selector `0x527cd9cd` revert).
- `0xdD1B` TIDAK punya `accountingOk()`; pembukuannya tidak konsisten secara historis (saldo pernah terukur `2,009e17` wei vs `totalLocked 1,096e7` wei).
- Tidak ditemukan selector `withdraw/sweep/rescue/emergency` pada bytecode `0xdD1B`.
- Source deploy lama tidak ada di history `git log --all -- evm-relayer/` (hanya `CeleniumBridge.sol` v2 canonical + zk). ABI lama tidak bisa diverifikasi dari source.
- Kedua kontrak sudah **di-pause** (tx `0x7c36212c…` dan `0x296f2448…`); bridge baru `0x22aa…99A9` sudah cutover dan `accountingOk=true`.

## Opsi

**A — Nyatakan usang publik (rekomendasi).** Dana tetap tertahan (kontrak dipause permanen), dicatat resmi di `readiness.html` dan explorer sebagai "testnet state bekas, terkunci sengaja". Tanpa migrasi → tidak ada risiko di-kunci salah, tidak ada liability salah.

**B — Migrasi akuntansi.** Mencetak saldo lama di bridge baru tanpa dana L1/L2 asli. Bahaya: pembukuan `0xdD1B` tidak pernah konsisten → migrasi pasti salah nominal; dan pada testnet ini tidak ada alasan berasumsi dana itu "masih utang".

**C — Jejak jalan keluar.** Menggali mekanisme host/pelindung yang hanya terbaca via state/storage kontrak lama (bukan selector publik), mis. keystore slot owner, untuk mendefinisikan fungsi tarik khusus. Biaya tinggi, hasil tidak pasti, hanya layak bila nilai menjadi material (saat ini ±0,41 CEN testnet).

## Rekomendasi + pertanyaan ke owner

Rekomendasi: **Opsi A** — catat sebagai "deprecated testnet contracts, funds intentionally frozen", pertahankan pause, jangan migrasi. Nilai ±0,41 CEN setara biaya satu tes; dan saat mainnet nyata dirilis, L2 akan re-deploy/genesis baru sehingga state testnet ini (termasuk kontrak lama) usang per definisi.

Tulis keputusan di sini (mis. "DISETUJUI A" atau "B dengan mekanisme X"), lalu item kanban g2a bisa ditutup dengan bukti keputusan.

## Keputusan owner — 29 Des 2026: **DISETUJUI A**

Dinyatakan oleh owner (Dimas A. Pradana, `0xE4FA…46a3`) lewat instruksi Telegram 29 Des 2026
("Lanjutkan point 1 sampai 7 hingga selesai") yang mengikuti rekomendasi dokumen ini.

- `0x0494…615b` dan `0xdD1B…3a8B` = **deprecated testnet contracts, funds intentionally frozen**.
  Pause dipertahankan; tidak ada migrasi pencetakan saldo, tidak ada sweep.
- Disclosure publik terpasang di `https://celenium.web.id/readiness.html` (teks "Keputusan owner
  (29 Des 2026): Opsi A …") per 29 Des 2026.
- Tidak ada perubahan state on-chain yang dijalankan untuk opsi ini.
- Catatan: V2 `0x22aa…99A9` (bukan bagian dua kontrak lama) masih `paused=false` dengan saldo
  0,05 CEN — bukan kewajiban pengguna, tinggal di kontrak dan tidak dipakai relayer.
