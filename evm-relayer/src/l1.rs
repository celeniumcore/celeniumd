//! Akses L1 Celenium via wRPC: pindai payload jembatan, bangun & tanda tangani tx UTXO.

use crate::payload::Deposit;
// Aturan fee CEN: 0,2 pradha per gram (bulat ke atas), minimum 1000 pradha per kiriman.
const FEE_PER_GRAM_MILLI: u64 = 200; // 200/1000 = 0,2 pradha/gram
const MIN_FEE: u64 = 408;
/// Change di bawah nilai ini dianggap receh: dijadikan fee, karena output sekecil itu
/// membuat storage mass melampaui batas node (500.000).
const MIN_CHANGE: u64 = 1_000;
/// Batas storage mass yang diterima node. Melewati ini = tx ditolak saat submit.
const MAX_STORAGE_MASS: u64 = 500_000;

pub fn auto_fee(tx: &Transaction, net: NetworkType) -> u64 {
    let params = celenium_consensus_core::config::params::Params::from(NetworkId::new(net));
    let calc = celenium_consensus_core::mass::MassCalculator::new_with_consensus_params(&params);
    let m = calc.calc_non_contextual_masses(tx);
    let grams = m.compute_mass.max(m.transient_mass);
    ((grams.saturating_mul(FEE_PER_GRAM_MILLI) + 999) / 1000).max(MIN_FEE)
}

use celenium_addresses::{Address, Prefix, Version};
use celenium_consensus_core::constants::MAX_TX_IN_SEQUENCE_NUM;
use celenium_consensus_core::sign;
use celenium_consensus_core::tx::{
    MutableTransaction, ScriptPublicKey, Transaction, TransactionInput, TransactionOutpoint, TransactionOutput,
};
use celenium_consensus_core::utxo::utxo_entry::UtxoEntry;
use celenium_hashes::Hash;
use celenium_rpc_core::api::rpc::RpcApi;
use celenium_rpc_core::model::message::GetBlockDagInfoResponse;
use celenium_rpc_core::model::tx::RpcTransaction;
use celenium_txscript::standard::pay_to_address_script;
use celenium_wrpc_client::client::{ConnectOptions, ConnectStrategy};
use celenium_wrpc_client::prelude::{NetworkId, NetworkType};
use celenium_wrpc_client::{CeleniumRpcClient, WrpcEncoding};
use std::time::Duration;

/// 1 CEN = 1e8 pradha; L2 memakai wei 18 desimal, jadi 1 pradha = 1e10 wei.
pub const WEI_PER_PRADHA: u128 = 10_000_000_000;

/// Konversi amount native L2 (wei) ke satuan L1 (pradha). Menolak dust yang
/// tidak habis dibagi 1 pradha: memotong diam-diam berarti pengguna rugi dan
/// payout tidak lagi sama dengan yang dibakar di L2.
pub fn wei_to_pradha(amount: u128) -> L1Result<u64> {
    if amount % WEI_PER_PRADHA != 0 {
        return Err(format!(
            "amount {amount} wei tidak kelipatan 1 pradha (sisa {} wei)",
            amount % WEI_PER_PRADHA
        ));
    }
    u64::try_from(amount / WEI_PER_PRADHA)
        .map_err(|_| format!("amount {amount} wei melebihi batas u64 pradha"))
}

/// Batas input per tx; mass naik per input sehingga tx 100+ input ditolak node.
const MAX_INPUTS: usize = 40;

pub type L1Result<T> = Result<T, String>;

/// Deposit yang ditemukan di blok L1, lengkap dengan blok asalnya supaya relayer
/// bisa memeriksa ulang apakah blok itu masih kanonik setelah reorg dalam (X-9).
#[derive(Clone, Debug)]
pub struct FoundDeposit {
    pub txid: Hash,
    pub block_hash: Hash,
    pub daa_score: u64,
    pub deposit: Deposit,
}

pub struct L1 {
    url: String,
    /// `None` = socket sudah dinyatakan mati; panggilan berikutnya wajib dial ulang.
    client: tokio::sync::Mutex<Option<CeleniumRpcClient>>,
}

impl L1 {
    pub async fn connect(url: &str) -> L1Result<Self> {
        let client = Self::dial(url).await?;
        Ok(Self { url: url.to_string(), client: tokio::sync::Mutex::new(Some(client)) })
    }

    async fn dial(url: &str) -> L1Result<CeleniumRpcClient> {
        let client = CeleniumRpcClient::new(WrpcEncoding::Borsh, Some(url), None, Some(NetworkId::new(NetworkType::Mainnet)), None)
            .map_err(|e| format!("client baru: {e}"))?;
        let options = ConnectOptions {
            block_async_connect: true,
            connect_timeout: Some(Duration::from_millis(5_000)),
            strategy: ConnectStrategy::Fallback,
            ..Default::default()
        };
        client.connect(Some(options)).await.map_err(|e| format!("connect: {e}"))?;
        Ok(client)
    }

    /// Klien dengan socket hidup. Node CEN yang restart meninggalkan WebSocket mati dan
    /// klien wRPC tidak menyambung sendiri; tanpa cek ini `tick` gagal selamanya dengan
    /// "WebSocket is not connected" sampai relayer di-restart manual.
    async fn live(&self) -> L1Result<CeleniumRpcClient> {
        let mut guard = self.client.lock().await;
        if let Some(c) = guard.as_ref() {
            if c.is_connected() {
                return Ok(c.clone());
            }
        }
        eprintln!("wRPC {} terputus; menyambung ulang", self.url);
        let fresh = Self::dial(&self.url).await?;
        *guard = Some(fresh.clone());
        println!("wRPC {} tersambung lagi", self.url);
        Ok(fresh)
    }

    /// Satu panggilan RPC tahan putus: reconnect lalu ulangi sekali bila errornya transport.
    /// Error logika (mis. blok tidak ada) diteruskan apa adanya, tidak diulang.
    async fn call<T, E, F, Fut>(&self, f: F) -> L1Result<T>
    where
        F: Fn(CeleniumRpcClient) -> Fut,
        Fut: std::future::Future<Output = Result<T, E>>,
        E: std::fmt::Display,
    {
        let client = self.live().await?;
        match f(client).await {
            Ok(v) => Ok(v),
            Err(e) => {
                let msg = e.to_string();
                if !is_transport_error(&msg) {
                    return Err(msg);
                }
                eprintln!("wRPC error transport ({msg}); menyambung ulang dan mengulang");
                let fresh = Self::dial(&self.url).await?;
                match f(fresh.clone()).await {
                    Ok(v) => {
                        *self.client.lock().await = Some(fresh);
                        Ok(v)
                    }
                    Err(e2) => {
                        // Masih gagal setelah dial baru: tandai mati supaya panggilan
                        // berikutnya dial lagi, bukan menempel di socket yang sama.
                        *self.client.lock().await = None;
                        Err(format!("setelah reconnect: {e2}"))
                    }
                }
            }
        }
    }

    pub async fn dag_info(&self) -> L1Result<GetBlockDagInfoResponse> {
        self.call(|c| async move { c.get_block_dag_info().await }).await
    }

    /// Pindai rantai virtual sejak `from`. Hanya blok yang sudah `depth` di bawah sink
    /// yang diproses (reorg-safe); kembalikan (watermark aman, deposit ditemukan).
    /// `amount` diambil dari output-0 tx, bukan dari payload — payload tidak dipercaya.
    pub async fn scan(&self, from: Hash, depth: usize, bridge_script: Option<&[u8]>) -> L1Result<(Hash, Vec<(Hash, Deposit)>)> {
        let (from, hashes) = self.window(from).await?;
        if hashes.len() <= depth {
            return Ok((from, Vec::new()));
        }
        let safe = &hashes[..hashes.len() - depth];
        let mut found = Vec::new();
        for bh in safe {
            let block = self.call(|c| async move { c.get_block(*bh, true).await }).await?;
            for rtx in block.transactions {
                let tx: Transaction = rtx.try_into().map_err(|e| format!("rpc->tx: {e}"))?;
                if let Some(dep) = entry_from_tx(&tx, bridge_script) {
                    found.push((tx.id(), dep));
                }
            }
        }
        Ok((safe[safe.len() - 1], found))
    }

    /// Daftar blok rantai virtual setelah `from`. Bila `from` sudah ter-orphan karena
    /// reorg, node membalas daftar kosong tanpa error — tanpa fallback ini watermark
    /// membeku permanen dan deposit tidak pernah terlihat.
    pub async fn window(&self, from: Hash) -> L1Result<(Hash, Vec<Hash>)> {
        let first = self.call(|c| async move { c.get_virtual_chain_from_block(from, false, None).await }).await;
        match first {
            Ok(v) if !v.added_chain_block_hashes.is_empty() => Ok((from, v.added_chain_block_hashes)),
            other => {
                let why = match other {
                    Ok(_) => "daftar kosong".to_string(),
                    Err(e) => e,
                };
                eprintln!("WARN watermark {from} tidak di rantai virtual ({why}); rescan dari pruning point");
                let info = self.dag_info().await?;
                let pp = Hash::from_slice(&info.pruning_point_hash.as_bytes());
                let v = self.call(|c| async move { c.get_virtual_chain_from_block(pp, false, None).await }).await?;
                Ok((pp, v.added_chain_block_hashes))
            }
        }
    }

    /// Blok rantai virtual yang ditambahkan sejak `from` (urutan lama→baru). Tanpa fallback
    /// ke pruning point — pemanggil yang memutuskan kapan pindah ke jendela bergulir. Err =
    /// `from` tak dikenal / sudah ter-prune. Bila `from` ter-orphan karena reorg, isinya
    /// jalur dari common ancestor ke sink; blok lama bisa muncul lagi dan aman karena
    /// dedupe lewat `processed`.
    pub async fn added_since(&self, from: Hash) -> L1Result<Vec<Hash>> {
        let v = self.call(|c| async move { c.get_virtual_chain_from_block(from, false, None).await }).await?;
        Ok(v.added_chain_block_hashes)
    }

    /// Deteksi kursor ter-orphan/ter-prune saat `added_since` membalas kosong (X-9).
    /// Ambang DAA (`L1_ORPHAN_DAA`, default 600) memisahkan "sudah catch-up" (jarak tip kecil)
    /// dari "kursor di rantai lama" (jarak melebar). Block tak dikenal dianggap orphan.
    pub async fn cursor_orphan(&self, cursor: Hash, virtual_daa_score: u64, threshold: u64) -> L1Result<bool> {
        let blk = self.call(|c| async move { c.get_block(cursor, false).await }).await;
        match blk {
            Ok(b) => Ok(virtual_daa_score.saturating_sub(b.header.daa_score) > threshold),
            Err(_) => Ok(true),
        }
    }

    /// Telusuri `span` blok ke belakang dari `sink` lewat selected parent, sekaligus
    /// memindai payload Deposit. Biaya terikat jumlah blok (bukan panjang rantai),
    /// dan selalu mengikuti rantai kanonik — tidak ada watermark yang bisa basi.
    pub async fn scan_recent(
        &self,
        sink: Hash,
        span: usize,
        min_conf: usize,
        bridge_script: Option<&[u8]>,
    ) -> L1Result<(Vec<Hash>, Vec<FoundDeposit>)> {
        let mut hashes = Vec::with_capacity(span);
        let mut found = Vec::new();
        let mut cur = sink;
        for dist in 0..span {
            let block = self.call(|c| async move { c.get_block(cur, true).await }).await?;
            // Kredit hanya dari blok yang sudah cukup dalam. Tanpa gerbang ini deposit
            // bisa dikredit dari blok yang kemudian dibatalkan reorg.
            if dist >= min_conf {
                for rtx in block.transactions {
                    if let Ok(tx) = Transaction::try_from(rtx) {
                        if let Some(dep) = entry_from_tx(&tx, bridge_script) {
                            found.push(FoundDeposit {
                                txid: tx.id(),
                                block_hash: cur,
                                daa_score: block.header.daa_score,
                                deposit: dep,
                            });
                        }
                    }
                }
            }
            hashes.push(cur);
            match block.header.parents_by_level.first().and_then(|l| l.first()).copied() {
                Some(p) if p != Hash::default() => cur = p,
                _ => break,
            }
        }
        hashes.reverse();
        Ok((hashes, found))
    }

    /// Pindai blok tertentu (urutan naik) untuk payload Deposit. Dipakai jendela
    /// bergulir: tidak ada watermark yang bisa basi, jadi reorg tidak bisa melewatkan deposit.
    pub async fn scan_blocks(&self, hashes: &[Hash], bridge_script: Option<&[u8]>) -> L1Result<Vec<FoundDeposit>> {
        let mut found = Vec::new();
        for bh in hashes {
            let block = self.call(|c| async move { c.get_block(*bh, true).await }).await?;
            for rtx in block.transactions {
                let tx: Transaction = rtx.try_into().map_err(|e| format!("rpc->tx: {e}"))?;
                if let Some(dep) = entry_from_tx(&tx, bridge_script) {
                    found.push(FoundDeposit {
                        txid: tx.id(),
                        block_hash: *bh,
                        daa_score: block.header.daa_score,
                        deposit: dep,
                    });
                }
            }
        }
        Ok(found)
    }

    /// Apakah blok ini masih bagian selected chain (ancestor sink saat ini)?
    /// `Some(false)` = blok masih ada di storage tapi sudah orphan. `None` = blok
    /// tak dikenal/ter-prune sehingga tidak bisa diverifikasi (jangan dianggap orphan).
    pub async fn block_canonical(&self, hash: Hash) -> L1Result<Option<bool>> {
        let block = self.call(|c| async move { c.get_block(hash, false).await }).await;
        match block {
            Ok(b) => {
                if let Some(v) = b.verbose_data {
                    return Ok(Some(v.is_chain_block));
                }
                // Fallback bila verbose_data tidak dikirim: blok dengan keturunan pasti
                // kanonik. Blok TIP (sink) juga kanonik walau added_since kosong; tanpa
                // cek ini tip yang sehat salah dianggap orphan dan memblokir exit.
                match self.added_since(hash).await {
                    Ok(a) if !a.is_empty() => Ok(Some(true)),
                    Ok(_) => {
                        let info = self.dag_info().await?;
                        let sink = Hash::from_slice(&info.sink.as_bytes());
                        if sink == hash {
                            return Ok(Some(true));
                        }
                        // Telusuri selected-parent dari sink sampai DAA target.
                        let target_daa = b.header.daa_score;
                        let mut cur = sink;
                        for _ in 0..10_000 {
                            let cb = self.call(|c| async move { c.get_block(cur, false).await }).await?;
                            if cb.header.daa_score < target_daa {
                                return Ok(Some(false));
                            }
                            let parent = cb
                                .header
                                .parents_by_level
                                .first()
                                .and_then(|level| level.first())
                                .copied();
                            match parent {
                                Some(p) if p != Hash::default() && p != cur => {
                                    if p == hash {
                                        return Ok(Some(true));
                                    }
                                    cur = p;
                                }
                                _ => return Ok(Some(false)),
                            }
                        }
                        Ok(None)
                    }
                    Err(_) => Ok(None),
                }
            }
            Err(e) => {
                let l = e.to_ascii_lowercase();
                if l.contains("not found")
                    || l.contains("doesn't exist")
                    || l.contains("does not exist")
                    || l.contains("pruned")
                    || l.contains("not in")
                    || l.contains("unknown")
                {
                    Ok(None)
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Cari payload Anchor (DA L2) di rantai virtual setelah `from`.
    pub async fn scan_anchors(&self, from: Hash, depth: usize) -> L1Result<(Hash, Vec<(Hash, crate::payload::Anchor)>)> {
        let (from, hashes) = self.window(from).await?;
        if hashes.len() <= depth {
            return Ok((from, Vec::new()));
        }
        let safe = &hashes[..hashes.len() - depth];
        let mut found = Vec::new();
        for bh in safe {
            let block = self.call(|c| async move { c.get_block(*bh, true).await }).await?;
            for rtx in block.transactions {
                let tx: Transaction = rtx.try_into().map_err(|e| format!("rpc->tx: {e}"))?;
                if let Some(a) = crate::payload::Anchor::decode(&tx.payload) {
                    found.push((tx.id(), a));
                }
            }
        }
        Ok((safe[safe.len() - 1], found))
    }

    /// Transaction ID yang diterima di rantai virtual L1 sejak `from` (termasuk tx yang
    /// change-nya sudah terpakai). Dipakai untuk konfirmasi anchor setelah submit.
    pub async fn accepted_txids_since(&self, from: Hash) -> L1Result<Vec<Hash>> {
        let v = self
            .call(|c| async move { c.get_virtual_chain_from_block(from, true, None).await })
            .await?;
        Ok(v.accepted_transaction_ids
            .into_iter()
            .flat_map(|a| a.accepted_transaction_ids.into_iter())
            .collect())
    }

    pub async fn utxos(&self, addr: &Address) -> L1Result<Vec<(TransactionOutpoint, UtxoEntry)>> {
        let entries = self
            .call(|c| {
                let addr = addr.clone();
                async move { c.get_utxos_by_addresses(vec![addr]).await }
            })
            .await?;
        Ok(entries
            .into_iter()
            .map(|e| {
                let op = TransactionOutpoint::new(e.outpoint.transaction_id, e.outpoint.index);
                let utxo = UtxoEntry::new(
                    e.utxo_entry.amount,
                    e.utxo_entry.script_public_key.clone(),
                    e.utxo_entry.block_daa_score,
                    e.utxo_entry.is_coinbase,
                    e.utxo_entry.covenant_id,
                );
                (op, utxo)
            })
            .collect())
    }

    /// Bangun + tanda tangani tx UTXO yang membawa payload jembatan.
    /// Pemilihan UTXO paling besar + satu kembalian ke pengirim.
    /// Sama seperti `build_entry_tx`, tetapi tujuan boleh berupa skrip apa pun —
    /// dipakai untuk membiayai pool covenant yang bukan alamat P2PK.
    pub fn build_spk_tx(
        utxos: &[(TransactionOutpoint, UtxoEntry)],
        dest_spk: &ScriptPublicKey,
        our_addr: &Address,
        wrap_amount: u64,
        fee: u64,
        payload: Vec<u8>,
        sk: &secp256k1::SecretKey,
        net: NetworkType,
    ) -> L1Result<(Transaction, Hash)> {
        if utxos.is_empty() {
            return Err("tidak ada UTXO".into());
        }
        // fee = 0 berarti pakai aturan CEN (0,2 pradha/gram, minimum 1000 pradha). Mass harus
        // dihitung dari tx yang sudah dirakit, bukan ditebak: node menolak fee < mass x 0,2.
        let assemble = |fee: u64| -> L1Result<(Transaction, Hash, Vec<UtxoEntry>)> {
            let mut sorted = utxos.to_vec();
            sorted.sort_by_key(|(_, e)| std::cmp::Reverse(e.amount));
            let mut picked: Vec<(TransactionOutpoint, UtxoEntry)> = Vec::new();
            let mut total = 0u64;
            for u in sorted {
                total = total
                    .checked_add(u.1.amount)
                    .ok_or_else(|| format!("overflow total UTXO pada input {}", u.0.transaction_id))?;
                picked.push(u);
                // Jangan berhenti saat nominal sudah cukup: storage mass CEN = Σ(1e12/nilai output),
                // jadi kembalian kecil (mis. 0,48M) sendirian menyumbang >2 juta mass dan tx ditolak.
                // Pakai semua UTXO sampai batas agar kembalian besar dan mass turun.
                if picked.len() >= MAX_INPUTS {
                    break;
                }
            }
            let needed = wrap_amount
                .checked_add(fee)
                .ok_or_else(|| format!("overflow wrap {wrap_amount} + fee {fee}"))?;
            if total < needed {
                return Err(format!("saldo {} < wrap {} + fee {}", total, wrap_amount, fee));
            }
            let change = total
                .checked_sub(needed)
                .ok_or_else(|| "underflow kembalian".to_string())?;
            let mut outputs = vec![TransactionOutput::new(wrap_amount, dest_spk.clone())];
            // Sisa receh (<1000 pradha) jangan dijadikan output: node menghitung storage mass
            // dari nilai output dan menolak tx (terbukti: "storage mass of 500031"). Sisa itu
            // dibiarkan menjadi fee; output-0 tetap sama dengan amount agar deposit sah.
            if change >= MIN_CHANGE {
                outputs.push(TransactionOutput::new(change, pay_to_address_script(our_addr)));
            }
            let inputs = picked.iter().map(|(op, _)| TransactionInput::new(*op, vec![], MAX_TX_IN_SEQUENCE_NUM, 1)).collect();
            let tx = Transaction::new(0, inputs, outputs, 0, Default::default(), 0, payload.clone());
            let entries: Vec<UtxoEntry> = picked.iter().map(|(_, e)| e.clone()).collect();
            let keypair = secp256k1::Keypair::from_secret_key(&secp256k1::SECP256K1, sk);
            let signable = MutableTransaction::<Transaction> {
                tx,
                entries: entries.iter().cloned().map(Some).collect(),
                calculated_fee: None,
                calculated_non_contextual_masses: None,
            };
            let signed = sign::sign(signable, keypair);
            let tx = signed.tx.as_ref().clone();
            let id = tx.id();
            Ok((tx, id, entries))
        };
        let (probe, _, _) = assemble(fee)?;
        let fee = if fee == 0 { auto_fee(&probe, net) } else { fee };
        let (tx, id, _) = assemble(fee)?;
        // Node menolak storage mass > 500.000; itu terjadi saat salah satu output jauh lebih
        // kecil dari input (deposit di bawah ~0,021 CEN). Lebih baik gagal di sini dengan
        // pesan yang bisa ditindaklanjuti daripada meneruskan tx yang pasti ditolak.
        let sm = tx.storage_mass();
        if sm > MAX_STORAGE_MASS {
            return Err(format!("storage mass {sm} > {MAX_STORAGE_MASS}: nominal kiriman terlalu kecil; kirim lebih besar"));
        }
        Ok((tx, id))
    }

    pub fn build_entry_tx(
        utxos: &[(TransactionOutpoint, UtxoEntry)],
        dest: &Address,
        our_addr: &Address,
        wrap_amount: u64,
        fee: u64,
        payload: Vec<u8>,
        sk: &secp256k1::SecretKey,
        net: NetworkType,
    ) -> L1Result<(Transaction, Hash)> {
        Self::build_spk_tx(utxos, &pay_to_address_script(dest), our_addr, wrap_amount, fee, payload, sk, net)
    }

    /// Satu input → satu output ke diri sendiri. Anchor memakai ini karena output kecil
    /// (mis. 1 pradha) membuat storage mass meledak: node menolak di atas 500.000.
    pub fn build_self_tx(
        utxos: &[(TransactionOutpoint, UtxoEntry)],
        our_addr: &Address,
        payload: Vec<u8>,
        sk: &secp256k1::SecretKey,
        net: NetworkType,
    ) -> L1Result<(Transaction, Hash)> {
        let (op, entry) = utxos.iter().max_by_key(|(_, e)| e.amount).ok_or("tidak ada UTXO")?;
        let build = |fee: u64| -> L1Result<(Transaction, Hash)> {
            let value = entry.amount.checked_sub(fee).ok_or("UTXO lebih kecil dari fee")?;
            let inputs = vec![TransactionInput::new(*op, vec![], MAX_TX_IN_SEQUENCE_NUM, 1)];
            let outputs = vec![TransactionOutput::new(value, pay_to_address_script(our_addr))];
            let tx = Transaction::new(0, inputs, outputs, 0, Default::default(), 0, payload.clone());
            let keypair = secp256k1::Keypair::from_secret_key(&secp256k1::SECP256K1, sk);
            let signable = MutableTransaction::<Transaction> {
                tx,
                entries: vec![Some(entry.clone())],
                calculated_fee: None,
                calculated_non_contextual_masses: None,
            };
            let signed = sign::sign(signable, keypair);
            let tx = signed.tx.as_ref().clone();
            let id = tx.id();
            Ok((tx, id))
        };
        // Fee bergantung pada mass tx, jadi rakit sekali untuk mengukur, lalu rakit ulang.
        let (probe, _) = build(MIN_FEE)?;
        build(auto_fee(&probe, net))
    }

    pub async fn submit(&self, tx: &Transaction) -> L1Result<String> {
        let rpc: RpcTransaction = tx.into();
        let res = self
            .call(|c| {
                let rpc = rpc.clone();
                async move { c.submit_transaction(rpc, false).await }
            })
            .await?;
        Ok(format!("{}", res))
    }
}

/// Error yang menandakan socket mati, bukan logika salah. Hanya jenis ini yang layak
/// diulang setelah reconnect; sisanya diteruskan supaya bug tidak tersembunyi.
fn is_transport_error(msg: &str) -> bool {
    const NEEDLES: [&str; 7] =
        ["not connected", "connection closed", "connection reset", "broken pipe", "timed out", "connection refused", "websocket"];
    let m = msg.to_ascii_lowercase();
    NEEDLES.iter().any(|n| m.contains(n))
}

/// Deposit valid dari sebuah tx: payload ter-decode DAN nilai output-0 cocok.
/// Ini yang mencegah penyerang mengklaim amount besar dengan UTXO kecil.
pub fn entry_from_tx(tx: &Transaction, bridge_script: Option<&[u8]>) -> Option<Deposit> {
    let dep = Deposit::decode(&tx.payload)?;
    let out = tx.outputs.first()?;
    if out.value != dep.amount {
        return None;
    }
    // Tanpa cek tujuan, siapa pun bisa kirim ke dirinya sendiri dengan payload deposit
    // dan mencetak saldo L2 dari udara. Dana harus benar-benar masuk skrip bridge.
    if let Some(expected) = bridge_script {
        if out.script_public_key.script() != expected {
            return None;
        }
    }
    Some(dep)
}

pub fn network_from_env() -> NetworkType {
    // Port bukan penanda jaringan; jaringan L1 ditentukan eksplisit lewat L1_NETWORK.
    // Default MAINNET: produksi memakai mainnet, dan default testnet membuat alamat
    // turunan relayer salah tapi tidak error (anchor/payout terkunci). Simnet/devnet
    // harus eksplisit lewat L1_NETWORK.
    match std::env::var("L1_NETWORK").ok().as_deref() {
        Some("simnet") => NetworkType::Simnet,
        Some("devnet") => NetworkType::Devnet,
        Some("testnet") => NetworkType::Testnet,
        _ => NetworkType::Mainnet,
    }
}

/// Alamat L1 dari kunci privat (prefix publik key hash).
pub fn address_from_key(sk: &secp256k1::SecretKey, network: NetworkType) -> Address {
    let keypair = secp256k1::Keypair::from_secret_key(&secp256k1::SECP256K1, sk);
    let xonly = keypair.x_only_public_key().0.serialize();
    let prefix = match network {
        NetworkType::Mainnet => Prefix::Mainnet,
        NetworkType::Testnet => Prefix::Testnet,
        NetworkType::Simnet => Prefix::Simnet,
        NetworkType::Devnet => Prefix::Devnet,
    };
    Address::new(prefix, Version::PubKey, &xonly)
}

/// Hash dari string hex (sink tersimpan di state).
pub fn hash_from_str(s: &str) -> L1Result<Hash> {
    let bytes = hex::decode(s).map_err(|e| format!("hash hex: {e}"))?;
    // Hash::from_slice panic kalau panjang salah (state kosong / file korup).
    if bytes.len() != 32 {
        return Err(format!("hash harus 32 byte, dapat {}", bytes.len()));
    }
    Ok(Hash::from_slice(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_self_tx_satu_output_tanpa_dust() {
        let sk = secp256k1::SecretKey::from_slice(&[0x42u8; 32]).unwrap();
        let our = address_from_key(&sk, NetworkType::Mainnet);
        let utxos = vec![(TransactionOutpoint::new(Hash::from_slice(&[7u8; 32]), 0), dummy_entry(2_000_000_000))];
        let (tx, id) = L1::build_self_tx(&utxos, &our, vec![1, 2, 3], &sk, NetworkType::Mainnet).unwrap();
        assert_eq!(tx.outputs.len(), 1, "tanpa change: output kecil bikin storage mass ditolak node");
        assert!(tx.outputs[0].value < 2_000_000_000);
        assert_ne!(id, Hash::default());
    }

    #[test]
    fn hash_from_str_rejects_kosong_dan_pendek() {
        assert!(hash_from_str("").is_err());
        assert!(hash_from_str("aabb").is_err());
        assert!(hash_from_str(&hex::encode([7u8; 32])).is_ok());
    }

    #[test]
    fn transport_error_dikenali_bukan_error_logika() {
        // Persis pesan yang membanjiri log VPS saat node CEN restart.
        assert!(is_transport_error("RPC Server (remote error) -> WebSocket -> WebSocket is not connected"));
        assert!(is_transport_error("Connection refused (os error 111)"));
        assert!(is_transport_error("io error: Broken pipe"));
        assert!(!is_transport_error("block not found"));
        assert!(!is_transport_error("rpc->tx: invalid transaction"));
    }

    fn dummy_entry(amount: u64) -> UtxoEntry {
        UtxoEntry::new(amount, pay_to_address_script(&Address::new(Prefix::Mainnet, Version::PubKey, &[1u8; 32])), 1, false, None)
    }

    #[test]
    fn build_entry_tx_signs_and_hashes() {
        let sk = secp256k1::SecretKey::from_slice(&[0x42u8; 32]).unwrap();
        let our = address_from_key(&sk, NetworkType::Mainnet);
        let dest = Address::new(Prefix::Mainnet, Version::PubKey, &[2u8; 32]);
        let utxos = vec![(TransactionOutpoint::new(Hash::from_slice(&[7u8; 32]), 0), dummy_entry(2_000_000_000))];
        let payload = Deposit { l2_chain_id: 1337, amount: 1_000_000_000, l2_address: [3u8; 20] }.encode();
        let (tx, id) =
            L1::build_entry_tx(&utxos, &dest, &our, 1_000_000_000, 1_000, payload.clone(), &sk, NetworkType::Simnet).unwrap();
        assert_eq!(tx.payload, payload);
        assert_eq!(tx.inputs.len(), 1);
        assert_eq!(tx.inputs[0].signature_script.len(), 66, "OP_DATA_65 + sig64 + sighash type = 66 byte");
        assert_eq!(tx.outputs.len(), 2);
        assert_eq!(tx.outputs[0].value, 1_000_000_000);
        assert_eq!(tx.outputs[1].value, 2_000_000_000 - 1_000_000_000 - 1_000);
        assert_ne!(id, Hash::default());
        // id deterministik: bangun ulang, hash sama
        let (_, id2) = L1::build_entry_tx(&utxos, &dest, &our, 1_000_000_000, 1_000, payload, &sk, NetworkType::Simnet).unwrap();
        assert_eq!(id, id2);
    }

    #[test]
    fn entry_from_tx_rejects_amount_spoof() {
        let sk = secp256k1::SecretKey::from_slice(&[0x42u8; 32]).unwrap();
        let our = address_from_key(&sk, NetworkType::Mainnet);
        let dest = Address::new(Prefix::Mainnet, Version::PubKey, &[2u8; 32]);
        let utxos = vec![(TransactionOutpoint::new(Hash::default(), 0), dummy_entry(1_000_000))];
        // payload mengklaim 1_000_000_000 tapi output-0 hanya 1000
        let payload = Deposit { l2_chain_id: 1337, amount: 1_000_000_000, l2_address: [3u8; 20] }.encode();
        let (tx, _) = L1::build_entry_tx(&utxos, &dest, &our, 1_000, 1_000, payload, &sk, NetworkType::Simnet).unwrap();
        assert!(entry_from_tx(&tx, None).is_none(), "spoof amount harus ditolak");
        // payload jujur -> diterima
        let payload2 = Deposit { l2_chain_id: 1337, amount: 1_000, l2_address: [3u8; 20] }.encode();
        let (tx2, _) = L1::build_entry_tx(&utxos, &dest, &our, 1_000, 1_000, payload2, &sk, NetworkType::Simnet).unwrap();
        assert_eq!(entry_from_tx(&tx2, None).unwrap().amount, 1_000);
        // skrip tujuan salah -> deposit ditolak walau amount cocok
        let other = Address::new(Prefix::Mainnet, Version::PubKey, &[9u8; 32]);
        assert!(
            entry_from_tx(&tx2, Some(celenium_txscript::pay_to_address_script(&other).script())).is_none(),
            "tujuan bukan bridge harus ditolak"
        );
        assert!(
            entry_from_tx(&tx2, Some(celenium_txscript::pay_to_address_script(&dest).script())).is_some(),
            "tujuan bridge harus diterima"
        );
    }

    #[test]
    fn build_entry_tx_rejects_insufficient() {
        let sk = secp256k1::SecretKey::from_slice(&[0x42u8; 32]).unwrap();
        let our = address_from_key(&sk, NetworkType::Mainnet);
        let dest = Address::new(Prefix::Mainnet, Version::PubKey, &[2u8; 32]);
        let utxos = vec![(TransactionOutpoint::new(Hash::default(), 0), dummy_entry(500))];
        let payload = Deposit { l2_chain_id: 1337, amount: 400, l2_address: [3u8; 20] }.encode();
        let r = L1::build_entry_tx(&utxos, &dest, &our, 400, 1_000, payload, &sk, NetworkType::Simnet);
        assert!(r.is_err());
    }

    #[test]
    fn wei_to_pradha_menolak_dust_dan_overflow() {
        assert_eq!(wei_to_pradha(50_000_000_000_000_000).unwrap(), 5_000_000);
        assert!(wei_to_pradha(1).is_err(), "1 wei dust harus ditolak");
        assert!(wei_to_pradha(50_000_000_000_000_001).unwrap_err().contains("tidak kelipatan"));
        assert!(wei_to_pradha(u128::MAX).is_err(), "melebihi u64 pradha harus ditolak");
    }

    #[test]
    fn build_spk_tx_menolak_overflow_utxo() {
        let sk = secp256k1::SecretKey::from_slice(&[0x42u8; 32]).unwrap();
        let our = address_from_key(&sk, NetworkType::Mainnet);
        let dest = Address::new(Prefix::Mainnet, Version::PubKey, &[2u8; 32]);
        let utxos = vec![
            (TransactionOutpoint::new(Hash::from_slice(&[7u8; 32]), 0), dummy_entry(u64::MAX)),
            (TransactionOutpoint::new(Hash::from_slice(&[8u8; 32]), 0), dummy_entry(1)),
        ];
        let r = L1::build_spk_tx(
            &utxos,
            &celenium_txscript::pay_to_address_script(&dest),
            &our,
            1,
            1_000,
            vec![],
            &sk,
            NetworkType::Mainnet,
        );
        assert!(r.unwrap_err().contains("overflow"), "jumlah UTXO overflow harus error, bukan wrap");

        let one = vec![(TransactionOutpoint::new(Hash::from_slice(&[7u8; 32]), 0), dummy_entry(u64::MAX))];
        let r2 = L1::build_spk_tx(
            &one,
            &celenium_txscript::pay_to_address_script(&dest),
            &our,
            u64::MAX,
            1,
            vec![],
            &sk,
            NetworkType::Mainnet,
        );
        assert!(r2.unwrap_err().contains("overflow"), "wrap + fee overflow harus error");
    }
}
