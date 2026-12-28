# CeleniumBridge — CEN sebagai koin gas native di L2 (canonical bridge)

Jembatan L1 (UTXO + payload `CELVM`) ↔ L2 (EVM). **Tidak ada token wCEN**: CEN di L2
adalah koin native, sama seperti ETH di OP Mainnet — saldo hasil deposit langsung
dipakai untuk bayar gas, dan keluar ditempuh dengan mengirim native kembali ke pool.

Invariant supply: `poolBalance() + totalLocked == dana pool saat deploy` (CEN tidak
bisa dicetak di L2; setiap unit yang beredar berasal dari dana yang di-mirror).

## 1. Alur

| Arah | Aksi L1 | Aksi L2 |
| --- | --- | --- |
| Deposit | TX UTXO ber-payload `CELVM` (amount, alamat L2) | relayer panggil `deposit(txid,to,amount,nonce)` → pool kirim **native CEN** ke `to` |
| Exit | relayer bayar CEN dari UTXO-nya | pengguna panggil `requestExit(amount,l1Addr)` + kirim `value=amount` → `ExitRequested` |

Replay aman: `processedL1Tx[txid]`. Batas: `maxPerDeposit`, `totalCap`. Darurat:
`paused`, `setRelayer`. Kepemilikan: 2 langkah (`transferOwnership` → `acceptOwnership`).

## 2. Deploy

```bash
solc --bin --abi --optimize --optimize-runs 500 -o out --overwrite CeleniumBridge.sol
DEPLOYER_KEY=0x... FUND_AMOUNT=<wei> ./deploy-bridge.sh <rpc> <relayer> [maxPerDeposit] [totalCap] [owner] [newOwner]
```

`FUND_AMOUNT` = isi pool saat deploy (default `totalCap`). Skrip mencetak
`relayer/maxPerDeposit/totalCap/poolBalance/owner` lalu menulis `.bridge-address`.
Args ctor di-encode manual (`cast abi-encode`) karena `cast send --create <bin> <args>`
salah menebak ABI → revert tanpa data.

## 3. Uji adversarial

```bash
./audit.sh <rpc>     # 11 cek: akses, replay, batas, exit-mismatch, pause, invariant
```

Terakhir: **11/11 PASS** di anvil lokal (1337) dan devnet VPS (13370).

## 4. Jalankan relayer

```bash
CELENIUM_WRPC=ws://127.0.0.1:27110 \
EVM_RPC=http://127.0.0.1:8545 \
BRIDGE_ADDRESS=0x... \
L2_CHAIN_ID=13370 \
RELAYER_EVM_KEY=0x<32 byte> \
L1_CONFIRM_DEPTH=6 \
RELAYER_STATE=/opt/celenium-l2/relayer-state.json \
./celenium-evm-relayer run
```

Subcommand: `scan`, `run`, `exits [from_block]`, `build-tx`, `demo`, `evm-selftest`.

## 5. Node L1 butuh wRPC

`--rpclisten` bawaan = gRPC h2c (bukan JSON-RPC). Tambah drop-in:

```ini
# /etc/systemd/system/celeniumd-mainnet.service.d/wrpc.conf
[Service]
ExecStart=
ExecStart=<cmd lama> --rpclisten-borsh=127.0.0.1:27110
```

## 6. Devnet L2 persisten

Unit `celenium-l2-anvil`: `--chain-id 13370 --block-time 2 --state /var/lib/celenium-l2/state.json --state-interval 5`.
State bertahan setelah `systemctl restart` (kontrak + saldo native terverifikasi).

## 7. Jebakan yang sudah ditutup

| Gejala | Sebab | Status |
| --- | --- | --- |
| `WebSocket is not connected` | `block_async_connect: false` | diperbaiki: `true` |
| panic `Slice must have the length of Hash` | state kosong | validasi 32 byte → `Err` |
| `chain id L2 X != config 1337` | guard sengaja | set `L2_CHAIN_ID` |
| deploy revert tanpa data | cast menebak ctor | encode manual |
| `Out of gas ... allowance: 200` di audit | saldo uji 5000 wei < biaya | pakai 5e8 wei |
| `cast` tidak ada di VPS | foundry di `/root/.foundry/bin` | `CAST=$(command -v cast)` |

## 8. Belum selesai

- Kunci relayer masih hot key di env (`RELAYER_EVM_KEY`) — butuh vault/multisig.
- Payout `exits` baru dibangun + ditandatangani, belum di-broadcast ke L1 mainnet.
- Belum ada client L2 produksi: devnet anvil belum menyatakan native "CEN" di level protokol
  (butuh fork client dengan chain spec sendiri); ekonomi + gas-nya sudah native.
- Belum audit pihak ketiga / fuzz Forge.
