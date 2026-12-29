# Fase A / Fase C — catatan desain & status (29 Des 2026)

## Definisi (dari `trust-root.md`)

- **Fase A** — `deposit()` memverifikasi bukti L1 (SPV-light: header + Merkle proof), bukan sekadar
  percaya relayer.
- **Fase B** — pemisahan peran kunci (sequencer ≠ payout ≠ owner): **SELESAI** — CeleniumBridgeV3
  `0xbAd110…3483` deposit 2-dari-2 (relayer + signer EIP-712), owner terpisah.
- **Fase C** — payout L2→L1 hanya untuk exit yang ada di state root L2 yang sudah di-anchor.

## Temuan teknis (29 Des): verifikasi PoW L1 di Solidity tidak praktis

- PoW Celenium: `pow = heavy_hash(matrix, PowHash(pre_pow_hash, timestamp, nonce))`
  (`consensus/pow/src/lib.rs`).
- `Matrix::generate(pre_pow_hash)` menarik matriks 64×64 dari xoshiro256++ berulang sampai
  `rank == 64`; rank dihitung Gaussian elimination `f64` (EPS 1e-9) — `consensus/pow/src/matrix.rs`.
  Emulasi f64 + eliminasi 64×64 di EVM tidak layak secara gas.
- Header L1 = blockDAG (GHOSTDAG): butuh DAA + blue work + selected-parent chain. Light client
  penuh di Solidity = proyek tersendiri, bukan pekerjaan satu kontrak.

## Jalur yang dipakai: bukti SP1 (zkVM)

- `zk-prover/zk-core` — logika validasi deposit (`PublicValues::encode` 108 byte): 5/5 tes.
- `zk-prover/guest-l1-deposit` — ELF zkVM sudah ada.
- `evm-relayer/contracts/zk/CeleniumBridgeV2.sol` — `depositWithProof` + `ISP1Verifier`
  (`forge test` 7/7 lokal; belum deploy, belum ada SP1Verifier asli).
- **Blocker**: Groth16 proving butuh memori besar. 29 Des percobaan di WSL (5,9 GB RAM + 31 GB
  swap) → proses mati tanpa output, log 0 byte, WSL reboot. Butuh mesin ≥16–32 GB RAM (atau
  network prover SP1).

## Fase C (belum mulai)

Payout L1 saat ini = tx UTXO yang ditandatangani relayer (+ covenant pool P2SH `c29e3c49`).
Syarat "exit ada di state root L2 yang di-anchor" butuh salah satu:

1. covenant L1 yang memverifikasi bukti ZK atas state root L2 yang ter-anchor, atau
2. jalur payout yang memverifikasi anchor L2 langsung di L1.

Belum ada implementasi; tergantung pipeline ZK yang sama dengan Fase A.
