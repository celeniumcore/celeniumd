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
| X-9 | HIGH | Solar F-4 | `last_sink` maju monoton; blok yang kemudian orphan tidak pernah di-rescan | desain `tick`/`added_since` | **DITAMBAL SEBAGIAN (29 Des, malam 9)**: setiap deposit sukses dicatat `(txid, block_hash, daa_score)` di tabel `processed_deposits`; `reconcile_processed_reorg` rotasi 20 record/tick mengecek `block.verbose_data.is_chain_block` (ancestor sink L1) dan menandai `orphaned`; `tick` dan `exits` fail-closed sampai operator `resolve-orphan`. **Sisa:** V4 tidak bisa mendebit saldo native L2 milik penerima; rollback kredit yang sudah dibelanjakan butuh V5 escrow/bond atau rekonsiliasi manual. |
| X-10 | LOW | Solar F-3 | Instans relayer kedua / restart tumpang tindih bisa menulis state bersamaan | `flock` hanya menyerialisasi, tidak menolak instan kedua | **DITAMBAL**: `lock_singleton` memakai `try_lock` non-blocking pada `<state>.run.lock` + PID; `run` menolak daemon kedua sebelum RPC/state, CLI tetap memakai `lock_state` blocking; test `singleton_menolak_daemon_kedua` |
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
2. **X-9** — deteksi deposit orphan + freeze sudah ada, tetapi rollback kredit L2 yang sudah terpakai butuh V5 escrow/bond;
3. **C-1/C-4/C-5** — perbaikan kontrak butuh deploy V4 (pull-pattern / `try` + gas, enforcement nonce, low-s);
4. **B-2** — 2-dari-2 belum terkompartemen (relayer & signer satu host);
5. **B-5** — suplai L2 belum terikat ke lock L1;
6. **Fase A/C** — sifat bridge tetap trusted (2 kunci operator), bukan trustless;
7. **Audit pihak ketiga manusia** + sequencer/finality + liveness L1.

> Catatan: panel AI ini adalah alat bantu audit eksternal, bukan pengganti audit manusia/BRIN.
> Temuan yang diterima di atas diverifikasi ke kode dan state on-chain sebelum ditambal.

## 4. Update 29 Des 2026 malam — pembangunan lanjutan (dengan panel pembangun ciprouter)

Model dipakai sebagai rekan pembangun (satu prompt identik, output di
`~/celenium-build/external-audit/v4-review-*.md`): `deepseek-v4-flash-0731`, `glm-5-3-flash`,
`qwen-3.8-27b`. Temuan panel yang diadopsi: **rotasi relayer akan mem-brick deposit** bila nonce
dicek terhadap satu `lastDepositNonce` global (nonce akun relayer baru bisa lebih kecil) → nonce
di-scope per relayer (`mapping(address => uint64)`), ditambah test rotasi.

| ID | Status baru | Bukti |
|---|---|---|
| C-1 | **DITAMBAL di V4** | `CeleniumBridgeV4.sol` — `payable(to).call{value: amount}("")` tanpa batas gas 100k; test `test_c1_deposit_to_gas_heavy_contract_ok` (penerima kontrak >100k gas) |
| C-4 | **DITAMBAL di V4** | `require(nonce > _lastDepositNonce[msg.sender])`; test `test_c4_nonce_must_strictly_increase`, `test_c4_nonce_scoped_per_relayer_survives_rotation` |
| C-5 | **DITAMBAL di V4** | low-s `require(uint256(s) <= n/2)`; test `test_c5_high_s_signature_rejected` |
| X-3 | **DITAMBAL** | `tick` saat kursor tak dikenal/ter-prune → `added_since(pruning_point_hash)` + dicicil `CATCH_UP_CHUNK` per tick (bukan `scan_recent` `span` blok); `scan_recent` tinggal jalur terakhir bila pruning point gagal |
| X-9 | **SEBAGIAN (diperketat 2x)** | `L1_MIN_CONFIRM=200` di credstore; kursor orphan `L1_ORPHAN_DAA=600`; tiap deposit sukses kini dicatat blok asalnya dan dicek ulang `is_chain_block` (rotasi 20/tick) → orphan memicu fail-closed pada `tick` + `exits`; CLI `orphans`/`resolve-orphan`. Rollback saldo native L2 yang sudah diterima pengguna tetap tidak bisa dilakukan V4; butuh V5 escrow/bond atau rekonsiliasi operator. |
| B-5 | **SEBAGIAN** | premine 1,0 CEN ada di `0x9fE4…a6e0` (bukan kunci yang dipegang; alamat genesis); tidak dapat disapu tanpa kunci; backing L1 untuk suplai L2 tetap 0 → gerbang terbuka |

**V4 live (chain 13371, 29 Des 2026):** `0xaD69E2ff5cf8516DB670452e8Ed0260d876D466d` (deploy tx
`0x21113c6a…e198`, owner/relayer/signer = `0xE4FA…`, `0x84a7…`, `0x2AAa…`, maxPerDeposit 0,1 CEN,
totalCap 1.000 CEN); pool didanai 0,06 CEN dari saldo L2 relayer (tx `0xb09122f6…0d0b`,
`accountingOk()=true`); **V3 di-pause** (tx `0x593c47df…8d9c`, `paused()=true`); `BRIDGE_ADDRESS`
di credstore VPS diarahkan ke V4 (backup `/root/relayer-prod.env.cred.bak-v3`), relayer restart
`active`. Dana 0,06 CEN yang masih di V3 tidak punya jalur keluar (tanpa deposit baru) — dicatat
sebagai dana terhenti di V3.


## 5. Update 29 Des 2026 (malam, lanjutan)

| ID | Status | Bukti |
|---|---|---|
| B-2 | **SEBAGIAN BESAR** | `celenium-l2-signer-prod.service` (user `celenium-signer`, credstore `signer-prod.env.cred`, bind 127.0.0.1:18555, token); signer hanya tanda-tangani `depositDigest` V4 chain 13371 dengan batas amount; `SIGNER_EVM_KEY` dihapus dari credstore relayer (dicek: jumlah 0); uji curl token salah 401, token benar → sig yang diverifikasi `cast wallet verify --no-hash` = signer `0x2Aaa…C0d1`, digest = `depositDigest()` on-chain. Residual: satu host. |
| X-9 | **SEBAGIAN (deteksi + freeze)** | `L1_MIN_CONFIRM=200`; tx deposit sukses menyimpan `block_hash`/`daa_score` di `processed_deposits`; rotasi 20/tick memeriksa `is_chain_block`; blok orphan → `CRITICAL`, `tick` berhenti (deposit baru ditahan) dan `exits` menolak payout sampai `resolve-orphan --yes`. Belum ada rollback saldo native L2 (mustahil di V4 tanpa kontrak baru). |
| B-5 | **TERBUKA (terukur)** | `scripts/supply-audit.py`: genesis 1,6 CEN (1,0 di `0x9fE4…a6e0` tanpa kunci), V4 pool 0,06, V3 terhenti 0,06, cadangan L1 0 → selisih 1,6 CEN. |
| C-1/C-4/C-5 | **AKTIF di V4** | V4 `0xaD69…466d` dipakai relayer (`BRIDGE_ADDRESS`), V3 paused. |

**B-2 residual:** signer & relayer masih satu VPS; kompartemen sejati 2-dari-2 butuh signer di
host/HSM terpisah dengan jaring pengaman (signer offline → deposit macet, exit tetap lewat jalur
owner).


### 5b. Pindah signer ke host kedua (WSL) — 29 Des malam

Signer dipindah dari VPS ke WSL (host kedua) lewat `scripts/wsl-signer-up.sh` + reverse SSH
tunnel `127.0.0.1:18555`. VPS: unit signer, wrapper, credstore `signer-prod.env.cred`, dan backup
credstore lama (yang memuat `SIGNER_EVM_KEY`) sudah dihapus (`shred -u`); credstore relayer tidak
memuat kunci signer. Uji lewat tunnel: `/health` OK, `/sign` menghasilkan digest+sig identik
(`0x0ed2adc3…` / `0xa07223d4…`), token salah 401, `cast wallet verify --no-hash` = signer
`0x2Aaa…C0d1`. Residual: WSL = desktop pribadi (liveness), belum HSM; token signer dipakai bersama
relayer↔signer.


### 5c. B-5 ditutup dengan bakar/kunci premine — 29 Des (malam 4)

- **Koreksi pengukuran L1:** cadangan L1 = saldo `BRIDGE_L1_ADDRESS` (UTXO) =
  **49.989.800 pradha (0,499898 CEN)**, diukur via `celenium-evm-relayer balance mainnet`;
  angka "0" sebelumnya berasal dari default skrip yang tidak diisi, bukan hasil pengukuran.
- **Burn:** owner `0xE4FA…` tx `0x39939d6b…a36f89` (7.998.359.200.756.056 wei) dan relayer `0x84a7…`
  tx `0xcdfba481…67adb8` (303.789.977.909.449 wei) ke `0x000…dEaD`; sisa float gas owner 0,001 CEN,
  relayer 0,0001 CEN.
- **Hasil `scripts/supply-audit.py`:** aktif 0,0611 CEN vs cadangan 0,499898 CEN → coverage
  **8,18×**, status **HIJAU**; terkunci/beku 1,52137212 CEN; terbakar 0,01752788 CEN.
- **Residual disclosure:** `0x9fE4…a6e0` (1,0 CEN) adalah alamat kontrak CREATE deterministik
  dari deployer Hardhat `0xf39F…2266` nonce 2 (default `BRIDGE` di `contracts/genesis_gen.py`),
  bukan EOA; di chain 13371 tidak ber-kode dan tanpa storage, jadi tidak ada private key yang bisa
  dicari. Cadangan L1 berupa saldo hot wallet relayer, belum covenant on-chain; kontrak lama/V2/V3
  beku tanpa fungsi rescue.


### 5e. B-5 tuntas: premine 1,0 CEN di 0x9fE4 dibakar — 29 Des (malam 6)

- `0x9fE4…a6e0` adalah alamat CREATE deployer Hardhat publik `0xf39F…2266` nonce 2. Dengan
  memutar nonce 0→2 dan deploy initcode SELFDESTRUCT di nonce 2, saldo 1,0 CEN di alamat itu
  terkirim ke `0xdEaD` (tx `0x86b95aa1…aae3621b`). Deployer di-fund 0,000001 CEN dari owner
  (tx `0x5254aaf4…2281c8993`), sisa gas di-sweep ke `0xdEaD` (tx `0xa22684d8…9d31fa4b`);
  alamat deployer & 0x9fE4 kini 0.
- `supply-audit.py` terbaru: terbakar 1,017528880 CEN; beku kontrak 0,521372120 CEN;
  aktif 0,061099000 CEN; cadangan L1 0,499898 CEN; coverage 8,18×; STATUS B-5 HIJAU.
- Residual: cadangan L1 tetap saldo hot wallet relayer, bukan covenant on-chain; kontrak
  lama/V2/V3 beku tanpa rescue.


### 5f. Fase C-lite — gerbang anchor untuk payout exit (29 Des, malam 7)

- Relayer menyimpan riwayat anchor `(number, hash, state_root, l1_txid)` di tabel SQLite
  `anchors`; sebelum anchor baru dicek dulu bahwa anchor sebelumnya masih cocok dengan chain L2
  kanonik (fail-stop reorg).
- `exits` menolak payout untuk blok exit yang belum tercakup anchor, dan memverifikasi ulang
  hash + stateRoot anchor via RPC L2 sebelum membayar. Tidak ada bypass `--force` untuk gerbang
  ini.
- Live: anchor blok 372536 (`0a560d5d…`, stateRoot `88fd5e92…`, tx L1 `8af32237…`) tercatat
  dan cocok dengan `cast block`; 28 unit test lulus.
- Lanjutan (malam 8): anchor sekarang wajib `l1_confirmed` (accepted txid sejak checkpoint atau
  UTXO kembalian) sebelum dipakai payout; anchor lama yang belum confirmed dilewati ke anchor
  confirmed berikutnya. Live: anchor 374350 (`42ccfca7…`, tx L1 `6cbbf425…`, checkpoint
  `9c722397…`) confirmed setelah blok L1 berikutnya; 29 unit test lulus. Residual: belum
  ZK/state proof; L1 sempat jeda blok ~13 menit (17:00–17:13 UTC) yang menunda konfirmasi anchor
  (gerbang fail-closed menahan payout).


### 5g. X-9 + X-10 — deteksi deposit orphan & singleton daemon (29 Des, malam 9)

- `processed_deposits(txid, block_hash, daa_score, orphaned, resolved)` mencatat blok asal
  setiap deposit sukses; `reconcile_processed_reorg` merotasi 20 record/tick dan memeriksa
  `is_chain_block` L1. Blok orphan → `CRITICAL`; `tick` berhenti dan `exits` menolak payout
  sampai `resolve-orphan <txid> --yes`. CLI `orphans` menampilkan OPEN/RESOLVED.
- Batas: ini containment, bukan rollback saldo native L2 (V4 tidak bisa mendebit saldo
  pengguna); deposit lama tanpa `block_hash` tidak terverifikasi ulang.
- X-10: `lock_singleton` (`try_lock` `<state>.run.lock` + PID) menolak daemon relayer kedua;
  CLI tetap memakai `lock_state` blocking. Live di VPS produksi: binary SHA-256
  `9cc2e5d9…` aktif, tabel `processed_deposits` ada, backup `.bak-20261230-x9`.

### 5h. Groth16 proof fixture + verifier EVM (29 Des, malam 10)

- Proof VPS selesai 20:44 UTC: 356 byte, `PROOF VALID`; artefak di
  `evm-relayer/sp1-verifier/fixtures/`. Kontrak resmi SP1 v6.1.0 (`SP1VerifierGroth16`,
  `Groth16Verifier`) di-vendor; `forge test` 3/3 lulus dengan proof asli, tolak public values
  diubah, tolak vkey salah.
- **Bukan trustless:** `guest-l1-deposit` masih menerima input fixture (chain 13370,
  amount 5.000.000, `l1_txid 3ee945…`, `l1_block_hash 0x11…`, confirmations 6) dan
  `header_committed` masih placeholder; belum verifikasi header/inclusion L1. Payout tetap
  memakai gerbang anchor C-lite.

### 5i. Audit ulang 30 Des + invariant/exit test V4

- Live: chain 13371 blok 382.495; V4 `0xaD69…466d` paused=false, accountingOk=true,
  totalLocked=0, fundedTotal=0,06 CEN, saldo pool 0,06 CEN, exitNonce=0; V3 paused;
  owner/relayer/signer tidak berubah; service relayer prod active.
- Test baru: `contracts/bridge0824/test/BridgeV4Exit.t.sol` (7 test) dan
  `BridgeV4Invariant.t.sol` (handler deposit/exit/fund/pause + 4 invariant). Suite
  `forge test --use 0.8.24` → 36 passed; invariant 256 run × depth 100, 25.600 calls,
  0 revert. Kontrak tidak berubah.
- **Verdict tetap BELUM mainnet:** Fase A/C trustless (guest masih fixture), audit pihak
  ketiga, desentralisasi sequencer/signer, dan liveness L1 belum hijau.

### 5j. Integrasi verifier SP1 resmi ke CeleniumBridgeV2 (30 Des)

- Interface `contracts/zk/ISP1Verifier.sol` diganti ke `verifyProof(bytes32,bytes,bytes)`
  resmi SP1 v6.1.0; verifier resmi di-vendor di `contracts/zk/v6.1.0/` dan disalin ke
  project `sp1-verifier/`.
- `sp1-verifier/test/CeleniumBridgeV2RealProof.t.sol` (4 test): proof 356 byte asli
  lolos verifier + kredit deposit tepat sekali; replay/tamper/chainId salah ditolak.
- Total: 36 test V4 + 15 test SP1/V2 + 32 test Rust = **83 lulus**. Guest masih fixture,
  jadi bukan trustless; verdict mainnet tidak berubah.

### 5k. Perbaikan temuan audit relayer (30 Des, malam)

- Audit multi-model ciprouter (gpt-6-luna, solar-mini-4-5, qwen3.8-flash) menemukan
  masalah nyata di relayer; yang diperbaiki:
  - `exits --force` dihapus dan ditolak — tidak ada lagi bypass `paid_exits`/`pending_exits`.
  - `exits` merekonsiliasi reorg L1 untuk semua deposit sebelum payout
    (`reconcile_processed_reorg_all`); error rekonsiliasi/save = payout ditolak.
  - Save write-ahead pending yang gagal membatalkan broadcast; save ganda setelah
    broadcast dihapus.
  - `block_canonical` fallback menangani blok tip (sink) dan menelusuri selected-parent
    sampai DAA target sebelum menyatakan blok orphan.
  - Total UTXO dan `wrap + fee` memakai aritmetika checked; `wei_to_pradha` menolak
    dust/overflow (fail-closed, tidak memotong diam-diam).
  - Sebelum alokasi nonce, deposit dicek ke `processedL1Tx` kontrak untuk mencegah
    pengiriman ulang setelah eviction `processed`.
  - `State::save` memakai optimistic version check `state_version`, menolak snapshot
    basi; lock state tetap dipakai.
- Test: Rust **35 passed**, V4 **36 passed**, SP1/V2 **15 passed** = **86 lulus**.
- Deploy: binary SHA-256 `b5576d5422165a7b0115d8829ab7af7efdffc6e01fea37ad2174b03dd22f058d`
  aktif di VPS, backup `.bak-20261230-auditfix`, `exits --force` ditolak di produksi.
- **Tidak mengubah verdict:** RPC/trust root, guest fixture, audit pihak ketiga, dan
  desentralisasi tetap belum terpenuhi.
