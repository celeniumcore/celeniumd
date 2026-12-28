# Trust root EVM bridge — audit & rencana fase (14 Des 2026)

Status: dokumentasi keputusan. Kontrak aktif: `0x22aa0338a34885Cf7906ED95613B03AfE31a99A9` (chainId 13371).

## Model kepercayaan saat ini
Canonical bridge, CEN native L2, tanpa wCEN/zk. Satu entitas (operator) memegang:
- Kunci relayer EVM L2 (`RELAYER_EVM_KEY`) — satu-satunya yang bisa memanggil `deposit()`.
- Kunci L1 (alamat `cen69:qpgwpcm6…`) — penerima dana deposit L1 & penandatangan payout.
- Kunci owner kontrak (`0xE4FA7CB8D41c…`) — dua-tahap + timelock 2 hari untuk rotasi relayer.

## Guard yang SUDAH terverifikasi (14 Des, dengan baris)
| Vektor | Guard | Lokasi |
|---|---|---|
| Cetak saldo L2 dari udara | `deposit()` access-controlled `onlyRelayer` | `CeleniumBridge.sol:83-85` |
| Deposit dari tx L1 fiktif | relayer hanya proses output ke `BRIDGE_L1_ADDRESS` (script-check) | `relayer.rs`, env `BRIDGE_L1_ADDRESS` |
| Payout ke alamat L1 tidak valid | `l1_dest_from_bytes` validasi; invalid → skip | `main.rs:307` |
| Dobel-bayar exit | write-ahead `pending_exits` sebelum broadcast + `paid_exits` | `main.rs:324` |
| Reentrancy / replay | CEI + nonReentrant; txid L1 dedupe | kontrak |
| Rotasi relayer curang | two-step + timelock 2 hari; ownership two-step | kontrak |
| Exit mustahil dibayar menggantung | `MIN_EXIT = 5e16` (≥ floor storage mass) | kontrak |

## Risiko yang TERSISA (mengapa bukan mainnet-ready)
1. **Centralisasi sequencer/relayer key**: pemegang `RELAYER_EVM_KEY` bisa (a) mengkredit siapa pun via `deposit()`, dan (b) relayer adalah satu-satunya penanda utama. Guard di atas membatasi, tidak menghapus.
2. **Covenant pool TIDAK menyelesaikan ini**: covenant hanya mengikat *tujuan* payout. Pengunci menandatangani lock & spend; penyerang dengan kunci membuat pool baru ke alamatnya. Verdict: jangan paksa (anti-slop).
3. **Payout L2→L1 tanpa bukti konsensus L2**: relayer membayar berdasarkan event, bukan bukti yang diverifikasi kontrak.
4. Dana ±0,41 CEN di kontrak lama (`0x0494`, `0xdD1B`) tanpa jalur penarikan — keputusan owner (g2a).

## Rencana fase (urutan usulan, non-prod dulu)
### Fase A — verifikasi bukti L1 di kontrak (SPV-light)
- Kontrak menyimpan header L1 terawal + difficulty; `deposit()` memvalidasi bukti bahwa tx L1 ada di blok yang anchored (Merkle + header chain kerja PoW). Menghapus "relayer bisa kredit tanpa dana L1 asli".
- Di sisi relayer: kirim bukti header+Merkle bersama deposit.

### Fase B — pemisahan peran kunci (defense-in-depth)
- Kunci sequencer (anchor L2) ≠ kunci payout L1 ≠ kunci owner. Role di kontrak: `sequencer` vs `payoutSigner`.
- Rotasi tetap two-step + timelock; batas nilai dan `pause` peran.

### Fase C — verifikasi payout oleh konsensus L2
- Payout L2→L1 hanya untuk exit yang ada di blok L2 yang sudah di-anchor (state root yang di-anchor memuat exit id + dest). Relayar payout = bukti per exit dari state yang di-anchor.

### Prasyarat eksternal (tidak bisa ditutup kode saja)
- Validator/sequencer kedua (g4a) · audit pihak ketiga (g4b) · explorer penuh (g4c).

## Verdict (14 Des 2026)
Selama Fase A–C belum diimplementasi AND diverifikasi di testnet + audited, EVM = **public testnet yang sehat**, bukan mainnet. Jangan klaim sebaliknya di readiness.html.
