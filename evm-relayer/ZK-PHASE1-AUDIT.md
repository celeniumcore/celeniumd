# Fase 1 — Audit kemampuan ZK & covenant di L1 (celeniumd)

Kesimpulan singkat: **kedua fondasi SUDAH ADA di fork kita.** Verifier Groth16 BN254
(`ark-bn254`) dan covenant UTXO tersedia sebagai opcode di txscript, dan biner yang jalan di
VPS memuat simbol keduanya. Artinya desain ZK-bridge **tidak** memerlukan hardfork L1 baru
untuk verifikasi bukti — yang belum ada hanya jalur SP1 native (tag khusus SP1), dan itu bisa
ditutup dengan Groth16 wrapper milik SP1.

---

## 1. Verifier Groth16 BN254

| Bukti | Lokasi |
|---|---|
| Modul precompile | `crypto/txscript/src/zk_precompiles/mod.rs:1-46` |
| Verifier BN254 (ark-bn254) | `crypto/txscript/src/zk_precompiles/groth16/mod.rs:2` (`use ark_bn254::{Bn254, G1Affine, G2Affine}`) |
| Verifikasi sebenarnya | `groth16/mod.rs:101-121` — `prepare_verifying_key`, deserialize proof, `verify_proof_with_prepared_inputs` |
| Metering biaya VK | `groth16/mod.rs:47-66` (`GROTH16_GAMMA_ABC_G1_ELEMENT_SCRIPT_UNITS = 250_000`) |
| Tag bukti | `zk_precompiles/tags.rs:9` → `Groth16 = 0x20`, `R0Succinct = 0x21` |
| Opcode pemicu | `crypto/txscript/src/opcodes/mod.rs:759` → `OpZkPrecompile<0xa6, 1>` |
| Biaya per tag | `tags.rs:31` → Groth16 `Gram(1000 * 140)` |
| Tag tak dikenal | `tags.rs:19` → `ZkIntegrityError::UnknownTag` |

### Urutan stack untuk opcode `0xa6`

1. public input ke-N … public input ke-1 (di-push terbalik)
2. jumlah public input (`i32`)
3. proof (Groth16 terkompresi)
4. verifying key (format `VerifyingKey<Bn254>` ark, terkompresi)
5. tag (`0x20`)

Opcode mem-pop tag dulu (`opcodes/mod.rs:761`), lalu `verify_zk` men-pop vk, proof, count, dan
public input (`zk_precompiles/mod.rs:33-40`). Berhasil → push `true`.

## 2. Covenant UTXO

| Opcode | Nomor | Lokasi |
|---|---|---|
| `OpInputCovenantId` | 0xcf | `opcodes/mod.rs:1318` |
| `OpCovInputIdx` | 0xd1 | `opcodes/mod.rs:1346` |
| `OpCovOutputIdx` | 0xd3 | `opcodes/mod.rs:1374` |
| `OpChainblockSeqCommit` | 0xd4 | `opcodes/mod.rs:1389` |
| `OpOutputCovenantId` | 0xd5 | `opcodes/mod.rs:1406` |
| `OpOutputAuthorizingInput` | 0xd6 | `opcodes/mod.rs:1421` |
| Cache konteks covenant O(1) | — | `crypto/txscript/src/covenants.rs:35-79` |

Artinya skrip vault bisa mengikat dirinya sendiri: covenant id yang sama di input dan output,
lalu memaksa output berikutnya tetap membayar skrip vault yang sama (`OpOutputCovenantId`).

## 3. Biner produksi di VPS

```
$ ssh -p 20158 root@109.123.235.168 \
  'ls -l /usr/local/bin/celeniumd-mainnet; strings … | grep -c "ZkIntegrity\|OpZkPrecompile"'
43058584 Nov 28 01:37
9        # simbol ZK
3        # simbol covenant
$ celeniumd --version
celeniumd 2.1.0
```

Simbol ada di biner, bukan hanya di source. Ini bukti statis; eksekusi skrip nyata di testnet
belum dilakukan (lihat §5).

## 4. Pemetaan ke SP1

- SP1 menghasilkan STARK; untuk diverifikasi di L1 ia dibungkus **Groth16** (`sp1-groth16`).
- Tag `0x20` di celeniumd memverifikasi Groth16 BN254 — **cocok langsung** dengan wrapper SP1.
- Tag `0x21` (RISC0) tidak dipakai; jangan campur dua sistem bukti.
- Konsekuensi: verifying key Groth16 milik SP1 (per circuit) disimpan di skrip covenant sebagai
  konstanta. Mengganti circuit = mengganti vault (skrip baru), bukan upgrade diam-diam.

## 5. Yang belum terbukti (jujur)

1. **Unit test Groth16 lulus di mesin ini** (bukan klaim):
   `cargo test -p celenium-txscript zk_precompiles` → **37 passed, 0 failed**, termasuk
   `verify_groth16_failure_matrix`, `verify_r0_succinct_p2sh_split_stack_verifies`, dan
   `verify_r0_succinct_binding_matrix`. Yang **belum**: eksekusi skrip `0xa6` di simnet/testnet
   lewat tx sungguhan.
2. **Tidak ada test vector SP1→Groth16 di repo**; perlu dibuat sendiri di Fase 2.
3. **Belum ada covenant yang diuji end-to-end** (butuh skrip + tx di simnet).
4. **Belum ada jalur alternatif bila `0xa6` dimatikan** oleh parameter jaringan; perlu cek
   `params` saat deploy vault.

## 6. Perintah pembuktian yang dipakai

```bash
cd ~/celenium-build
grep -rn "Groth16\|bn254" --include=*.rs . | grep -v target/
sed -n '752,775p' crypto/txscript/src/opcodes/mod.rs
sed -n '1,46p'  crypto/txscript/src/zk_precompiles/mod.rs
sed -n '1,35p'  crypto/txscript/src/zk_precompiles/tags.rs
grep -n "OpInputCovenantId\|OpCovOutputIdx\|OpChainblockSeqCommit" crypto/txscript/src/opcodes/mod.rs
cargo test -p celenium-txscript zk_precompiles
ssh -p 20158 root@109.123.235.168 'strings /usr/local/bin/celeniumd-mainnet | grep -c ZkIntegrity'
```

## 7. Langkah berikut (Fase 2)

1. Buat `zk-prover/` (workspace baru): `guest-l1-deposit`, `guest-l2-exit`, `host`, `verifier-abi`.
2. Guest 1 membuktikan: header L1 (rafflesiaHash) + depth ≥ 6 + output-0 ke skrip vault +
   payload `CELVM|1|1|chainId|amount|l2addr` — public values = hash header, txid, amount, addr.
3. Guest 2 membuktikan: MPT proof `ExitRequested` terhadap `stateRoot` blok L2 yang di-anchor.
4. Verifying key Groth16 SP1 → konstanta covenant L1 + `SP1Verifier` di L2.
5. Uji: bukti valid diterima, bukti palsu/arity salah ditolak (`ZkIntegrity`), biaya
   `140.000` script units terukur.
