# Kesiap-mainnet L2 CEN — status nyata (30 Des 2026, revisi 3)

Dokumen ini mencatat apa yang **sudah terbukti dengan bukti**, apa yang **belum**, dan gerbang
yang harus hijau sebelum CEN L2 dipakai orang lain. Tidak ada klaim tanpa perintah/output.

## Identitas rantai (diverifikasi on-chain 29 Des 2026)

| Item | Nilai |
|---|---|
| Chain ID | 13371 (`0x343b`) — RPC `https://celenium.web.id/rpc` |
| Block (30 Des) | 382.495 (audit ulang) |
| Bridge aktif | CeleniumBridgeV4 `0xaD69E2ff5cf8516DB670452e8Ed0260d876D466d` (V3 paused) |
| Owner | `0xE4FA7CB8D41c1Df97dde76CC7eB5aaA7A54046a3` (kunci offline `~/.celenium-keys/l2-owner.key`) |
| Relayer | `0x84a7bDff7aC5591C3Bfd6bfA8ebd19cd4f9F3527` |
| Signer (EIP-712) | `0x2AAa046EC8c36eEd6c5f381CB5F72C66913AC0d1` — deposit 2-dari-2 |
| paused / accountingOk | `false` / `true` |
| totalLocked / fundedTotal | 0 / 0,06 CEN (6e16 wei) |
| maxPerDeposit / totalCap | 0,1 CEN / 1.000 CEN |
| exitNonce | 0 |
| Bridge lama | V1 `0x22aa…99A9` paused; V3 `0xbAd110…3483` paused |

> Verdict (`docs/trust-root.md`): EVM L2 = **public testnet yang sehat, belum mainnet**.
> Mekanisme aktif = bridge V4 + payout L1 manual; jalur ZK (V2 `depositWithProof`)
> tidak pernah deploy dan dihentikan — lihat `docs/audit-bridge-v3-non-zk-2026-12-29.md`.

## Sudah terbukti

| Jalur | Bukti |
|---|---|
| Deposit L1→L2 2-dari-2 | relayer + signer EIP-712; loop E2E penuh di V3 (15 Des 2026) |
| Exit L2→L1 | `requestExit` → payout L1 ke penerima; idempotensi `paid_exits` |
| Anchor DA L2→L1 | payload `Anchor` + `last_anchor`; 29 Des blok 350.100 terkirim `10baaf1c…` |
| Covenant pool L1 | P2SH `c29e3c49` live; menolak spend nakal |
| Failover sequencer (g4a) | 28 Des: stop sequencer VPS → 45 dtk → WSL ambil alih |
| Explorer (g4c) | `https://celenium.web.id/explorer` (14 Des) |
| readiness.html (g5) | `https://celenium.web.id/readiness.html` (15 Des) |
| Preflight | `scripts/preflight-mainnet.sh` hijau untuk genesis prod |
| Tambalan audit 29 Des | state DB ber-lock + reload per tick, replay check `processedL1Tx`, filter `l2_chain_id`, peringatan debu; 56 test lulus; binary VPS sha256 `cd7605a3…`, unit `active` |

## Gerbang tersisa (29 Des 2026)

| Gerbang | Status | Catatan |
|---|---|---|
| Fase A — verifikasi bukti L1 di kontrak | BELUM (keputusan owner: tidak dilanjut) | Verifikasi PoW di Solidity tidak praktis → jalur SP1 (`depositWithProof`) ditinggalkan; diganti V3 2-dari-2. Lihat `docs/audit-bridge-v3-non-zk-2026-12-29.md`. |
| Fase C — payout L2→L1 hanya untuk exit di state root L2 yang di-anchor | SEBAGIAN (C-lite, 29 Des malam 7) | payout exit digerbangi anchor DA yang tercatat, terkonfirmasi L1, dan cocok hash/stateRoot dengan L2 kanonik; fail-stop anchor saat reorg; belum verifikasi ZK |
| Fase B — pemisahan peran kunci | SEBAGIAN (B-2 lintas host 29 Des) | V4 owner/relayer/signer = 3 alamat berbeda; signer kini berjalan di **host kedua (WSL)** lewat reverse SSH tunnel `127.0.0.1:18555` ke VPS, token header, hanya menandatangani depositDigest V4 (chain 13371, batas amount); kunci signer **tidak ada lagi di VPS** (credstore signer, unit, skrip, dan backup credstore berisi kunci sudah dihapus/shred). Residual: WSL = desktop pribadi (liveness saat laptop mati), bukan HSM. |
| Bukti Groth16 SP1 | SEBAGIAN (29 Des, malam 10) | Proof fixture 356 byte valid (`PROOF VALID`), diterima `SP1Verifier` v6.1.0 di EVM Foundry 3/3 test. **Belum trustless**: guest masih memakai input fixture, belum verifikasi header/inclusion L1 — tidak dipakai payout. |
| Audit pihak ketiga | BELUM | eksternal (aktor: owner); fuzz/invariant internal bukan pengganti |
| Kunci relayer tidak di disk polos | SEBAGIAN | 29 Des: systemd credential terenkripsi (`/etc/credstore.encrypted/relayer-prod.env.cred` + `LoadCredentialEncrypted`), plaintext di-`shred`. Bukan KMS/HSM. |
| Sequencer/finality publik | SEBAGIAN | failover kedua ada (g4a); model multi-sequencer + finality belum disepakati |
| Anchor DA hidup | HIJAU (29 Des) | saldo L1 relayer diisi 0,5 CEN dari faucet (`5a9ac977…`); anchor blok 350.100 terkirim `10baaf1c…` |
| Saldo L1 relayer cukup untuk payout exit | HIJAU (29 Des) | 0,5 CEN (1 UTXO; perlu split sebelum payout exit — `cel-spend split mainnet`) |
| Exit payout otomatis | HIJAU (B-4) | `cel-auto-exit.timer` aktif tiap 5 menit; wrapper memanggil `cel-spend exits 0 --submit` |
| Keputusan dana kontrak lama (g2a) | SELESAI | Opsi A (29 Des) — `docs/stranded-funds-decision.md` |
| Liveness L1 (produksi blok) | PERHATIAN | 29 Des: blok L1 datang berketak-ketak (jeda menit) dengan 1 worker ±97 kH/s; perlu dipantau sebelum mainnet |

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
- Fase A–C belum ada; tanpa itu bridge = trust root relayer/owner (2-dari-2, bukan trustless).
- L1 block production 29 Des tidak stabil (jeda menit); ini gerbang liveness nyata, bukan soal kode.
- Status di atas diverifikasi lewat `eth_call`/`eth_getCode` ke RPC publik dan log systemd VPS,
  29 Des 2026.


## Addendum 29 Des 2026 (sore) — pasca panel audit AI eksternal

Bukti eksekusi (terverifikasi di VPS):
- **Kode:** `State::load` fail-closed (`Result`, +test `state_load_db_korup_gagal_tidak_reset`); `network_from_env` default Mainnet; `reconcile_pending_exits` (C-3: paid hanya setelah payout terlihat di UTXO set L1); paginasi `eth_getLogs` 90.000 blok (C-7); trap `cel-spend` retry + peringatan (X-5).
- **Test:** `cargo test -p celenium-evm-relayer` → **58 lulus (25 + 33), 0 gagal**, `TEST_EXIT=0`.
- **Binary VPS:** sha256 `96e6fa6f…` (29 Des 12:43 WIB, 11.580.784 byte); backup `/root/celenium-evm-relayer.bak-20261229c`; `celenium-l2-relayer-prod` **active**.
- **Payout otomatis (B-4):** `/usr/local/bin/cel-auto-exit` + `celenium-l2-auto-exit.timer` (5 menit, **active**); dry-run manual `WRAPPER_EXIT=0`, relayer tetap active.
- **Audit eksternal:** `docs/audit-external-panel-2026-12-29.md` — panel 7 model via ciprouter (gpt-6-luna, solar-mini-4-5 laporan penuh; glm-5-3-flash, qwen-3.8-27b, deepseek-v4-flash-0731, nemotron-3.5-super, sensenova-6.9-flash trace).
- **Gerbang jadi hijau:** C-3, C-7, B-4, X-1 (fail-closed state), X-2 (default network), X-5.
- **Tetap terbuka:** B-2 (kompartemen kunci), C-1/C-4/C-5 (butuh deploy V4), B-5 (premine), X-3 (rescan cursor), X-9 (reorg rollback), Fase A/C (trusted bridge), audit manusia, sequencer/finality, liveness L1.

## Addendum 29 Des 2026 (malam) — V4, X-3/X-9, panel pembangun

- **Kontrak V4** (`contracts/bridge0824/CeleniumBridgeV4.sol`, ABI/digest sama dengan V3):
  C-1 gas penerima tak dibatasi 100k; C-4 nonce wajib naik per relayer (`mapping(address=>uint64)` —
  koreksi dari `glm-5-3-flash` bahwa nonce global akan mem-brick deposit setelah rotasi relayer);
  C-5 tolak tanda tangan high-s. `forge test`: **28 lulus** (12 V4 + 9 V3 + 6 Bridge + test V4 audit).
- **V4 live:** `0xaD69E2ff5cf8516DB670452e8Ed0260d876D466d` (deploy `0x21113c6a…e198`), pool 0,06 CEN
  (`0xb09122f6…0d0b`), `accountingOk=true`; V3 `0xbAd110…3483` di-pause (`0x593c47df…8d9c`).
  Relayer prod memakai V4 (`BRIDGE_ADDRESS` di credstore diganti, backup `relayer-prod.env.cred.bak-v3`).
- **Relayer:** X-3 pemulihan dari pruning point (dicicil `CATCH_UP_CHUNK` per tick) menggantikan
  fallback `scan_recent`; X-9 deteksi kursor orphan via jarak `virtual_daa_score` vs `daa_score`
  kursor (`L1_ORPHAN_DAA`, default 600). Rollback kredit L2 untuk reorg > `min_conf` belum ada.
- **Panel pembangun (ciprouter):** `deepseek-v4-flash-0731`, `glm-5-3-flash`, `qwen-3.8-27b` — output
  `~/celenium-build/external-audit/v4-review-*.md`; satu temuan diadopsi (nonce per relayer).
- **B-5:** premine 1,0 CEN di `0x9fE4…a6e0` (tanpa kunci di tangan operator) tetap tidak likuid;
  backing L1 suplai L2 = 0 → belum hijau.
- **Sisa gerbang:** B-2, B-5, X-9 (rollback dalam), Fase A/C, audit manusia, sequencer/finality, liveness L1.


## Addendum 29 Des 2026 (malam, lanjutan) — B-2 kompartemen signer, X-9 diperketat, audit suplai

- **B-2 (diperkuat):** layanan `celenium-evm-relayer signer` berjalan sebagai unit terpisah
  `celenium-l2-signer-prod.service` (user `celenium-signer`, credstore sendiri
  `/etc/credstore.encrypted/signer-prod.env.cred`, bind `127.0.0.1:18555`, wajib header
  `x-signer-token`). Signer hanya mau menandatangani `depositDigest` untuk chain 13371 + bridge V4
  dengan `amount <= 0,1 CEN` (bukan penandatangan digest bebas). Relayer memanggil lewat
  `SIGNER_URL=http://127.0.0.1:18555/sign`; `SIGNER_EVM_KEY` dihapus dari credstore relayer.
  Bukti: digest dari signer sama dengan `depositDigest()` on-chain untuk input uji, dan
  `cast wallet verify --no-hash` → `Validation succeeded. Address 0x2Aaa…C0d1 signed this message.`
  Token salah → HTTP 401. Test `cargo test`: **62 lulus** (27 + 35). Residual: satu host.
- **X-9 (diperketat):** `L1_MIN_CONFIRM=200` di credstore relayer (sebelumnya default 6) sehingga
  deposit baru di-relay setelah 200 blok virtual; `L1_ORPHAN_DAA=600` untuk deteksi kursor orphan.
  Rollback kredit L2 untuk reorg > 200 blok tetap belum ada (dicatat terbuka).
- **B-5:** skrip audit `evm-relayer/scripts/supply-audit.py` (stdlib). Hasil 29 Des malam:
  genesis L2 1,6 CEN (1,0 di `0x9fE4…a6e0`, 0,5 relayer, 0,1 owner); V4 pool 0,06 CEN
  (`accountingOk=true`), V3 terhenti 0,06 CEN; cadangan L1 terkunci 0 → **B-5 TERBUKA**.
- **Sisa gerbang:** B-2 residual (host/HSM kedua), B-5 (cadangan L1), X-9 rollback dalam,
  Fase A/C, audit manusia, sequencer/finality, liveness L1.


## Addendum 29 Des 2026 (malam 3) — signer pindah ke host kedua (WSL)

- **B-2 lintas host:** `evm-relayer/scripts/wsl-signer-up.sh` menjalankan
  `celenium-evm-relayer signer` di WSL + `ssh -N -R 127.0.0.1:18555:127.0.0.1:18555` ke VPS
  (`~/.celenium-keys/signer-prod.env`, mode 600, muat `SIGNER_EVM_KEY` + token).
  Relayer VPS tetap memanggil `SIGNER_URL=http://127.0.0.1:18555/sign`; tunnel yang meneruskan.
  Bukti: `/health` via tunnel → `{"chainId":13371,"ok":true}`; POST `/sign` → digest
  `0x0ed2adc3…ca95` + sig `0xa07223d4…de91b` identik dengan uji sebelumnya; token salah → 401;
  `cast wallet verify --no-hash` → signer `0x2Aaa…C0d1`; relayer `active` setelah restart.
- **Di VPS dihapus:** unit `celenium-l2-signer-prod`, `run-signer-prod.sh`,
  `/etc/credstore.encrypted/signer-prod.env.cred`, dan backup `relayer-prod.env.cred.bak-v3` /
  `bak-v4-presplit` (berisi kunci signer lama) — `shred -u`; sisa credstore: hanya
  `relayer-prod.env.cred` (tanpa `SIGNER_EVM_KEY`).
- **Residual B-2:** WSL adalah laptop/desktop operator — bila mati, deposit baru berhenti
  (exit tetap jalan); belum HSM/host khusus selalu-online.


## Addendum 29 Des 2026 (malam 4) — B-5: cadangan L1 diukur ulang, premine dibakar/dikunci

- **Koreksi angka:** addendum malam 3 menyebut cadangan L1 0 karena skrip memakai default 0.
  Terukur di VPS (`celenium-evm-relayer balance mainnet` untuk `BRIDGE_L1_ADDRESS`): **2 UTXO,
  49.989.800 pradha = 0,499898 CEN**. Cadangan = saldo wallet L1 relayer jembatan (bukan covenant
  on-chain); catatan ini harus dibaca apa adanya.
- **Tindakan (pilihan user: bakar/kunci premine sampai cocok):**
  - Burn owner L2 7.998.359.200.756.056 wei → tx `0x39939d6b4a40796e45df794d85b0175b1542805c676a4353569cf03437a36f89`,
    saldo owner kini 0,001 CEN (float gas).
  - Burn relayer L2 303.789.977.909.449 wei → tx `0xcdfba481fa573196a82d4322b6635295c2317840f6c82226427e2a3cce67adb8`,
    saldo relayer kini 0,0001 CEN (float gas).
  - Tujuan 0x000…dEaD (saldo kini 0,009302149 CEN). Gas 21.000 × 7 wei per tx.
- **Audit baru (`scripts/supply-audit.py`, L1_LOCKED_PRADHA=49989800):**
  suplai L2 terukur 1,5999999999 CEN; aktif **0,0611 CEN** (owner 0,001 + relayer 0,0001 +
  pool V4 0,06); terkunci/beku **1,52137212 CEN** (premine hilang 1,0 di `0x9fE4…a6e0`,
  kontrak lama 0x0494/0xdD1B 0,41137212, V2 0,05, V3 0,06); terbakar 0,01752788 CEN
  (0x0 + 0xdEaD). **Coverage aktif 8,18× → STATUS B-5 HIJAU**.
- **Koreksi (malam 5):** `0x9fE4…a6e0` **bukan EOA dan tidak punya private key**. Alamat itu adalah
  alamat kontrak deterministik (`cast compute-address` deployer Hardhat `0xf39F…2266` nonce 2),
  dipakai sebagai `BRIDGE` default di `contracts/genesis_gen.py`; di chain 13371 (genesis-prod
  yang dipakai reth) alloc-nya hanya `balance` 1,0 CEN, tanpa code/storage (dicek: `eth_getCode`
  kosong, codehash `0xc5d246…a470`, storage 0). Jadi 1,0 CEN itu terkunci di alamat tanpa kunci,
  bukan premine EOA. Pencarian di drive D (hanya `D:\WSL\Arch\ext4.vhdx` = filesystem WSL ini,
  recycle bin kosong) tidak menemukan kunci karena kunci tidak pernah ada.
- **Caveat jujur:** cadangan L1 adalah saldo wallet relayer; kontrak lama/V2/V3 tidak punya fungsi
  rescue/withdraw sehingga beku.


## Addendum 29 Des 2026 (malam 6) — premine 1,0 CEN di 0x9fE4 dipulihkan lewat CREATE nonce replay

- **Temuan kunci:** `0x9fE4…a6e0` adalah alamat CREATE dari deployer Hardhat `0xf39F…2266`
  (akun #0 mnemonic test publik) pada nonce 2. Karena private key deployer itu publik, alamat
  tersebut bisa "dibuka" dengan memutar ulang nonce 0→2 dari `0xf39F…2266`.
- **Eksekusi (semua status 1):**
  1. Fund deployer 0,000001 CEN dari owner L2 — tx `0x5254aaf4a4889738c896894b4de691d8851e7eaa4a7d3b68a1be66b2281c8993`.
  2. Deploy `0x00` nonce 0 → `0x5FbDB2315678afecb367f032d93F642f64180aa3` — tx `0xafb526653019eea1e3bc1ff034582981b0f5c2ff0b9ae57f7efe4f715855f14e`.
  3. Deploy `0x00` nonce 1 → `0xe7f1725E7734CE288F8367e1Bb143E90bb3F0512` — tx `0x3e17265554d4b2aa3abca4468b881221f7eafd9054e7a6fd6f8f18a2175ebb4a`.
  4. Deploy initcode `0x73<0xdEaD>ff` (constructor SELFDESTRUCT) nonce 2 → alamat `0x9fE4…a6e0`,
     membawa saldo 1,0 CEN yang sudah ada dan mengirimkannya ke `0xdEaD` — tx
     `0x86b95aa1292715196ab746395ccec2f64e1dc8841525a82453f12e83aae3621b`.
  5. Sweep sisa gas deployer ke `0xdEaD` — tx `0xa22684d879c09b4e4e1cc82cf7332cfc3a3d5d47b6ab0bf684dda3989d31fa4b`.
- **Hasil:** `0x9fE4` saldo 0, code kosong; `0xf39F` saldo 0; `0xdEaD` = 1,009303149177351234 CEN.
  `supply-audit.py`: terbakar **1,017528880 CEN** (0x0 0,008225731 + 0xdEaD 1,009303149);
  beku kontrak **0,521372120 CEN**; aktif **0,061099000 CEN** (owner 0,000999 + relayer 0,0001 +
  pool V4 0,06); cadangan L1 0,499898 CEN → coverage **8,18×**, B-5 HIJAU tanpa caveat
  "alamat tanpa kunci" (premine sudah dibakar). Address 0x5FbD/0xe7f1 dibuat tanpa code/saldo
  (sisa replay, kosong).


## Addendum 29 Des 2026 (malam 7) — Fase C-lite: payout exit digerbangi anchor DA L2

- **Kode relayer (`src/relayer.rs`, `src/main.rs`):**
  - `AnchorRecord {number, hash, state_root, l1_txid}` disimpan di tabel SQLite `anchors`
    (schema dibuat otomatis; load/save roundtrip diuji).
  - `anchor_tick` menolak anchor baru (fail-stop) bila anchor tercatat sebelumnya tidak cocok
    lagi dengan chain L2 kanonik (hash/stateRoot berbeda = reorg L2).
  - Subcommand `exits` menunda payout bila blok exit belum tercakup anchor; bila anchor ada,
    `eth_getBlockByNumber(anchor.number)` harus menghasilkan hash & stateRoot yang sama persis
    dengan record anchor. Gagal/beda = payout ditolak (`CRITICAL ... reorg?`). `--force` tidak
    melewati gerbang ini.
  - Test: `cargo test --lib` 28 passed (baru: `anchor_for_exit_pilih_anchor_pertama_yang_mencakup`,
    roundtrip anchor di SQLite).
- **Deploy & bukti live (29 Des 16:01 UTC):** binary release `sha256 445901ab…` dipasang di
  `/opt/celenium-l2/celenium-evm-relayer` (backup `.bak-*`), unit `celenium-l2-relayer-prod`
  active. Anchor pertama pasca-upgrade: blok L2 **372536**, hash `0a560d5d…`, stateRoot
  `88fd5e92…`, tx L1 `8af32237…`; record muncul di tabel `anchors` dan cocok dengan
  `cast block 372536` (hash `0x0a560d5d…` / stateRoot `0x88fd5e92…`).
- **Batas jujur:** ini bukan trustless ZK — relayer tetap yang menyusun anchor & payout; yang
  dikunci sekarang adalah urutan bukti (anchor L2 harus sudah terkirim ke L1 dan masih kanonik
  sebelum exit dibayar). Anchor dianggap sah setelah `submit_transaction` diterima L1 (belum
  dicek ulang terhadap blok L1 terkonfirmasi); verifikasi ZK/state-proof dan audit pihak ketiga
  tetap gerbang mainnet.


## Addendum 29 Des 2026 (malam 8) — anchor wajib terkonfirmasi di L1 sebelum payout exit

- **Kode (`src/relayer.rs`, `src/main.rs`, `src/l1.rs`):**
  - `AnchorRecord` + kolom SQLite `l1_checkpoint` (sink L1 saat anchor dikirim) dan
    `l1_confirmed`; migrasi `ALTER TABLE` untuk DB prod lama diuji (`migrasi_anchors_lama_tambah_l1_confirmed`).
  - `reconcile_anchors` menandai anchor confirmed bila tx anchor terlihat di UTXO kembalian
    **atau** muncul di `accepted_transaction_ids` dari
    `get_virtual_chain_from_block(checkpoint, true)` — menutup kasus change UTXO sudah terpakai
    sebelum diamati.
  - `anchor_for_exit` hanya memilih anchor `l1_confirmed`; anchor covering yang belum
    confirmed dilewati ke anchor confirmed berikutnya; jika belum ada, payout exit menunggu.
    `--force` tetap tidak melewati gerbang.
  - Test: `cargo test --lib` **29 passed**.
- **Deploy & bukti live (29 Des 16:45–17:14 UTC):** binary release `sha256 3251cf1a…` aktif;
  migrasi DB menambah kolom `l1_checkpoint`. Anchor **374350** (hash `42ccfca70375…`, stateRoot
  `88fd5e9274f8…`, tx L1 `6cbbf42571e545fa…`, checkpoint `9c722397…`) tercatat dan
  `l1_confirmed=1` setelah L1 menerima blok berikutnya; cocok dengan `cast block 374350`.
  Anchor 372536, 373142, 373745 juga `l1_confirmed=1`.
- **Catatan liveness L1 (bukan bug EVM):** slot L1 sempat kosong 17:00:08–17:13:21 UTC
  (~13 menit; `networkDifficulty` 248663, `networkHashrate` ~18kH/s) sehingga konfirmasi anchor
  374350 tertunda; blok L1 kembali masuk 17:13:21 UTC dan relayer menandai anchor confirmed di
  tick berikutnya. Gerbang exit fail-closed: selama belum ada anchor confirmed yang mencakup blok
  exit, payout ditunda. Difficulty/liveness L1 tetap gerbang mainnet di luar EVM.

## Addendum 29 Des 2026 (malam 9) — X-9: deteksi deposit orphan setelah reorg L1 dalam

- **Kode (`src/l1.rs`, `src/relayer.rs`, `src/main.rs`):**
  - `FoundDeposit` kini membawa `block_hash` + `daa_score`; `scan_blocks`/`scan_recent` mengisinya.
  - Tabel SQLite baru `processed_deposits(txid, block_hash, daa_score, orphaned, resolved)`
    dimigrasi otomatis (`CREATE TABLE IF NOT EXISTS`); deposit sukses (termasuk replay) dicatat.
  - `reconcile_processed_reorg` memeriksa rotasi 20 record per tick lewat
    `get_block(hash).verbose_data.is_chain_block` (ancestor sink L1 saat ini). Blok yang
    sudah orphan ditandai dan mencetak `CRITICAL`; kursor rotasi disimpan di meta.
  - `tick` langsung berhenti (fail-closed) bila ada orphan belum direkonsiliasi, sehingga
    deposit baru tidak diproses; subcommand `exits` menolak semua payout exit sampai
    operator menjalankan `resolve-orphan <txid> --yes` setelah rekonsiliasi.
  - CLI baru: `orphans` (daftar OPEN/RESOLVED) dan `resolve-orphan <txid> --yes`.
  - **X-10:** `lock_singleton` pada `<state>.run.lock` (non-blocking `try_lock` + PID) menolak
    daemon relayer kedua sebelum menyentuh RPC/state; CLI tetap serial via `lock_state`.
  - Test: `cargo test --lib` **32 passed** (baru: `deposit_orphan_menahan_payout_sampai_resolved`,
    `migrasi_processed_deposits_dari_db_lama`, `singleton_menolak_daemon_kedua`, roundtrip
    `deposits` + kursor).
- **Batas jujur:** ini deteksi + containment, **bukan** rollback kredit L2. Saldo native L2 yang
  sudah diterima pengguna tidak bisa didebit paksa oleh kontrak V4. Bila orphan terdeteksi,
  operator harus merekonsiliasi dampaknya (mis. menutup dari cadangan L1 / menghentikan bridge
  lewat owner `setPaused`) sebelum `resolve-orphan`. Deposit lama yang tercatat sebelum upgrade
  tidak punya `block_hash` dan tidak bisa diverifikasi ulang; hanya deposit baru yang terlacak.
  Rollback kredit penuh butuh V5 dengan escrow/bond atau mekanisme klaim yang bisa dibatalkan.

## Addendum 29 Des 2026 (malam 10) — Groth16 proof fixture + verifier EVM

- **Proof Groth16 selesai di VPS** (`163.52.135.2`, 20:44 UTC): `proof.bin` 356 byte
  (SHA-256 `f86c0a7b…0e01097`), `public_values.bin` 108 byte
  (`56aa8c5e…b5a0646`), `vkey_hash.txt` 66 byte
  `0x00cb6afba4879e2024f4114338cd17ccae616022f054f459cd1e999589ec6074`; log
  `PROOF VALID: 356 byte, nilai publik cocok`.
- **Verifikasi EVM:** kontrak resmi SP1 v6.1.0 (`SP1VerifierGroth16` + `Groth16Verifier`)
  di-vendor di `evm-relayer/sp1-verifier/`; `forge test` **3/3 lulus** dengan proof asli
  (±228k gas), termasuk tolak public values diubah dan tolak vkey salah. Artefak + README
  ada di folder yang sama.
- **Batas jujur:** proof tersebut memakai input fixture (`chain_id=13370`, amount 5.000.000,
  `l1_txid=3ee945…`, `l1_block_hash=0x11…`, confirmations 6). Guest belum memverifikasi
  header/rafflesiaHash maupun inclusion L1 (`header_committed` placeholder). Jadi ini bukti
  pipeline + verifier, **bukan** trustless proof; jalur payout tetap memakai gerbang anchor.
- **X-9/X-10 live:** binary `celenium-evm-relayer` SHA-256 `9cc2e5d9f57352c84b4833a0…`
  di-deploy ke `/opt/celenium-l2/`, service aktif; tabel `processed_deposits` terbentuk;
  backup binary + DB `.bak-20261230-x9` ada di VPS. 32 unit test lulus.

## Addendum 30 Des 2026 — audit ulang + invariant V4

- **Live (via `cast`, RPC prod):** chain 13371, blok 382.495; V4 `0xaD69…466d`
  `paused=false`, `accountingOk=true`, `owner=0xE4FA…`, `relayer=0x84a7…`,
  `signer=0x2AAa…`, `totalLocked=0`, `fundedTotal=0,06 CEN`, saldo pool `0,06 CEN`,
  `exitNonce=0`; V3 `paused=true`; relayer prod `active`.
- **Test V4:** ditambah `test/BridgeV4Exit.t.sol` (7 test: exit mengurangi locked,
  exit tetap jalan saat pause, minimum/value/31-byte/melebihi locked ditolak, totalCap
  ditegakkan) dan `test/BridgeV4Invariant.t.sol` (4 invariant: accounting, locked≤cap,
  saldo+locked=seed+funded, saldo≤sumber dana). `forge test --use 0.8.24` →
  **36 test lulus**; invariant **256 run × depth 100 = 25.600 panggilan, 0 revert**.
- **Tidak ada perubahan kontrak V4** (immutable) — tidak perlu redeploy.
- **Verdict tetap BELUM mainnet:** Fase A/C trustless belum selesai (guest Groth16 masih
  fixture, guest belum verifikasi header/inclusion L1), audit pihak ketiga belum ada,
  sequencer/signer masih terpusat dan liveness L1 berketak-ketak.

## Addendum 30 Des 2026 (sore) — verifier SP1 resmi masuk ke CeleniumBridgeV2

- `contracts/zk/CeleniumBridgeV2.sol` kini memanggil interface resmi SP1 v6.1.0
  `verifyProof(bytes32 vkey, bytes publicValues, bytes proof)` — bukan `verify(...)`
  mock buatan sendiri. Kontrak verifier resmi di-vendor di `contracts/zk/v6.1.0/`
  dan `sp1-verifier/src/v6.1.0/`.
- Test end-to-end baru `sp1-verifier/test/CeleniumBridgeV2RealProof.t.sol`: proof
  Groth16 356 byte yang dihasilkan VPS diterima `SP1VerifierGroth16` asli lalu
  `depositWithProof` mengkredit 5.000.000 wei tepat sekali; replay, public values
  diubah, dan chainId salah ditolak. Total suite `sp1-verifier`: **15 passed**.
- Total bukti eksekusi: **36 test Foundry V4 + 15 test SP1/V2 + 32 test Rust = 83 lulus**.
- **Batas jujur tetap:** guest masih memakai input fixture, jadi integrasi ini
  membuktikan pipeline verifier + kontrak bekerja, belum trustless. Payout produksi
  tetap memakai gerbang anchor C-lite.

## Addendum 30 Des 2026 (malam) — perbaikan temuan audit relayer

- **`exits --force` dihapus:** flag ditolak eksplisit; payout yang sudah `paid` atau
  masih `pending` tidak bisa dilewati, menutup jalur payout ganda.
- **Gate exit fail-closed:** `exits` menjalankan rekonsiliasi reorg L1 untuk **semua**
  deposit (`reconcile_processed_reorg_all`) sebelum membuka payout; error RPC atau
  state yang gagal disimpan menghentikan payout. Error `State::save` sebelum broadcast
  pending kini membatalkan tx, bukan diabaikan; save setelah broadcast dihapus karena
  pending sudah tersimpan sebelumnya.
- **`block_canonical` fallback:** blok tip (sink) dikenali kanonik meski `added_since`
  kosong; blok lain ditelusuri lewat selected-parent sampai DAA target (batas 10.000
  blok) sebelum dinyatakan orphan.
- **Aritmetika & satuan:** total UTXO serta `wrap + fee` memakai `checked_add`/
  `checked_sub`; konversi `wei_to_pradha` menolak dust yang tidak habis dibagi 1
  pradha dan overflow u64 alih-alih memotong diam-diam.
- **Dedupe deposit:** sebelum alokasi nonce, relayer mengecek `processedL1Tx` di
  kontrak, jadi deposit yang txid-nya sudah dipangkas dari state lokal tidak dikirim
  ulang hanya untuk revert replay.
- **Persistensi state:** `State::save` menolak snapshot basi lewat `state_version`
  (optimistic check di dalam transaksi tulis), menutup kemungkinan penulis tanpa lock
  menghapus `paid_exits`/`pending_exits`; lock state tetap dipertahankan.
- **Test:** `cargo test --lib` → **35 passed** (termasuk test baru `wei_to_pradha`,
  overflow UTXO, dan state basi); Foundry V4 36 passed; SP1/V2 15 passed; total
  **86 test lulus**.
- **Deploy produksi:** binary `b5576d5422165a7b0115d8829ab7af7efdffc6e01fea37ad2174b03dd22f058d`
  di `/opt/celenium-l2/`; service `celenium-l2-relayer-prod` aktif; backup binary + DB
  `.bak-20261230-auditfix`; `exits --force` ditolak pada binary produksi.
- **Batas jujur tetap:** perbaikan ini menutup temuan kode relayer, bukan trust root
  RPC/proof; guest Groth16 masih fixture, audit pihak ketiga dan desentralisasi
  sequencer/signer belum ada. **Verdict tetap BELUM layak mainnet.**

## Addendum 30 Des 2026 — rate-limit relayer live di produksi

- **Relayer produksi:** `/opt/celenium-l2/celenium-evm-relayer` SHA-256
  `85453e434763fb739a389241f54af21bf13500cd609ff1d4721a9871d99330d8`; service
  `celenium-l2-relayer-prod` active (start 04:39:13 UTC); L2 chain 13371;
  `BRIDGE_ADDRESS` tetap V4 `0xaD69E2ff5cf8516DB670452e8Ed0260d876D466d`.
- **Rate-limit 24 jam aktif:** `DEPOSIT_WINDOW_LIMIT_WEI=500000000000000000`
  (0,5 CEN / 24 jam), `DEPOSIT_WINDOW_SECS=86400` di credstore terenkripsi dan
  terverifikasi di `/proc/<pid>/environ`. Migrasi DB menambah `amount_wei`,
  `relayed_at` pada `processed_deposits`. Deposit di atas jendela ditunda fail-closed
  (kursor tidak maju, dicoba ulang). Ini pertahanan berlapis relayer, bukan on-chain.
- **V5 hardening:** `immutable` untuk `maxPerDeposit`, `totalCap`, `poolSeed`,
  `windowLimit`; event `RelayerSet`/`SignerSet` indexed; invariant V5 25.600 panggilan
  0 revert; full Forge 41 lulus (V4 36 + V5 5 suite termasuk invariant); Rust relayer
  37 lulus; Slither V4/V5 tanpa High/Critical (3 temuan disengaja di V5). Catatan:
  `docs/self-audit-2026-12-30.md` — self-audit, bukan audit pihak ketiga.
- **V5 on-chain tetap belum deploy:** pool V4 0,06 CEN tidak dapat di-rescue dan saldo
  owner tidak cukup untuk seed V5; gate ini tetap terbuka.
- **Gate lain tetap terbuka:** SP1 guest fixture (header/rafflesiaHash/inclusion L1 belum),
  audit independen, HSM/KMS, sequencer tunggal/finality, liveness L1. **Verdict tetap
  belum layak mainnet penuh.**

