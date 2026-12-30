//! Loop relayer: L1 (payload UTXO) -> L2 (kontrak jembatan EVM).

use crate::evm::{EvmRpc, EvmTx, NonceManager, address_from_key, bump_fee, deposit_calldata};
use crate::l1::{FoundDeposit, L1, hash_from_str};
use crate::payload::Deposit;
use celenium_hashes::Hash;
use std::io::Write;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct Config {
    pub wrpc: String,
    pub evm_rpc: String,
    pub evm_key: [u8; 32],
    /// Kunci kedua (EIP-712 signer) lokal; None = pakai SIGNER_URL atau mode V2.
    pub signer_evm_key: Option<[u8; 32]>,
    /// B-2: URL layanan signer terpisah (mis. http://127.0.0.1:18555/sign).
    pub signer_url: Option<String>,
    /// Token untuk header x-signer-token bila signer mewajibkannya.
    pub signer_token: Option<String>,
    pub bridge: [u8; 20],
    pub l2_chain_id: u64,
    pub state_path: String,
    pub poll_ms: u64,
    pub depth: usize,
    pub receipt_timeout_ms: u64,
    pub max_deposit: u64,
    pub gas_limit: u64,
    pub max_fee: u64,
    pub tip: u64,
    /// Lama menunggu receipt sebelum tx yang sama dikirim ulang dengan fee lebih tinggi.
    pub rbf_after_ms: u64,
    /// Jumlah RBF maksimum per nonce (fee jadi 2^n × fee awal).
    pub max_bumps: u32,
    /// Skrip L1 milik bridge; deposit hanya sah bila output-0 membayar skrip ini.
    pub bridge_l1_script: Option<Vec<u8>>,
    /// Kirim Anchor (DA) tiap N blok L2 final; 0 = mati.
    pub anchor_every: u64,
    /// Berapa blok L2 di belakang tip yang dianggap final untuk di-anchor.
    pub anchor_confirmations: u64,
    /// Batas total nilai deposit (wei) dalam satu jendela waktu; 0 = nonaktif.
    pub deposit_window_limit_wei: u128,
    /// Panjang jendela rate-limit deposit dalam detik (default 86400).
    pub deposit_window_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingExit {
    pub id: u64,
    pub txid: String,
}

/// Satu anchor L2 yang sudah dikirim ke L1 (payload DA).
/// Dipakai Fase C-lite: payout exit hanya sah bila blok exit tercakup anchor
/// yang masih cocok dengan chain L2 canonik.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AnchorRecord {
    pub number: u64,
    pub hash: String,
    pub state_root: String,
    pub l1_txid: String,
    /// true setelah tx anchor terlihat di rantai L1 (accepted txid atau UTXO kembalian)
    #[serde(default)]
    pub l1_confirmed: bool,
    /// sink L1 saat anchor dikirim; dipakai memeriksa accepted txid di virtual chain
    #[serde(default)]
    pub l1_checkpoint: String,
}

/// Deposit L1 yang sudah dikreditkan di L2, beserta blok asal L1-nya.
/// Blok asal dipakai memeriksa ulang kanonikalisasi setelah reorg dalam (X-9).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProcessedDeposit {
    pub txid: String,
    pub block_hash: String,
    pub daa_score: u64,
    /// true = blok asal sudah tidak ada di selected chain L1; fail-closed sampai direkonsiliasi.
    #[serde(default)]
    pub orphaned: bool,
    /// true = operator sudah merekonsiliasi dampak orphan (bukan undo kredit; hanya buka gerbang).
    #[serde(default)]
    pub resolved: bool,
    /// Nilai deposit dalam wei L2; dipakai rate-limit jendela 24 jam relayer.
    #[serde(default)]
    pub amount_wei: u64,
    /// Waktu (detik UTC) deposit berhasil diteruskan ke L2; 0 = data lama/tidak diketahui.
    #[serde(default)]
    pub relayed_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// sink L1 yang sudah diproses (hex)
    pub last_sink: String,
    /// txid L2 terakhir yang terkirim
    pub processed: Vec<String>,
    /// catatan blok asal deposit untuk deteksi reorg L1 dalam (X-9)
    #[serde(default)]
    pub deposits: Vec<ProcessedDeposit>,
    /// exitId L2 yang payout L1-nya sudah dibayar (anti double-pay saat restart)
    #[serde(default)]
    pub paid_exits: Vec<u64>,
    /// Payout yang sudah dibangun tapi belum dipastikan masuk L1. Ditulis SEBELUM
    /// submit supaya crash tidak menghilangkan jejak: operator bisa cek txid ini di L1.
    #[serde(default)]
    pub pending_exits: Vec<PendingExit>,
    /// nomor blok L2 terakhir yang state root-nya sudah di-anchor ke L1
    #[serde(default)]
    pub last_anchor: u64,
    /// riwayat anchor (number, hash, stateRoot, txid L1) untuk gerbang payout exit
    #[serde(default)]
    pub anchors: Vec<AnchorRecord>,
    /// kursor rotasi pemeriksaan kanonik deposit (indeks kecil, dipersist di meta)
    #[serde(default)]
    pub reorg_check_cursor: usize,
    /// versi baris state untuk optimistic concurrency: save menolak snapshot basi
    /// (mis. dua penulis tanpa lock) supaya paid_exits/processed tidak terhapus.
    #[serde(default)]
    pub version: i64,
}

impl State {
    /// Deposit yang bloknya orphan dan belum direkonsiliasi operator.
    pub fn unresolved_orphans(&self) -> Vec<&ProcessedDeposit> {
        self.deposits.iter().filter(|d| d.orphaned && !d.resolved).collect()
    }

    pub fn has_unresolved_orphans(&self) -> bool {
        self.deposits.iter().any(|d| d.orphaned && !d.resolved)
    }

    /// Catat deposit sukses beserta blok asal L1. Idempoten per txid.
    pub fn record_deposit(&mut self, txid: &str, block_hash: &str, daa_score: u64) {
        self.record_deposit_at(txid, block_hash, daa_score, 0, 0);
    }

    /// Catat deposit sukses beserta nilai dan waktu relay untuk rate-limit.
    /// Data lama tanpa nilai/waktu tetap dimuat dengan default 0 (tidak dihitung).
    pub fn record_deposit_at(
        &mut self,
        txid: &str,
        block_hash: &str,
        daa_score: u64,
        amount_wei: u64,
        relayed_at: u64,
    ) {
        if let Some(d) = self.deposits.iter_mut().find(|d| d.txid == txid) {
            if d.block_hash.is_empty() {
                d.block_hash = block_hash.to_string();
                d.daa_score = daa_score;
            }
            if d.amount_wei == 0 && amount_wei > 0 {
                d.amount_wei = amount_wei;
                d.relayed_at = relayed_at;
            }
            return;
        }
        self.deposits.push(ProcessedDeposit {
            txid: txid.to_string(),
            block_hash: block_hash.to_string(),
            daa_score,
            orphaned: false,
            resolved: false,
            amount_wei,
            relayed_at,
        });
    }

    /// Total nilai deposit yang diteruskan dalam `window_secs` terakhir (cutoff inklusif).
    pub fn window_outflow_at(&self, now: u64, window_secs: u64) -> u128 {
        if window_secs == 0 {
            return 0;
        }
        let cutoff = now.saturating_sub(window_secs);
        self.deposits
            .iter()
            .filter(|d| d.relayed_at > cutoff && d.amount_wei > 0)
            .map(|d| d.amount_wei as u128)
            .sum()
    }

    /// Apakah deposit baru melampaui jendela rate-limit. `limit_wei == 0` = nonaktif.
    pub fn window_allows(&self, now: u64, window_secs: u64, limit_wei: u128, amount_wei: u128) -> bool {
        limit_wei == 0 || self.window_outflow_at(now, window_secs).saturating_add(amount_wei) <= limit_wei
    }

    /// Tandai deposit orphan; kembalikan jumlah yang baru ditandai.
    pub fn mark_orphans(&mut self, txids: &[String]) -> usize {
        let mut n = 0;
        for txid in txids {
            if let Some(d) = self.deposits.iter_mut().find(|d| d.txid == *txid && !d.orphaned) {
                d.orphaned = true;
                n += 1;
            }
        }
        n
    }
}

/// Anchor paling dekat yang mencakup `exit_block` (number >= exit_block).
/// None = exit belum ter-anchor -> payout harus ditunda.
pub fn anchor_for_exit(anchors: &[AnchorRecord], exit_block: u64) -> Option<&AnchorRecord> {
    anchors.iter().filter(|a| a.number >= exit_block && a.l1_confirmed).min_by_key(|a| a.number)
}

impl State {
    /// Muat state dari SQLite. Error DB TIDAK boleh ditelan: snapshot kosong yang
    /// di-save akan menghapus paid_exits/processed -> risiko dobel bayar & deposit macet.
    /// Pemanggil wajib berhenti / coba lagi, bukan menimpa DB.
    pub fn load(path: &str) -> Result<Self, String> {
        let mut st = Self::try_load(path).map_err(|e| format!("state db {path}: {e}"))?;
        // Migrasi sekali dari state JSON lama, supaya sink/paid_exits tidak hilang saat
        // pindah ke SQLite (rescan ulang dari pruning point = biaya besar dan risiko dobel).
        if st.last_sink.is_empty() {
            if let Ok(legacy) = std::env::var("RELAYER_STATE_JSON") {
                if let Ok(s) = std::fs::read_to_string(&legacy) {
                    if let Ok(old) = serde_json::from_str::<State>(&s) {
                        println!("migrasi state dari {legacy}");
                        st = old;
                        if let Err(e) = st.save(path) {
                            return Err(format!("migrasi state gagal disimpan: {e}"));
                        }
                    }
                }
            }
        }
        Ok(st)
    }

    fn try_load(path: &str) -> Result<Self, String> {
        let c = open_db(path)?;
        let mut st = State::default();
        let mut q = c.prepare("SELECT k, v FROM meta").map_err(|e| e.to_string())?;
        let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(|e| e.to_string())?;
        for row in rows {
            let (k, v) = row.map_err(|e| e.to_string())?;
            match k.as_str() {
                "last_sink" => st.last_sink = v,
                "last_anchor" => st.last_anchor = v.parse().unwrap_or(0),
                "reorg_check_cursor" => st.reorg_check_cursor = v.parse().unwrap_or(0),
                "state_version" => st.version = v.parse().unwrap_or(0),
                _ => {}
            }
        }
        st.processed = collect_strings(&c, "SELECT txid FROM processed")?;
        let mut q = c
            .prepare("SELECT txid, block_hash, daa_score, orphaned, resolved, amount_wei, relayed_at FROM processed_deposits")
            .map_err(|e| e.to_string())?;
        let rows = q
            .query_map([], |r| {
                Ok(ProcessedDeposit {
                    txid: r.get(0)?,
                    block_hash: r.get(1)?,
                    daa_score: r.get::<_, i64>(2)? as u64,
                    orphaned: r.get::<_, i64>(3)? != 0,
                    resolved: r.get::<_, i64>(4)? != 0,
                    amount_wei: r.get::<_, i64>(5)? as u64,
                    relayed_at: r.get::<_, i64>(6)? as u64,
                })
            })
            .map_err(|e| e.to_string())?;
        st.deposits = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        st.paid_exits = collect_u64(&c, "SELECT id FROM paid_exits")?;
        let mut q = c.prepare("SELECT id, txid FROM pending_exits").map_err(|e| e.to_string())?;
        let rows =
            q.query_map([], |r| Ok(PendingExit { id: r.get::<_, i64>(0)? as u64, txid: r.get(1)? })).map_err(|e| e.to_string())?;
        st.pending_exits = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        let mut q = c.prepare("SELECT number, hash, state_root, l1_txid, l1_confirmed, l1_checkpoint FROM anchors ORDER BY number").map_err(|e| e.to_string())?;
        let rows = q
            .query_map([], |r| {
                Ok(AnchorRecord {
                    number: r.get::<_, i64>(0)? as u64,
                    hash: r.get(1)?,
                    state_root: r.get(2)?,
                    l1_txid: r.get(3)?,
                    l1_confirmed: r.get::<_, i64>(4)? != 0,
                    l1_checkpoint: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        st.anchors = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        Ok(st)
    }

    pub fn save(&mut self, path: &str) -> Result<(), String> {
        let mut c = open_db(path)?;
        let tx = c.transaction().map_err(|e| e.to_string())?;
        // Cek versi di dalam transaksi tulis: penulis lain yang tidak memakai lock
        // (atau snapshot lama) tidak boleh menimpa state yang lebih baru.
        let current: i64 = tx
            .query_row("SELECT v FROM meta WHERE k = 'state_version'", [], |r| r.get::<_, String>(0))
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if current != self.version {
            return Err(format!(
                "state basi: versi DB {current} != versi dimuat {} — muat ulang state sebelum save",
                self.version
            ));
        }
        tx.execute("DELETE FROM processed", []).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM processed_deposits", []).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM paid_exits", []).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM pending_exits", []).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM anchors", []).map_err(|e| e.to_string())?;
        for p in &self.processed {
            tx.execute("INSERT OR IGNORE INTO processed(txid) VALUES (?1)", [p]).map_err(|e| e.to_string())?;
        }
        for d in &self.deposits {
            tx.execute(
                "INSERT OR REPLACE INTO processed_deposits(txid, block_hash, daa_score, orphaned, resolved, amount_wei, relayed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![d.txid, d.block_hash, d.daa_score as i64, d.orphaned as i64, d.resolved as i64, d.amount_wei as i64, d.relayed_at as i64],
            )
            .map_err(|e| e.to_string())?;
        }
        for id in &self.paid_exits {
            tx.execute("INSERT OR IGNORE INTO paid_exits(id) VALUES (?1)", [*id as i64]).map_err(|e| e.to_string())?;
        }
        for p in &self.pending_exits {
            tx.execute("INSERT OR REPLACE INTO pending_exits(id, txid) VALUES (?1, ?2)", rusqlite::params![p.id as i64, p.txid])
                .map_err(|e| e.to_string())?;
        }
        for a in &self.anchors {
            tx.execute(
                "INSERT OR REPLACE INTO anchors(number, hash, state_root, l1_txid, l1_confirmed, l1_checkpoint) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![a.number as i64, a.hash, a.state_root, a.l1_txid, a.l1_confirmed as i64, a.l1_checkpoint],
            )
            .map_err(|e| e.to_string())?;
        }
        for (k, v) in [
            ("last_sink", self.last_sink.clone()),
            ("last_anchor", self.last_anchor.to_string()),
            ("reorg_check_cursor", self.reorg_check_cursor.to_string()),
            ("state_version", (self.version + 1).to_string()),
        ] {
            tx.execute("INSERT INTO meta(k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v", rusqlite::params![k, v])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.version += 1;
        Ok(())
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta(k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS processed(txid TEXT PRIMARY KEY);
CREATE TABLE IF NOT EXISTS processed_deposits(txid TEXT PRIMARY KEY, block_hash TEXT NOT NULL, daa_score INTEGER NOT NULL, orphaned INTEGER NOT NULL DEFAULT 0, resolved INTEGER NOT NULL DEFAULT 0, amount_wei INTEGER NOT NULL DEFAULT 0, relayed_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS paid_exits(id INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS pending_exits(id INTEGER PRIMARY KEY, txid TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS anchors(number INTEGER PRIMARY KEY, hash TEXT NOT NULL, state_root TEXT NOT NULL, l1_txid TEXT NOT NULL, l1_confirmed INTEGER NOT NULL DEFAULT 0, l1_checkpoint TEXT NOT NULL DEFAULT '');
";
fn open_db(path: &str) -> Result<rusqlite::Connection, String> {
    let c = rusqlite::Connection::open(path).map_err(|e| format!("buka {path}: {e}"))?;
    // WAL + synchronous FULL: commit baru dianggap sah setelah fsync. VPS mati mendadak
    // tidak boleh menghapus paid_exits (dobel bayar) atau pending_exits (jejak payout).
    c.pragma_update(None, "journal_mode", "WAL").map_err(|e| e.to_string())?;
    c.pragma_update(None, "synchronous", "FULL").map_err(|e| e.to_string())?;
    c.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
    // Migrasi DB lama: tabel `anchors` sudah ada tanpa kolom l1_confirmed.
    let has_confirmed: bool = c
        .prepare("PRAGMA table_info(anchors)")
        .and_then(|mut q| {
            let rows = q.query_map([], |r| r.get::<_, String>(1))?;
            let mut found = false;
            for name in rows.flatten() {
                if name == "l1_confirmed" {
                    found = true;
                }
            }
            Ok(found)
        })
        .unwrap_or(false);
    if !has_confirmed {
        c.execute("ALTER TABLE anchors ADD COLUMN l1_confirmed INTEGER NOT NULL DEFAULT 0", [])
            .map_err(|e| e.to_string())?;
    }
    let has_checkpoint: bool = c
        .prepare("PRAGMA table_info(anchors)")
        .and_then(|mut q| {
            let rows = q.query_map([], |r| r.get::<_, String>(1))?;
            let mut found = false;
            for name in rows.flatten() {
                if name == "l1_checkpoint" {
                    found = true;
                }
            }
            Ok(found)
        })
        .unwrap_or(false);
    if !has_checkpoint {
        c.execute("ALTER TABLE anchors ADD COLUMN l1_checkpoint TEXT NOT NULL DEFAULT ''", [])
            .map_err(|e| e.to_string())?;
    }
    for (col, ddl) in [
        ("amount_wei", "ALTER TABLE processed_deposits ADD COLUMN amount_wei INTEGER NOT NULL DEFAULT 0"),
        ("relayed_at", "ALTER TABLE processed_deposits ADD COLUMN relayed_at INTEGER NOT NULL DEFAULT 0"),
    ] {
        let has_col: bool = c
            .prepare("PRAGMA table_info(processed_deposits)")
            .and_then(|mut q| {
                let rows = q.query_map([], |r| r.get::<_, String>(1))?;
                let mut found = false;
                for name in rows.flatten() {
                    if name == col {
                        found = true;
                    }
                }
                Ok(found)
            })
            .unwrap_or(false);
        if !has_col {
            c.execute(ddl, []).map_err(|e| e.to_string())?;
        }
    }
    Ok(c)
}

/// Kunci eksklusif antar-proses untuk state DB: pemegang lock = satu-satunya penulis.
///
/// Kenapa: `State::save` menulis ulang seluruh tabel dari snapshot in-memory. CLI `exits`
/// dan loop `run` sama-sama memuat State; tanpa kunci, save dari snapshot lama menghapus
/// baris yang baru ditulis proses lain (paid_exits hilang -> risiko dobel bayar,
/// processed hilang -> deposit diulang dan macet di revert "replay").
pub struct StateLock {
    _file: std::fs::File,
}

pub fn lock_state(path: &str) -> Result<StateLock, String> {
    let lp = format!("{path}.lock");
    let file =
        std::fs::OpenOptions::new().create(true).write(true).open(&lp).map_err(|e| format!("buka lock {lp}: {e}"))?;
    // File::lock() = flock(LOCK_EX) blocking (Rust >= 1.89).
    file.lock().map_err(|e| format!("lock {lp}: {e}"))?;
    Ok(StateLock { _file: file })
}

/// X-10: hanya satu proses `run` (daemon) yang boleh hidup. Berbeda dengan `lock_state`
/// yang blocking untuk serialisasi CLI, lock ini non-blocking dan menolak instan kedua.
pub fn lock_singleton(path: &str) -> Result<StateLock, String> {
    let lp = format!("{path}.run.lock");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lp)
        .map_err(|e| format!("buka lock {lp}: {e}"))?;
    if let Err(e) = file.try_lock() {
        return Err(format!("instans relayer lain memegang {lp}: {e:?}"));
    }
    file.set_len(0).map_err(|e| format!("truncate lock {lp}: {e}"))?;
    writeln!(file, "{}", std::process::id()).map_err(|e| format!("tulis pid {lp}: {e}"))?;
    Ok(StateLock { _file: file })
}

fn collect_strings(c: &rusqlite::Connection, sql: &str) -> Result<Vec<String>, String> {
    let mut q = c.prepare(sql).map_err(|e| e.to_string())?;
    let rows = q.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    Ok(rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?)
}

fn collect_u64(c: &rusqlite::Connection, sql: &str) -> Result<Vec<u64>, String> {
    let mut q = c.prepare(sql).map_err(|e| e.to_string())?;
    let rows = q.query_map([], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())?;
    Ok(rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?.into_iter().map(|v| v as u64).collect())
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Proses satu deposit: kirim tx `deposit(...)` ke kontrak jembatan di L2.
/// Kalau tx belum masuk blok setelah `rbf_after_ms`, nonce yang sama ditandatangani
/// ulang dengan fee 2× (replace-by-fee) sampai `max_bumps` kali.
pub async fn relay_deposit(cfg: &Config, evm: &EvmRpc, l1_txid: &Hash, dep: &Deposit, nonce: u64) -> Result<String, String> {
    if dep.amount == 0 || dep.amount > cfg.max_deposit {
        return Err(format!("amount {} di luar batas (max {})", dep.amount, cfg.max_deposit));
    }
    let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).map_err(|e| e.to_string())?;
    // Skala satuan: payload L1 memakai pradha (1 CEN = 1e8), kontrak L2 memakai wei
    // (1 CEN = 1e18). Tanpa ×1e10, pengguna dikredit 1e10 kali lebih kecil (debu).
    let amount_wei =
        (dep.amount as u128).checked_mul(10_000_000_000).ok_or_else(|| "amount overflow saat konversi pradha→wei".to_string())?;
    if amount_wei > u64::MAX as u128 {
        return Err(format!("amount {amount_wei} wei melebihi uint64"));
    }
    let data = if let Some(url) = cfg.signer_url.as_deref() {
        // B-2: kunci signer tak ada di proses ini; minta tanda tangan ke layanan signer.
        let sig = crate::evm::remote_sign_deposit(
            url,
            cfg.signer_token.as_deref(),
            &l1_txid.as_bytes(),
            &dep.l2_address,
            amount_wei as u64,
            nonce,
        )
        .map_err(|e| format!("signer jauh: {e}"))?;
        crate::evm::deposit_calldata_v3(&l1_txid.as_bytes(), &dep.l2_address, amount_wei as u64, nonce, &sig)
    } else {
        match cfg.signer_evm_key {
            Some(sk_signer) => {
                let sks = secp256k1::SecretKey::from_slice(&sk_signer).map_err(|e| e.to_string())?;
                let digest = crate::evm::deposit_digest_v3(
                    cfg.l2_chain_id,
                    &cfg.bridge,
                    &l1_txid.as_bytes(),
                    &dep.l2_address,
                    amount_wei as u64,
                    nonce,
                );
                let sig = crate::evm::sign_digest(&sks, &digest);
                crate::evm::deposit_calldata_v3(&l1_txid.as_bytes(), &dep.l2_address, amount_wei as u64, nonce, &sig)
            }
            None => deposit_calldata(&l1_txid.as_bytes(), &dep.l2_address, amount_wei as u64, nonce),
        }
    };
    let (mut tip, mut max_fee) = evm.fee_suggest(cfg.tip, cfg.max_fee).await?;
    let mut txid = String::new();
    for bump in 0..=cfg.max_bumps {
        let tx = EvmTx {
            chain_id: cfg.l2_chain_id,
            nonce,
            max_priority_fee: tip,
            max_fee,
            gas_limit: cfg.gas_limit,
            to: cfg.bridge,
            value: [0u8; 32],
            data: data.clone(),
        };
        match evm.send_raw_tx(&tx.sign(&sk)).await {
            Ok(h) => txid = h,
            // tx yang sama sudah di mempool: itu bukan kegagalan, tunggu receipt yang lama.
            Err(e)
                if e.contains("already known")
                    || e.contains("known transaction")
                    || e.contains("replacement transaction underpriced") => {}
            Err(e) => return Err(format!("kirim tx (nonce {nonce}, bump {bump}) gagal: {e}")),
        }
        match evm.wait_receipt(&txid, cfg.rbf_after_ms).await {
            Ok(()) => return Ok(txid),
            Err(e) if e.contains("revert") => return Err(e),
            Err(e) => {
                if bump == cfg.max_bumps {
                    return Err(format!("{e} setelah {} RBF", cfg.max_bumps));
                }
                eprintln!("tx {txid} nyangkut {} ms -> RBF nonce {nonce} (bump {})", cfg.rbf_after_ms, bump + 1);
                let (t, m) = bump_fee(tip, max_fee);
                tip = t;
                max_fee = m;
            }
        }
    }
    Err(format!("tx nonce {nonce} tidak terkonfirmasi setelah {} RBF", cfg.max_bumps))
}

/// Batas blok per tick saat catch-up kursor (~0,4 dtk/blok lewat tunnel → ±60 dtk),
/// aman di bawah batas waktu 180 dtk. Sisa backlog dicicil tick berikutnya.
const CATCH_UP_CHUNK: usize = 150;

/// Bagian aman dari daftar blok rantai virtual: buang ekor `min_conf` blok yang belum
/// cukup dalam, lalu potong ke `chunk` blok supaya satu tick tetap cepat.
fn next_chunk(added: &[Hash], min_conf: usize, chunk: usize) -> &[Hash] {
    let safe = added.len().saturating_sub(min_conf);
    &added[..safe.min(chunk)]
}

/// Teruskan deposit yang ditemukan ke L2. Kembalikan (jumlah sukses, ada_gagal).
async fn relay_found(cfg: &Config, evm: &EvmRpc, found: Vec<FoundDeposit>, state: &mut State, nm: &NonceManager) -> (usize, bool) {
    let mut n = 0;
    let mut failed = false;
    for fd in found {
        let FoundDeposit { txid, block_hash, daa_score, deposit: dep } = fd;
        let key = hex::encode(txid.as_bytes());
        let block_key = hex::encode(block_hash.as_bytes());
        if state.processed.contains(&key) {
            state.record_deposit(&key, &block_key, daa_score);
            continue;
        }
        // Payload L1 membawa chain id tujuan; deposit untuk rantai lain tidak boleh dikreditkan
        // di sini (mencegah cross-chain replay bila kelak ada >1 L2 dengan bridge sama).
        if dep.l2_chain_id != cfg.l2_chain_id {
            eprintln!("deposit {key} diabaikan: l2_chain_id {} != rantai {}", dep.l2_chain_id, cfg.l2_chain_id);
            continue;
        }
        // State lokal bisa sudah memangkas txid lama (processed > 10.000); kontrak
        // adalah sumber kebenaran dedupe. Cek dulu supaya deposit yang pernah
        // dikreditkan tidak dikirim ulang hanya untuk revert "replay".
        if evm.processed_l1_tx(&cfg.bridge, &txid.as_bytes()).await.unwrap_or(false) {
            println!("deposit {key} sudah tercatat di kontrak — ditandai selesai");
            state.processed.push(key.clone());
            state.record_deposit(&key, &block_key, daa_score);
            continue;
        }
        // Rate-limit jendela 24 jam di relayer (pertahanan berlapis sebelum kontrak V5
        // yang belum terdanai). Deposit yang melampaui batas ditunda; kursor tidak maju
        // sehingga deposit dicoba lagi setelah jendela bergeser.
        let amount_wei_u128 = (dep.amount as u128).checked_mul(10_000_000_000);
        if let Some(amount_wei) = amount_wei_u128 {
            let now = unix_now();
            if !state.window_allows(now, cfg.deposit_window_secs, cfg.deposit_window_limit_wei, amount_wei) {
                eprintln!(
                    "deposit {key} ditunda: rate-limit 24 jam {}/{} wei terpakai",
                    state.window_outflow_at(now, cfg.deposit_window_secs),
                    cfg.deposit_window_limit_wei
                );
                failed = true;
                break;
            }
        }
        let nonce = match evm.alloc(nm).await {
            Ok(x) => x,
            Err(e) => {
                eprintln!("nonce L2 tidak terbaca: {e}");
                failed = true;
                break;
            }
        };
        match relay_deposit(cfg, evm, &txid, &dep, nonce).await {
            Ok(l2tx) => {
                println!(
                    "deposit {} -> L2 tx {l2tx} (addr 0x{}, amount {}, nonce {})",
                    key,
                    hex::encode(dep.l2_address),
                    dep.amount,
                    nonce
                );
                state.processed.push(key.clone());
                let amount_wei = amount_wei_u128.unwrap_or(0).min(u64::MAX as u128) as u64;
                state.record_deposit_at(&key, &block_key, daa_score, amount_wei, unix_now());
                n += 1;
            }
            Err(e) => {
                // Revert bisa berarti txid ini sudah pernah dikreditkan (state lokal hilang
                // setelah crash). Cek kontrak: kalau processedL1Tx true, anggap selesai supaya
                // kursor maju, bukan gagal berulang tiap tick.
                if e.contains("revert") && evm.processed_l1_tx(&cfg.bridge, &txid.as_bytes()).await.unwrap_or(false) {
                    println!("deposit {key} sudah tercatat di kontrak (replay) — ditandai selesai");
                    state.processed.push(key.clone());
                    state.record_deposit(&key, &block_key, daa_score);
                    n += 1;
                    continue;
                }
                eprintln!("deposit {} GAGAL: {e}", key);
                nm.invalidate(); // baca ulang pending dari node sebelum mencoba lagi
                failed = true;
                break;
            }
        }
        if state.processed.len() > 10_000 {
            state.processed.drain(..5_000);
        }
        if state.deposits.len() > 20_000 {
            let mut removed = 0usize;
            state.deposits.retain(|d| {
                if !d.orphaned && removed < 5_000 {
                    removed += 1;
                    false
                } else {
                    true
                }
            });
        }
    }
    (n, failed)
}

/// X-9: periksa ulang blok asal deposit yang sudah dikreditkan, satu batch kecil per tick.
/// Blok yang tidak lagi ada di selected chain L1 ditandai orphan; pemanggil wajib fail-closed.
/// Deposit lama tanpa catatan blok tidak bisa diverifikasi dan dibiarkan lewat.
pub async fn reconcile_processed_reorg(l1: &L1, state: &mut State) -> Result<usize, String> {
    reconcile_processed_reorg_limit(l1, state, 20).await
}

/// Versi CLI exits: periksa SEMUA deposit tercatat sebelum membuka gerbang payout,
/// supaya orphan yang belum tersentuh rotasi batch tetap menahan payout.
pub async fn reconcile_processed_reorg_all(l1: &L1, state: &mut State) -> Result<usize, String> {
    reconcile_processed_reorg_limit(l1, state, usize::MAX).await
}

async fn reconcile_processed_reorg_limit(l1: &L1, state: &mut State, limit: usize) -> Result<usize, String> {
    let total = state.deposits.len();
    if total == 0 {
        return Ok(0);
    }
    let start = state.reorg_check_cursor % total;
    let count = total.min(limit.max(1));
    let mut checks = Vec::new();
    for i in 0..count {
        let d = &state.deposits[(start + i) % total];
        if d.orphaned || d.block_hash.is_empty() {
            continue;
        }
        checks.push((d.txid.clone(), d.block_hash.clone(), d.daa_score));
    }
    let mut orphans = Vec::new();
    for (txid, block_hash, daa_score) in checks {
        let bh = match hash_from_str(&block_hash) {
            Ok(h) => h,
            Err(_) => continue,
        };
        match l1.block_canonical(bh).await {
            Ok(Some(false)) => {
                eprintln!(
                    "CRITICAL deposit {txid} berasal dari blok L1 {block_hash} (DAA {daa_score}) yang sudah ORPHAN — kredit L2 tidak bisa ditarik otomatis; relayer fail-closed"
                );
                orphans.push(txid);
            }
            Ok(_) => {}
            Err(e) => eprintln!("WARN cek kanonik deposit {txid}: {e}"),
        }
    }
    state.reorg_check_cursor = (start + count) % total;
    Ok(state.mark_orphans(&orphans))
}

/// Satu putaran: teruskan deposit L1 baru ke L2.
///
/// Jalur utama memakai `state.last_sink` sebagai kursor: ambil blok rantai virtual sejak
/// kursor, buang ekor `min_conf`, pindai maks `CATCH_UP_CHUNK` blok. Saat normal cuma
/// beberapa blok per tick; setelah relayer mati lama, backlog dicicil beberapa tick
/// sehingga deposit selama downtime tidak terlewat. Kursor tak dikenal/ter-prune →
/// fallback jendela bergulir `scan_recent` dari sink (dedupe lewat `processed`).
pub async fn tick(cfg: &Config, l1: &L1, evm: &EvmRpc, state: &mut State) -> Result<usize, String> {
    let info = l1.dag_info().await?;
    let sink = Hash::from_slice(&info.sink.as_bytes());
    let min_conf: usize = std::env::var("L1_MIN_CONFIRM").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
    let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).map_err(|e| e.to_string())?;
    let nm = NonceManager::new(address_from_key(&sk));

    let pp = Hash::from_slice(&info.pruning_point_hash.as_bytes());
    let orphan_daa: u64 = std::env::var("L1_ORPHAN_DAA").ok().and_then(|v| v.parse().ok()).unwrap_or(600);

    // X-9: deposit yang sudah dikreditkan tetap dicek blok asalnya. Reorg lebih dalam
    // dari `min_conf` bisa membuat deposit lama orphan; relayer langsung fail-closed.
    let cursor_before = state.reorg_check_cursor;
    let newly_orphaned = reconcile_processed_reorg(l1, state).await?;
    let reorg_dirty = newly_orphaned > 0 || state.reorg_check_cursor != cursor_before;
    if state.has_unresolved_orphans() {
        state.save(&cfg.state_path)?;
        return Err(format!(
            "L1 reorg: {} deposit orphan belum direkonsiliasi — deposit baru dan payout exit dihentikan",
            state.unresolved_orphans().len()
        ));
    }

    // Kursor dari state. Bila dikenal dan masih di rantai virtual → jalur normal (backlog
    // dicicil CATCH_UP_CHUNK per tick). Kosong + jarak DAA melebar = kursor orphan (X-9);
    // Err = basi/ter-prune (X-3). Keduanya masuk jalur pemulihan dari pruning point.
    let mut added_opt: Option<Vec<Hash>> = None;
    if let Ok(from) = hash_from_str(&state.last_sink) {
        match l1.added_since(from).await {
            Ok(added) if !added.is_empty() => added_opt = Some(added),
            Ok(_) => {
                if l1.cursor_orphan(from, info.virtual_daa_score, orphan_daa).await? {
                    eprintln!("WARN kursor {} orphan (jarak DAA > {}); rescan dari pruning point", state.last_sink, orphan_daa);
                } else {
                    if reorg_dirty {
                        state.save(&cfg.state_path)?;
                    }
                    return Ok(0); // sudah catch-up
                }
            }
            Err(e) => eprintln!("WARN kursor {} tak dikenal/ter-prune ({}); rescan dari pruning point", state.last_sink, e),
        }
    }

    if added_opt.is_none() {
        // X-3: pemulihan penuh — rantai virtual sejak pruning point, bukan hanya `span`
        // blok terakhir. Backlog besar dicicil CATCH_UP_CHUNK blok per tick (cursor maju).
        let added = match l1.added_since(pp).await {
            Ok(a) => a,
            Err(e) => {
                eprintln!("WARN added_since(pruning point) gagal: {e}; fallback jendela bergulir");
                let span = cfg.depth.clamp(64, 10_000);
                let (recent, found) = l1.scan_recent(sink, span, min_conf, cfg.bridge_l1_script.as_deref()).await?;
                let watermark = recent.last().copied().unwrap_or(sink);
                let (n, failed) = relay_found(cfg, evm, found, state, &nm).await;
                if !failed {
                    state.last_sink = hex::encode(watermark.as_bytes());
                }
                state.save(&cfg.state_path)?;
                return Ok(n);
            }
        };
        added_opt = Some(added);
    }

    let added = added_opt.expect("added sudah terisi");
    let chunk = next_chunk(&added, min_conf, CATCH_UP_CHUNK);
    if chunk.is_empty() {
        if reorg_dirty {
            state.save(&cfg.state_path)?;
        }
        return Ok(0);
    }
    let found = l1.scan_blocks(chunk, cfg.bridge_l1_script.as_deref()).await?;
    let (n, failed) = relay_found(cfg, evm, found, state, &nm).await;
    if !failed {
        state.last_sink = hex::encode(chunk.last().expect("chunk tidak kosong").as_bytes());
    }
    state.save(&cfg.state_path)?;
    Ok(n)
}

pub async fn run(cfg: Config) -> Result<(), String> {
    // X-10: tolak daemon kedua sebelum menyentuh RPC/state. Lock dilepas saat proses exit.
    let _singleton = lock_singleton(&cfg.state_path)?;
    if cfg.bridge_l1_script.is_none() {
        return Err("BRIDGE_L1_ADDRESS wajib diset: tanpa cek skrip tujuan, deposit bisa dicetak dari udara".into());
    }
    let l1 = L1::connect(&cfg.wrpc).await?;
    let evm = EvmRpc::new(&cfg.evm_rpc);
    let chain = evm.chain_id().await?;
    if chain != cfg.l2_chain_id {
        return Err(format!("chain id L2 {chain} != config {}", cfg.l2_chain_id));
    }
    {
        let st = State::load(&cfg.state_path).map_err(|e| format!("state db tidak bisa dibaca: {e}"))?;
        for p in &st.pending_exits {
            eprintln!(
                "PERINGATAN: exit {} punya payout yang belum terkonfirmasi (txid {}). Cek txid ini di L1 sebelum \
                 memproses exit tersebut lagi; entri tidak diulang otomatis untuk mencegah dobel bayar.",
                p.id, p.txid
            );
        }
        println!("relayer jalan: L1 {} | L2 chain {} | sink {} | anchor tiap {} blok", cfg.wrpc, chain, st.last_sink, cfg.anchor_every);
    }
    let mut anchor_blocked_until = std::time::Instant::now();
    let mut anchor_backoff_secs = 60u64;
    // Error tick beruntun (node mati, wRPC putus) diberi jeda bertingkat supaya log tidak
    // dibanjiri satu baris per 5 detik, tapi tetap dicoba lagi sampai pulih.
    let mut tick_backoff_secs = 5u64;
    loop {
        // Satu penulis state: kunci dipegang selama tick + anchor, dan state dibaca ulang
        // dari DB tiap putaran supaya tulisan CLI `exits` tidak tertimpa snapshot lama.
        let state_lock = match lock_state(&cfg.state_path) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("state ter-kunci: {e} (dicoba lagi dalam {} ms)", cfg.poll_ms);
                tokio::time::sleep(std::time::Duration::from_millis(cfg.poll_ms)).await;
                continue;
            }
        };
        let mut state = match State::load(&cfg.state_path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("state db GAGAL dimuat: {e} — DB tidak ditimpa; coba lagi");
                drop(state_lock);
                tokio::time::sleep(std::time::Duration::from_millis(cfg.poll_ms)).await;
                continue;
            }
        };
        // Tick yang menggantung (node lambat, respons raksasa) tidak boleh membekukan
        // relayer: setiap putaran dibatasi 180 detik lalu dicoba ulang.
        let tick_result = match tokio::time::timeout(std::time::Duration::from_secs(180), tick(&cfg, &l1, &evm, &mut state)).await {
            Ok(r) => r,
            Err(_) => Err("tick melewati batas 180 dtk".to_string()),
        };
        match tick_result {
            Ok(n) if n > 0 => {
                println!("{n} deposit diteruskan");
                tick_backoff_secs = 5;
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            }
            Ok(_) => {
                tick_backoff_secs = 5;
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            }
            Err(e) => {
                eprintln!("tick gagal: {e} (dicoba lagi dalam {tick_backoff_secs} dtk)");
                tokio::time::sleep(std::time::Duration::from_secs(tick_backoff_secs)).await;
                tick_backoff_secs = (tick_backoff_secs * 2).min(60);
            }
        }
        // Anchor yang tx L1-nya sudah masuk UTXO set L1 ditandai confirmed (gerbang payout exit).
        if state.anchors.iter().any(|a| !a.l1_confirmed) {
            let n = reconcile_anchors(&cfg, &l1, &mut state).await;
            if n > 0 {
                println!("{n} anchor terkonfirmasi di L1");
                state.save(&cfg.state_path)?;
            }
        }
        // Payout exit yang sudah masuk UTXO set L1 dipromosikan pending -> paid.
        if !state.pending_exits.is_empty() {
            let promoted = reconcile_pending_exits(&cfg, &l1, &mut state).await;
            if promoted > 0 {
                println!("{promoted} payout exit terkonfirmasi di L1 -> paid");
                state.save(&cfg.state_path)?;
            }
        }
        if std::time::Instant::now() >= anchor_blocked_until {
            match anchor_tick(&cfg, &l1, &evm, &mut state).await {
                Ok(Some((number, txid))) => {
                    println!("anchor blok {number} terkirim: {txid}");
                    anchor_backoff_secs = 60;
                }
                Ok(None) => {}
                Err(e) => {
                    // Saldo L1 kosong atau node sibuk tidak berubah dalam 5 detik; jeda naik
                    // 60 → 120 → 240 … maksimum 1 jam supaya log dan pembacaan UTXO tidak
                    // dibuang percuma, tapi tetap pulih sendiri saat kondisi membaik.
                    eprintln!("anchor gagal: {e} (dicoba lagi dalam {anchor_backoff_secs} dtk)");
                    anchor_blocked_until = std::time::Instant::now() + std::time::Duration::from_secs(anchor_backoff_secs);
                    anchor_backoff_secs = (anchor_backoff_secs * 2).min(3_600);
                }
            }
        }
        drop(state_lock);
        tokio::time::sleep(std::time::Duration::from_millis(cfg.poll_ms)).await;
    }
}

/// Tandai anchor `l1_confirmed` begitu output kembalian tx anchor muncul di UTXO set L1.
/// Sama seperti pending exit: `submit_transaction` Ok belum berarti masuk rantai.
pub async fn reconcile_anchors(cfg: &Config, l1: &L1, state: &mut State) -> usize {
    if state.anchors.iter().all(|a| a.l1_confirmed) {
        return 0;
    }
    let sk = match secp256k1::SecretKey::from_slice(&cfg.evm_key) {
        Ok(k) => k,
        Err(_) => return 0,
    };
    let network = crate::l1::network_from_env();
    let our = crate::l1::address_from_key(&sk, network);
    let utxos = match l1.utxos(&our).await {
        Ok(u) => u,
        Err(_) => return 0,
    };
    let mut done = 0usize;
    let mut accepted_cache: std::collections::HashMap<String, Vec<celenium_hashes::Hash>> = std::collections::HashMap::new();
    for a in state.anchors.iter_mut().filter(|a| !a.l1_confirmed) {
        let want = hash_from_str(&a.l1_txid).or_else(|_| hash_from_str(a.l1_txid.trim_start_matches("0x")));
        let Ok(h) = want else { continue };
        if utxos.iter().any(|(op, _)| op.transaction_id == h) {
            a.l1_confirmed = true;
            done += 1;
            continue;
        }
        if !a.l1_checkpoint.is_empty() {
            let ids = accepted_cache.entry(a.l1_checkpoint.clone()).or_insert_with(Vec::new);
            if ids.is_empty() {
                if let Ok(cp) = hash_from_str(&a.l1_checkpoint) {
                    if let Ok(v) = l1.accepted_txids_since(cp).await {
                        *ids = v;
                    }
                }
            }
            if ids.contains(&h) {
                a.l1_confirmed = true;
                done += 1;
            }
        }
    }
    done
}

/// Promosikan payout exit yang sudah terkonfirmasi di L1: tx payout muncul sebagai
/// outpoint di UTXO set dompet relayer. Payout yang belum masuk tetap `pending`
/// (tidak pernah ditandai `paid` hanya karena submit Ok — C-3).
pub async fn reconcile_pending_exits(cfg: &Config, l1: &L1, state: &mut State) -> usize {
    if state.pending_exits.is_empty() {
        return 0;
    }
    let sk = match secp256k1::SecretKey::from_slice(&cfg.evm_key) {
        Ok(k) => k,
        Err(_) => return 0,
    };
    let network = crate::l1::network_from_env();
    let our = crate::l1::address_from_key(&sk, network);
    let utxos = match l1.utxos(&our).await {
        Ok(u) => u,
        Err(_) => return 0,
    };
    let mut done: Vec<u64> = Vec::new();
    for p in &state.pending_exits {
        let want = hash_from_str(&p.txid).or_else(|_| hash_from_str(p.txid.trim_start_matches("0x")));
        if let Ok(h) = want {
            if utxos.iter().any(|(op, _)| op.transaction_id == h) {
                done.push(p.id);
            }
        }
    }
    for id in &done {
        if !state.paid_exits.contains(id) {
            state.paid_exits.push(*id);
        }
    }
    if !done.is_empty() {
        state.pending_exits.retain(|p| !done.contains(&p.id));
    }
    done.len()
}

/// Ancamkan state root L2 final ke L1 tiap `anchor_every` blok. Sengaja terpisah dari
/// `tick`: kegagalan DA tidak boleh menghentikan aliran deposit.
async fn anchor_tick(cfg: &Config, l1: &L1, evm: &EvmRpc, state: &mut State) -> Result<Option<(u64, String)>, String> {
    if cfg.anchor_every == 0 {
        return Ok(None);
    }
    let latest = evm.block_number().await?;
    let safe = latest.saturating_sub(cfg.anchor_confirmations);
    if safe < state.last_anchor.saturating_add(cfg.anchor_every) {
        return Ok(None);
    }
    let (number, hash, root) = evm.block_header(safe).await?;
    let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).map_err(|e| e.to_string())?;
    let network = crate::l1::network_from_env();
    let our = crate::l1::address_from_key(&sk, network);
    let utxos = l1.utxos(&our).await?;
    if utxos.is_empty() {
        return Err("saldo L1 kosong untuk anchor".into());
    }
    // Fail-stop: sebelum anchor baru, pastikan anchor terakhir masih cocok dengan chain L2
    // canonik. Hash berbeda = reorg L2; jangan mengirim anchor yang mengunci state salah.
    if let Some(prev) = state.anchors.iter().filter(|a| a.number < safe).max_by_key(|a| a.number) {
        let (pn, ph, pr) = evm.block_header(prev.number).await?;
        if pn != prev.number || hex::encode(ph) != prev.hash || hex::encode(pr) != prev.state_root {
            return Err(format!(
                "anchor {} tidak cocok dengan chain L2 (reorg?); anchor baru dibatalkan",
                prev.number
            ));
        }
    }
    let anchor_checkpoint = state.last_sink.clone();
    let a = crate::payload::Anchor { l2_chain_id: cfg.l2_chain_id, number, block_hash: hash, state_root: root };
    // Satu output bisa terkunci tx lama yang masih di mempool L1. Kalau itu terjadi,
    // coba output berikutnya (maks 3) sebelum menyerah — jangan biarkan DA mati
    // hanya karena utxo terbesar sedang dipakai.
    let mut bad: Vec<String> = Vec::new();
    let mut last_err = String::new();
    for _ in 0..3 {
        let avail: Vec<_> = utxos.iter().filter(|(op, _)| !bad.contains(&op.transaction_id.to_string())).cloned().collect();
        if avail.is_empty() {
            break;
        }
        let chosen = avail.iter().max_by_key(|(_, e)| e.amount).map(|(op, _)| op.transaction_id.to_string()).unwrap_or_default();
        let (tx, _id) = crate::l1::L1::build_self_tx(&avail, &our, a.clone().encode(), &sk, network)?;
        match l1.submit(&tx).await {
            Ok(txid) => {
                state.last_anchor = number;
                state.anchors.retain(|a| a.number != number);
                state.anchors.push(AnchorRecord {
                    number,
                    hash: hex::encode(hash),
                    state_root: hex::encode(root),
                    l1_txid: txid.clone(),
                    l1_confirmed: false,
                    l1_checkpoint: anchor_checkpoint,
                });
                state.anchors.sort_by_key(|a| a.number);
                state.save(&cfg.state_path)?;
                return Ok(Some((number, txid)));
            }
            Err(e) if e.to_lowercase().contains("already spent") => {
                bad.push(chosen);
                last_err = e;
            }
            Err(e) => return Err(e),
        }
    }
    Err(if last_err.is_empty() { "tidak ada UTXO tersisa untuk anchor".into() } else { last_err })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_chunk_buang_ekor_min_conf_dan_batasi() {
        let h = |b: u8| Hash::from_bytes([b; 32]);
        let added: Vec<Hash> = (0..10u8).map(h).collect();
        assert_eq!(next_chunk(&added, 6, 150).len(), 4);
        assert_eq!(next_chunk(&added, 6, 150).last(), Some(&h(3)));
        assert_eq!(next_chunk(&added, 6, 2).len(), 2);
        assert!(next_chunk(&added[..6], 6, 150).is_empty());
        assert!(next_chunk(&[], 6, 150).is_empty());
        assert_eq!(next_chunk(&added, 0, 150).last(), Some(&h(9)));
    }

    #[test]
    fn state_roundtrip_sqlite() {
        let dir = std::env::temp_dir().join(format!("relayer-state-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        let p = path.to_str().unwrap();
        let mut st = State::default();
        st.last_sink = "aa".repeat(32);
        st.last_anchor = 42;
        st.processed.push("tx1".into());
        st.paid_exits.push(7);
        st.pending_exits.push(PendingExit { id: 8, txid: "deadbeef".into() });
        st.anchors.push(AnchorRecord { number: 40, hash: "11".repeat(32), state_root: "22".repeat(32), l1_txid: "txa".into(), l1_confirmed: true, l1_checkpoint: String::new() });
        st.record_deposit("tx1", &"33".repeat(32), 1234);
        st.reorg_check_cursor = 1;
        st.save(p).unwrap();

        let back = State::load(p).unwrap();
        assert_eq!(back.last_sink, st.last_sink);
        assert_eq!(back.last_anchor, 42);
        assert_eq!(back.processed, vec!["tx1".to_string()]);
        assert_eq!(back.paid_exits, vec![7]);
        assert_eq!(back.pending_exits.len(), 1);
        assert_eq!(back.pending_exits[0].txid, "deadbeef");
        assert_eq!(back.anchors, st.anchors);
        assert_eq!(back.deposits, st.deposits);
        assert_eq!(back.reorg_check_cursor, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_save_menolak_snapshot_basi() {
        let dir = std::env::temp_dir().join(format!("relayer-state-basi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        let p = path.to_str().unwrap();
        let mut a = State::default();
        a.save(p).unwrap();
        let mut b = State::load(p).unwrap();
        a.last_anchor = 1;
        a.save(p).unwrap();
        b.last_anchor = 2;
        let err = b.save(p).expect_err("snapshot basi harus ditolak");
        assert!(err.contains("state basi"), "pesan error: {err}");
        let c = State::load(p).unwrap();
        assert_eq!(c.last_anchor, 1, "state baru tidak boleh tertimpa snapshot basi");
        assert_eq!(c.version, 2, "versi naik sekali per save sukses");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deposit_orphan_menahan_payout_sampai_resolved() {
        let mut st = State::default();
        st.record_deposit("tx1", &"aa".repeat(32), 100);
        st.record_deposit("tx2", &"bb".repeat(32), 200);
        assert!(!st.has_unresolved_orphans());
        assert_eq!(st.mark_orphans(&["tx1".into()]), 1);
        assert_eq!(st.mark_orphans(&["tx1".into()]), 0, "orphan idempoten");
        assert!(st.has_unresolved_orphans());
        assert_eq!(st.unresolved_orphans().len(), 1);
        assert_eq!(st.unresolved_orphans()[0].txid, "tx1");
        // record_deposit ulang tidak menimpa blok asal atau menghapus status orphan
        st.record_deposit("tx1", &"cc".repeat(32), 999);
        assert_eq!(st.deposits[0].block_hash, "aa".repeat(32));
        assert!(st.deposits[0].orphaned);
        st.deposits[0].resolved = true;
        assert!(!st.has_unresolved_orphans(), "resolved membuka gerbang");
        assert_eq!(st.unresolved_orphans().len(), 0);
    }

    #[test]
    fn singleton_menolak_daemon_kedua() {
        let dir = std::env::temp_dir().join(format!("relayer-singleton-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let state = dir.join("relayer.db");
        let state = state.to_str().unwrap();
        let first = lock_singleton(state).unwrap();
        assert!(lock_singleton(state).is_err(), "daemon kedua harus ditolak");
        drop(first);
        assert!(lock_singleton(state).is_ok(), "setelah lock lepas boleh mengambil lagi");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrasi_processed_deposits_dari_db_lama() {
        let dir = std::env::temp_dir().join(format!("relayer-state-deposit-migrasi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lama.db");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE meta(k TEXT PRIMARY KEY, v TEXT NOT NULL);
                 CREATE TABLE processed(txid TEXT PRIMARY KEY);
                 INSERT INTO processed VALUES ('txlama');",
            )
            .unwrap();
        }
        let st = State::load(path.to_str().unwrap()).unwrap();
        assert_eq!(st.processed, vec!["txlama".to_string()]);
        assert!(st.deposits.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn anchor_for_exit_pilih_anchor_pertama_yang_mencakup() {
        let rec = |n: u64| AnchorRecord { number: n, hash: format!("{n:064x}"), state_root: String::new(), l1_txid: String::new(), l1_confirmed: true, l1_checkpoint: String::new() };
        let a = vec![rec(10), rec(20), rec(30)];
        assert_eq!(anchor_for_exit(&a, 0).unwrap().number, 10);
        assert_eq!(anchor_for_exit(&a, 10).unwrap().number, 10);
        assert_eq!(anchor_for_exit(&a, 11).unwrap().number, 20);
        assert_eq!(anchor_for_exit(&a, 30).unwrap().number, 30);
        assert!(anchor_for_exit(&a, 31).is_none(), "exit di atas anchor terakhir harus menunggu");
        assert!(anchor_for_exit(&[], 1).is_none());
        let mut b = vec![rec(10), rec(20)];
        b[0].l1_confirmed = false;
        assert_eq!(anchor_for_exit(&b, 5).unwrap().number, 20, "anchor belum confirmed dilewati ke berikutnya");
    }

    #[test]
    fn migrasi_anchors_lama_tambah_l1_confirmed() {
        let dir = std::env::temp_dir().join(format!("relayer-state-migrasi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lama.db");
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE anchors(number INTEGER PRIMARY KEY, hash TEXT NOT NULL, state_root TEXT NOT NULL, l1_txid TEXT NOT NULL);
                 INSERT INTO anchors VALUES (5, 'aa', 'bb', 'cc');",
            )
            .unwrap();
        }
        let st = State::load(path.to_str().unwrap()).unwrap();
        assert_eq!(st.anchors.len(), 1);
        assert_eq!(st.anchors[0].number, 5);
        assert!(!st.anchors[0].l1_confirmed);
        assert!(st.anchors[0].l1_checkpoint.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_load_db_korup_gagal_tidak_reset() {
        let dir = std::env::temp_dir().join(format!("relayer-state-rusak-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rusak.db");
        std::fs::write(&path, b"bukan sqlite").unwrap();
        assert!(State::load(path.to_str().unwrap()).is_err(), "DB korup harus Err, bukan State::default()");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rate_limit_window_counts_only_recent_value() {
        let mut st = State::default();
        let limit = 500_000_000_000_000_000u128; // 0.5 CEN
        assert!(st.window_allows(1_000_000, 86_400, limit, 100_000_000_000_000_000));
        st.record_deposit_at("tx-lama", &"aa".repeat(32), 10, 150_000_000_000_000_000, 900_000);
        st.record_deposit_at("tx-baru", &"bb".repeat(32), 11, 100_000_000_000_000_000, 1_000_000);
        // tx-lama berumur 100.000 dtk (> 24 jam) tidak dihitung; tx-baru 100 dtk dihitung.
        assert_eq!(st.window_outflow_at(1_000_100, 86_400), 100_000_000_000_000_000);
        // 0.4 CEN baru masih muat (total 0.5); 0.41 CEN ditolak.
        assert!(st.window_allows(1_000_100, 86_400, limit, 400_000_000_000_000_000));
        assert!(!st.window_allows(1_000_100, 86_400, limit, 410_000_000_000_000_000));
        // Setelah 24 jam bergeser dari relay terakhir, tx-baru kedaluwarsa dan kuota penuh kembali.
        assert!(st.window_allows(1_000_000 + 86_400 + 1, 86_400, limit, limit));
        // Limit 0 = nonaktif.
        assert!(st.window_allows(1_000_100, 86_400, 0, u128::MAX));
    }

    #[test]
    fn rate_limit_fields_survive_state_roundtrip() {
        let dir = std::env::temp_dir().join(format!("relayer-state-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.db");
        let mut st = State::default();
        st.record_deposit_at("tx1", &"cc".repeat(32), 42, 123_456_789, 2_000_000);
        st.save(path.to_str().unwrap()).unwrap();
        let loaded = State::load(path.to_str().unwrap()).unwrap();
        assert_eq!(loaded.deposits.len(), 1);
        assert_eq!(loaded.deposits[0].amount_wei, 123_456_789);
        assert_eq!(loaded.deposits[0].relayed_at, 2_000_000);
        assert_eq!(loaded.window_outflow_at(2_000_001, 86_400), 123_456_789);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
