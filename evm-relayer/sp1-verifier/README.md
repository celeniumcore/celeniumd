# SP1 Groth16 verifier check (v6.1.0)

Verifikasi EVM untuk proof Groth16 yang dihasilkan `zk-host`/`guest-l1-deposit` di VPS
(29 Des 2026, 20:44 UTC). Kontrak disalin apa adanya dari
`succinctlabs/sp1-contracts` branch `main`, folder `contracts/src/v6.1.0/`:

- `src/ISP1Verifier.sol`
- `src/v6.1.0/SP1VerifierGroth16.sol`
- `src/v6.1.0/Groth16Verifier.sol`

## Hasil

- `proof.bin`: 356 byte, SHA-256 `f86c0a7b9639b43d30071143248c17a5687b5db491cb346e9086241a46e01097`
- `public_values.bin`: 108 byte, SHA-256 `56aa8c5e89f13d88a537956534807e07527780498e10eb4627cdc0130b5a0646`
- `vkey_hash.txt`: `0x00cb6afba4879e2024f4114338cd17ccae616022f054f459cd1e999589ec6074`
- Test: `forge test -vv` → **3 passed** (`test_verifyFixtureProof`,
  `test_rejectTamperedPublicValues`, `test_rejectWrongVkey`); gas verifikasi ±228k.

Jalankan ulang:

```bash
cd ~/celeniumd-fullnode/evm-relayer/sp1-verifier
~/.foundry/bin/forge test -vv
```

## Batas jujur — BELUM trustless

Ini membuktikan **pipeline proof + verifier on-chain bekerja** untuk proof yang ada.
Guest `guest-l1-deposit` masih menerima input fixture dari host:

- `chain_id = 13370`, `amount = 5_000_000`, `l2_address = 0x0707…0707`
- `l1_txid = 3ee945caccfd041caad855b41968a6259242dd9c53cfe2fc21b898f83b2b1c71`
- `l1_block_hash = 0x1111…1111`, `confirmations = 6`

Guest belum memverifikasi header L1/kHeavyHash, belum memverifikasi transaksi ada di blok
yang di-commit (`header_committed` masih placeholder), dan belum mengikat `l1_block_hash`
ke chain L1 nyata. Karena itu proof ini **tidak boleh** dipakai untuk payout/deposit
produksi. Langkah trustless berikutnya: ganti placeholder dengan verifikasi header/inclusion
yang nyata di guest, lalu uji proof terhadap data L1 mainnet.
