# Audit Internal Jalur Payout & Trust Root V3 — pra-cutover

Status: **g3c DIDAPATKAN — 15 Des 2026**
Scope: jalur kredit (deposit 2-dari-2 V3), jalur payout (requestExit → `exits --submit` → L1),
dan pemilihan jalur pada relayer (`SIGNER_EVM_KEY` ada/tidak). Semua temuan diverifikasi
dengan test suite yang dijalankan ulang pada hari audit (bukan dari ingatan).

## 1. Kesimpulan

Jalur payout trust-root BARU (V3) aman untuk cutover selama urutan deploy dipatuhi:
**deploy V3 → fund() → set `BRIDGE_ADDRESS`=V3 + `SIGNER_EVM_KEY` → restart relayer**.
Deposit TIDAK bisa dicetak dengan satu kunci yang bocor; payout L1 tetap dibatasi
write-ahead anti-dobel-bayar. Tidak ditemukan cacat blokir pada scope audit ini.

## 2. Bukti test pada hari audit (15 Des, `~/celenium-build`)

### Solidity V3 — `contracts/bridge0824`, `forge test --offline --match-contract BridgeV3Test`

```
9 passed; 0 failed
```

Kasus yang menegaskan klaim 2-dari-2:

- `test_deposit_ok_2of2` — deposit normal relayer+signer: diterima.
- `test_signer_alone_cannot_deposit` — prank signer (bukan relayer) → ditolak: caller harus relayer.
- `test_deposit_requires_signer_signature` — relayer tanpa sig → ditolak.
- `test_deposit_wrong_signer_rejected` — sig dari kunci bukan signer → ditolak (`ecrecover` gagal cocok).
- `test_deposit_sig_binds_txid` — sig terikat ke isi (txid): ubah isi → ditolak.
- `test_deposit_replay_txid_rejected` — `processedL1Tx` per txid L1 → replay ditolak.
- `test_relayer_rotation_still_timelocked`, `test_signer_rotation_timelock` — rotasi 2 hari.
- `test_digest_interop_rust` — digest di kontrak cocok dengan vektor Rust.

### Rust relayer — `cargo test --offline --locked -p celenium-evm-relayer --lib eip712`

```
4 passed; 0 failed
```

- `eip712_digest_matches_solidity_interop` — digest anvil==kontrak (interop silang).
- `eip712_sign_recover_returns_signer` — sign/recover round-trip.
- `eip712_deposit_calldata_v3_shape` — bentuk calldata 5-arg.
- `eip712_digest_print` — vektor untuk verifikasi manual.

## 3. Pemilihan jalur di relayer (`relayer.rs` `relay_deposit`, baris 185–205)

- `signer_evm_key: Some(...)` → jalur V3: `deposit_digest_v3(chain_id, bridge, l1_txid, to, amount_wei, nonce)`
  → `sign_digest` → `deposit_calldata_v3` (5-arg + sig). **Sudah terpasang di binary** (commit 4681b51/f69aa4c).
- `None` → jalur V2 4-arg (`deposit_calldata`).

### Implikasi cutover — WAJIB diingat

- Digest EIP-712 memakai `cfg.bridge` sebagai `verifyingContract` (`evm.rs` deposit_digest_v3).
  Kalau `BRIDGE_ADDRESS` env masih menunjuk V2 tetapi `SIGNER_EVM_KEY` sudah diset, relayer
  mengirim calldata V3 ke kontrak V2 → revert (`deposit(bytes32,address,uint256,uint64,bytes)`
  tidak ada di V2). **Tidak berbahaya (tidak kredit), tapi deposit gagal** — pasang semua variabel
  env V3 dalam satu restart.
- Setelah cutover, saldo L2 yang dikredit SEBELUMnya (`totalLocked` di V2) tidak ikut pindah:
  kontrak tidak punya fungsi migrasi pool. **fund() pool V3 dulu**, baru tukar alamat — deposit
  akan gagal reversible (`poolSeed==0` saat constructor + `totalLocked` naik ⇒ `send` sukses
  tapi `accountingOk` menyimpang...). Urutan yang benar = fund dulu.

### Batas nilai (constructor V3)

- `maxPerDeposit`: batas per deposit. Produksi harus ≥ satu deposit L1 terbesar yang realistis
  (5e16+). `totalCap`: massa beredar L2 maksimum. Kenali dua angka ini sebelum deploy:
  **`maxPerDeposit_ > 0 && totalCap_ >= maxPerDeposit_`** diverifikasi di constructor.

## 4. Jalur payout (`requestExit` → L1) — tidak berubah di V3

- `requestExit(amount, l1Address)` payable; `l1Address.length == 32`; `amount >= MIN_EXIT (5e16)`;
  `totalLocked -= amount` **pada saat request** (bukan saat payout) — jadi `totalLocked=0` BUKAN
  bukti payout.
- Payout dieksekusi manual: `cel-spend exits <from_block> --submit` (belanja UTXO L1 via wrapper
  stop-service+flock+start). `paid_exits` ditulis write-ahead sebelum submit (anti-dobel-bayar);
  state PENDING adalah proteksi, bukan bukti sudah dibayar.
- **Bukti payout sah = UTXO hasil di L1** (txid payout, amount, daa, aritmetika
  `input − payout − kembalian = fee`), bukan log relayer.

## 5. Temuan (tidak menghalangi, wajib dicatat)

1. **Trust root payout L1 tetap satu kunci** (`RELAYER_EVM_KEY`). Covenant pool tidak
   menghilangkan root ini (dinilai 14 Des, g3a). V3 menaikkan keamanan SISI KREDIT (mint 2-dari-2),
   bukan sisi belanja L1. Mitigasi lebih lanjut = pemisahan kunci payout + verifikasi bukti L1 di
   kontrak (roadmap, di luar scope g3c).
2. **`ecrecover` tanpa guard low-s** (kontrak tidak cek `s <= secp256k1n/2`). Impak untuk jalur ini
   nihil: malleability tak membuat deposit fiktif (replay di `processedL1Tx`, nonce binding di
   digest). Dicatat sebagai kebersihan; bukan fix wajib sebelum cutover.
3. **Nonce unik per deposit** — digest terikat nonce; relayer yang serentak membidik nonce sama
   akan menghasilkan sig yang HANYA valid untuk kejadian pertama yang masuk. Ini baik (anti-tabrak).
4. **`totalCap` perlu angka nyata saat deploy** — lolos constructor tapi harus ≥ massa beredar
   yang diharapkan. Keputusan angka = owner.

## 6. Checklist cutover (g3f) — ringkas

- [ ] 1. Deploy V3 (forge create suite) dengan `signer=alamat signer`, `maxPerDeposit`, `totalCap`
- [ ] 2. `fund()` V3 dari owner (isi pool native L2)
- [ ] 3. Set `BRIDGE_ADDRESS`=V3 + `SIGNER_EVM_KEY` di `/opt/celenium-l2/relayer-prod.env` (SATU restart)
- [ ] 4. Restart `celenium-l2-relayer-prod`; journal anchor mengalir; **deposit uji 5e16** dikredit via 2-dari-2
- [ ] 5. requestExit uji → payout `cel-spend exits` → verifikasi UTXO hasil L1 + `accountingOk=true`
- [ ] 6. Dokumentasi: kontrak terverifikasi (Sourcify/blockscout bila ada) + README update
