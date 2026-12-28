# celeniumd

**Node Celenium lengkap — L1 + L2 + mining dalam satu paket.** Seperti `kaspad`
untuk Kaspa, tetapi untuk Celenium: satu bundel berisi node L1 `celeniumd`,
node L2 EVM (`reth`, chain 13371), follower L2, dan stratum/miner CPU untuk
menambang.

- **L1** — `celeniumd` (mainnet; P2P 26111, seed `109.123.235.168:30026`)
- **L2** — `reth`, chain 13371, mulai dari snapshot (RPC 8545, engine 8551)
- **follower L2** — `follow-l2.py` menarik tiap blok baru dari RPC publik
  `https://celenium.web.id/rpc`, memvalidasinya (`newPayloadV3` → `VALID`) lalu
  memindahkan forkchoice node L2 lokal. L2 inilah tempat kontrak jembatan
  CEN L1 ↔ L2 berada — satu rangkaian dengan alur mining (stratum → L1 →
  relayer → kontrak bridge L2).
- **mining** — `stratum-bridge` + CPU miner internal; stratum lokal `:5556`
  menerima worker lokal, reward masuk ke alamat yang Anda berikan.

Setiap penambang wajib menjalankan node ini — tanpa node, Anda memvalidasi
blok orang lain tanpa memeriksa apa pun.

## Unduh (rilis)

Rilis siap pakai (Linux x86_64 / WSL2) ada di halaman **Releases** repo ini:
<https://github.com/celeniumcore/celeniumd/releases/latest>

- `celeniumd-2.1.0-linux-x64.tar.gz` — berisi binary L1, `reth` L2,
  `stratum-bridge`, genesis L2, dan skrip CLI `celeniumd`
- `.sha256` — checksum SHA-256 arsip

```bash
tar -xzf celeniumd-2.1.0-linux-x64.tar.gz
cd celeniumd-2.1.0-linux-x64
./celeniumd init               # unduh snapshot L2 (~50 MB), sekali saja
./celeniumd start
./celeniumd mine cen69:q...    # alamat reward Anda; opsi: [threads CPU]
./celeniumd status
```

## Isi repo

Repo ini berisi sumber bundel `celeniumd`:

- `celeniumd` — CLI (init/start/mine/stop/status/logs/version)
- `l2/genesis-prod.json` — genesis chain 13371
- `l2/follow-l2.py` — follower L2
- `pack.sh` — pembuat arsip `dist/celeniumd-<versi>-linux-x64.tar.gz`
- `VERSION`, `README.md`, `LICENSE`

Binary L1 (`celeniumd`), L2 (`reth`), dan `stratum-bridge` diambil dari build
Celenium lalu dipaketkan oleh `pack.sh`; binary tidak disimpan di git, melainkan
dilampirkan di Releases.

## Syarat

- Linux x86_64 atau WSL2 (Ubuntu), RAM ≥ 4 GB, disk kosong ≥ 20 GB
- `python3` dan `curl` tersedia

## Perintah

- `./celeniumd init` — siapkan data + unduh snapshot L2
- `./celeniumd start` — jalankan L1, L2, follower
- `./celeniumd mine <alamat cen69:...> [threads]` — jalankan stratum + CPU miner
- `./celeniumd stop` — hentikan semuanya (termasuk miner)
- `./celeniumd restart`
- `./celeniumd status` — cek L1, L2, follower, mining
- `./celeniumd logs [l1|l2|follow|mine]`
- `./celeniumd version`

`init` membuat `~/.celeniumd/` — `l1/` (data L1), `l2/` (data L2 + jwt),
`mining/` (config stratum), `logs/`. Node L1 sync dari seed; pantau di
`./celeniumd logs l1`. Node L2 mulai dari blok snapshot, follower mengejar
blok yang lebih baru.

`mine` bisa dijalankan segera setelah `start` (tidak menunggu L1 sinkron penuh).
Miner CPU internal memakai `threads` thread (default 1). Worker lain di mesin
yang sama dapat menambang lewat stratum `127.0.0.1:5556`.

## Port default (bisa dioverride lewat env)

- L1 RPC `127.0.0.1:26110`, P2P `0.0.0.0:26111`, wRPC borsh `127.0.0.1:27110`
- L2 RPC `127.0.0.1:8545`, engine `127.0.0.1:8551`, P2P `30303`, metrics `9009`
- Stratum mining `0.0.0.0:5556`, dashboard `:3032`, prometheus `:2115`

Env: `CELENIUMD_HOME` (alias lama `CELENIUM_NODE_HOME`), `L1_RPC_PORT`,
`L1_P2P_PORT`, `L1_BORSH_PORT`, `L2_RPC_PORT`, `L2_ENGINE_PORT`, `L2_P2P_PORT`,
`L2_METRICS_PORT`, `L1_SEED`, `L2_FOLLOW_SRC`, `SNAPSHOT_URL`, `MINING_PORT`,
`MINING_THREADS`, `MINING_DASH_PORT`, `MINING_PROM_PORT`.

## Autostart dengan systemd (opsional)

Sesuaikan path; simpan sebagai `/etc/systemd/system/celeniumd.service`:

```ini
[Unit]
Description=Celenium Node celeniumd (L1 + L2 + mining)
After=network-online.target

[Service]
Type=forking
User=<user-anda>
ExecStart=/opt/celeniumd/celeniumd start
ExecStop=/opt/celeniumd/celeniumd stop
RemainAfterExit=yes

[Install]
WantedBy=multi-user.target
```

## Catatan

- Snapshot L2 berasal dari node sekunder WSL; node L2 tidak perlu P2P karena
  tiap blok baru divalidasi ulang lewat engine API.
- Kalau follower berhenti, jalankan `./celeniumd start` lagi (idempotent).
- Node L1 mainnet penuh butuh waktu untuk sync dari genesis — biarkan jalan.
- Mining hanya lewat node lokal: `mine` menunjuk stratum-bridge ke
  `127.0.0.1:26110`; tidak ada koneksi ke pool luar.

## Lisensi

ISC — lihat `LICENSE` (turunan dari Kaspa / rusty-kaspa).
