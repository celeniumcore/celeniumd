//! Relayer Celenium L1 <-> EVM L2.
//!
//! Pola rujukan: igra-kas-bridge (payload Entry di transaksi UTXO L1) dan
//! kasplex/evm-l2-relayer (proxy JSON-RPC + wallet + klien pool).
//!
//! Jalur deposit:
//!   user -> tx UTXO L1 (payload CELVM) -> relayer pindai -> tx EVM ke
//!   kontrak jembatan L2 (deposit) -> L2 mengkredit.

pub mod covenant;
pub mod evm;
pub mod l1;
pub mod payload;
pub mod relayer;
pub mod signer;

use relayer::Config;

pub fn l1_network() -> celenium_wrpc_client::prelude::NetworkType {
    l1::network_from_env()
}

fn l1_prefix() -> celenium_addresses::Prefix {
    match l1_network() {
        celenium_wrpc_client::prelude::NetworkType::Mainnet => celenium_addresses::Prefix::Mainnet,
        celenium_wrpc_client::prelude::NetworkType::Testnet => celenium_addresses::Prefix::Testnet,
        celenium_wrpc_client::prelude::NetworkType::Simnet => celenium_addresses::Prefix::Simnet,
        celenium_wrpc_client::prelude::NetworkType::Devnet => celenium_addresses::Prefix::Devnet,
    }
}

fn config_from_env() -> Result<Config, String> {
    let evm_key_hex = std::env::var("RELAYER_EVM_KEY").map_err(|_| "RELAYER_EVM_KEY kosong (hex 32 byte)")?;
    let mut evm_key = [0u8; 32];
    let kb = hex::decode(evm_key_hex.trim()).map_err(|e| format!("RELAYER_EVM_KEY: {e}"))?;
    if kb.len() != 32 {
        return Err("RELAYER_EVM_KEY harus 32 byte".into());
    }
    evm_key.copy_from_slice(&kb);
    // Kunci kedua opsional untuk deposit 2-dari-2 V3; kalau diset, relayer menandatangani EIP-712.
    let signer_evm_key = match std::env::var("SIGNER_EVM_KEY") {
        Ok(hexv) => {
            let d = hex::decode(hexv.trim()).map_err(|e| format!("SIGNER_EVM_KEY: {e}"))?;
            if d.len() != 32 {
                return Err("SIGNER_EVM_KEY harus 32 byte (hex)".into());
            }
            let mut k = [0u8; 32];
            k.copy_from_slice(&d);
            Some(k)
        }
        Err(_) => None,
    };
    // B-2: bila SIGNER_URL diset, tanda tangan diambil dari layanan signer terpisah
    // (kunci signer tidak ada di proses relayer). SIGNER_EVM_KEY lokal tinggal fallback.
    let signer_url = std::env::var("SIGNER_URL").ok().filter(|s| !s.is_empty());
    let signer_token = std::env::var("SIGNER_TOKEN").ok().filter(|s| !s.is_empty());
    let bridge_hex = std::env::var("BRIDGE_ADDRESS").unwrap_or_else(|_| "0".repeat(40));
    let bb = hex::decode(&bridge_hex[bridge_hex.len() - 40..]).map_err(|e| format!("BRIDGE_ADDRESS: {e}"))?;
    let mut bridge = [0u8; 20];
    bridge.copy_from_slice(&bb);
    Ok(Config {
        wrpc: std::env::var("CELENIUM_WRPC").unwrap_or_else(|_| "ws://127.0.0.1:27110".into()),
        evm_rpc: std::env::var("EVM_RPC").unwrap_or_else(|_| "http://127.0.0.1:8545".into()),
        evm_key,
        signer_evm_key,
        signer_url,
        signer_token,
        bridge,
        l2_chain_id: std::env::var("L2_CHAIN_ID").ok().and_then(|s| s.parse().ok()).unwrap_or(1337),
        state_path: std::env::var("RELAYER_STATE").unwrap_or_else(|_| "relayer-state.db".into()),
        poll_ms: std::env::var("RELAYER_POLL_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(5_000),
        depth: std::env::var("L1_CONFIRM_DEPTH").ok().and_then(|s| s.parse().ok()).unwrap_or(6),
        receipt_timeout_ms: std::env::var("L2_RECEIPT_TIMEOUT_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(30_000),
        rbf_after_ms: std::env::var("L2_RBF_AFTER_MS").ok().and_then(|s| s.parse().ok()).unwrap_or(15_000),
        max_bumps: std::env::var("L2_MAX_RBF_BUMPS").ok().and_then(|s| s.parse().ok()).unwrap_or(3),
        bridge_l1_script: std::env::var("BRIDGE_L1_ADDRESS")
            .ok()
            .map(|a| {
                celenium_addresses::Address::try_from(a.as_str())
                    .map(|x| celenium_txscript::pay_to_address_script(&x).script().to_vec())
                    .map_err(|e| format!("BRIDGE_L1_ADDRESS tidak valid: {e}"))
            })
            .transpose()?,
        max_deposit: std::env::var("MAX_DEPOSIT_AMOUNT").ok().and_then(|s| s.parse().ok()).unwrap_or(1_000_000_000_000),
        gas_limit: std::env::var("EVM_GAS_LIMIT").ok().and_then(|s| s.parse().ok()).unwrap_or(300_000),
        max_fee: std::env::var("EVM_MAX_FEE").ok().and_then(|s| s.parse().ok()).unwrap_or(2_000_000_000),
        tip: std::env::var("EVM_TIP").ok().and_then(|s| s.parse().ok()).unwrap_or(1_000_000_000),
        anchor_every: std::env::var("ANCHOR_EVERY").ok().and_then(|s| s.parse().ok()).unwrap_or(0),
        anchor_confirmations: std::env::var("ANCHOR_CONFIRMATIONS").ok().and_then(|s| s.parse().ok()).unwrap_or(12),
        deposit_window_limit_wei: std::env::var("DEPOSIT_WINDOW_LIMIT_WEI").ok().and_then(|s| s.parse().ok()).unwrap_or(0),
        deposit_window_secs: std::env::var("DEPOSIT_WINDOW_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(86_400),
    })
}

/// Terima alamat CEN teks (cen69...) atau pubkey x-only 32 byte dari payload exit.
fn l1_dest_from_bytes(b: &[u8], prefix: celenium_addresses::Prefix) -> Option<celenium_addresses::Address> {
    if let Ok(s) = std::str::from_utf8(b) {
        if let Ok(a) = celenium_addresses::Address::try_from(s) {
            return Some(a);
        }
    }
    if b.len() == 32 {
        return Some(celenium_addresses::Address::new(prefix, celenium_addresses::Version::PubKey, b));
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");
    let code = match cmd {
        "scan" => {
            let cfg = config_from_env().expect("config");
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect");
                let info = l1.dag_info().await.expect("dag info");
                println!("L1: {} blok, sink {}", info.block_count, info.sink);
                let (watermark, found) = l1.scan(info.sink, cfg.depth, cfg.bridge_l1_script.as_deref()).await.expect("scan");
                println!("watermark {watermark}; deposit ditemukan: {}", found.len());
                for (txid, dep) in found {
                    println!("  {} -> 0x{} amount {}", txid, hex::encode(dep.l2_address), dep.amount);
                }
            });
            0
        }
        "scan-from" => {
            let cfg = config_from_env().expect("config");
            let h = args.get(2).expect("hash awal");
            let bytes = hex::decode(h).expect("hex");
            let from = celenium_consensus_core::Hash::from_slice(&bytes);
            // depth=1 supaya blok terbaru tetap ikut dipindai saat diagnosa manual
            let depth: usize = std::env::var("L1_SCAN_DEPTH").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect");
                match l1.scan(from, depth, cfg.bridge_l1_script.as_deref()).await {
                    Ok((w, found)) => {
                        println!("watermark {w}; deposit ditemukan: {}", found.len());
                        for (txid, dep) in found {
                            println!("  {} -> 0x{} amount {}", txid, hex::encode(dep.l2_address), dep.amount);
                        }
                    }
                    Err(e) => println!("scan error: {e}"),
                }
            });
            0
        }
        "signer" => {
            if let Err(e) = signer::serve() {
                eprintln!("signer gagal: {e}");
                std::process::exit(1);
            }
            0
        }
        "run" => {
            let cfg = config_from_env().expect("config");
            tokio::runtime::Runtime::new().unwrap().block_on(async { relayer::run(cfg).await.expect("relayer") });
            0
        }
        "build-tx" => {
            // build-tx <wrap_pradha> <dest_l1_addr> [--submit]
            let wrap: u64 = args.get(2).and_then(|s| s.parse().ok()).expect("wrap pradha");
            let dest = celenium_addresses::Address::try_from(args.get(3).expect("alamat tujuan").as_str()).expect("alamat");
            // flag boleh di posisi mana pun; sebelumnya harus tepat di indeks 4 sehingga
            // `build-tx <amt> <dest> <fee> --submit` dianggap tanpa submit.
            let submit = args.iter().any(|a| a == "--submit");
            // Transfer biasa jangan membawa payload: payload deposit = klaim saldo L2.
            let plain = args.iter().any(|a| a == "--plain");
            let cfg = config_from_env().expect("config");
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).unwrap();
            let network = l1_network();
            let our = l1::address_from_key(&sk, network);
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect");
                let utxos = l1.utxos(&our).await.expect("utxo");
                println!("alamat L1: {our} ({} utxo)", utxos.len());
                let dep = payload::Deposit { l2_chain_id: cfg.l2_chain_id, amount: wrap, l2_address: evm::address_from_key(&sk) };
                // Sama seperti anchor: utxo terbesar bisa terkunci tx lama di mempool L1.
                // Coba output berikutnya (maks 3) sebelum menyerah.
                let mut bad: Vec<String> = Vec::new();
                let mut last_err = String::new();
                for _ in 0..3 {
                    let avail: Vec<_> =
                        utxos.iter().filter(|(op, _)| !bad.contains(&op.transaction_id.to_string())).cloned().collect();
                    if avail.is_empty() {
                        break;
                    }
                    let chosen =
                        avail.iter().max_by_key(|(_, e)| e.amount).map(|(op, _)| op.transaction_id.to_string()).unwrap_or_default();
                    let payload_bytes = if plain { Vec::new() } else { dep.encode() };
                    // Fee lokal kadang lebih kecil dari taksiran node karena payload ikut
                    // compute mass. Pelajari angka wajib dari pesan tolak, rakit ulang, kirim lagi.
                    let mut fee_try = 0u64;
                    let mut accepted = false;
                    for _ in 0..4 {
                        let (tx, id) =
                            l1::L1::build_entry_tx(&avail, &dest, &our, wrap, fee_try, payload_bytes.clone(), &sk, l1_network())
                                .expect("build tx");
                        println!("txid: {id}");
                        println!("fee: {} pradha (minta {fee_try})", l1::auto_fee(&tx, l1_network()));
                        let rpc: celenium_rpc_core::model::tx::RpcTransaction = (&tx).into();
                        println!("tx json: {}", serde_json::to_string(&rpc).unwrap_or_default());
                        if !submit {
                            accepted = true;
                            break;
                        }
                        match l1.submit(&tx).await {
                            Ok(resp) => {
                                // respons RPC bisa membawa error di dalam payload (bukan status), jadi cetak apa adanya
                                println!("submit resp: {resp}");
                                println!("terkirim");
                                accepted = true;
                                break;
                            }
                            Err(e) if e.to_lowercase().contains("already spent") => {
                                println!("utxo {chosen} terkunci, coba berikutnya");
                                bad.push(chosen.clone());
                                last_err = e;
                                break;
                            }
                            Err(e) if e.contains("required amount of") => {
                                let need = e
                                    .split("required amount of ")
                                    .nth(1)
                                    .and_then(|s| s.split_whitespace().next())
                                    .and_then(|s| s.parse::<u64>().ok())
                                    .unwrap_or(0);
                                if need == 0 {
                                    panic!("submit gagal: {e}");
                                }
                                fee_try = need + 100;
                                println!("fee kurang; ulang dengan {fee_try}");
                            }
                            Err(e) => panic!("submit gagal: {e}"),
                        }
                    }
                    if accepted {
                        break;
                    }
                }
                if !last_err.is_empty() && bad.len() >= utxos.len() {
                    panic!("semua utxo terkunci: {last_err}");
                }
            });
            0
        }
        "utxo" => {
            // Diagnostik saldo L1: hanya membaca, tidak mengirim transaksi.
            let cfg = config_from_env().expect("config");
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).unwrap();
            let network = l1_network();
            let our = l1::address_from_key(&sk, network);
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect");
                let utxos = l1.utxos(&our).await.expect("utxo");
                let mut total: u64 = 0;
                println!("alamat L1: {our} ({} utxo)", utxos.len());
                for (op, e) in &utxos {
                    total = total.saturating_add(e.amount);
                    println!("  {}:{}  amount {}  daa {}", op.transaction_id, op.index, e.amount, e.block_daa_score);
                }
                println!("total: {total} pradha");
            });
            0
        }
        "exits" => {
            // Baca ExitRequested di L2 yang sudah final, bayar sekali per exitId.
            // pakai: exits [from_block] [--submit]
            let from_block: u64 = args.iter().skip(1).find_map(|a| a.parse().ok()).unwrap_or(0);
            let submit = args.iter().any(|a| a == "--submit");
            if args.iter().any(|a| a == "--force") {
                println!("--force sudah dihapus: payout yang sudah paid/pending tidak boleh dilewati proteksi");
                return;
            }
            let cfg = config_from_env().expect("config");
            let evm = evm::EvmRpc::new(&cfg.evm_rpc);
            let topic = format!("0x{}", hex::encode(evm::keccak256(b"ExitRequested(address,uint256,bytes,uint64)")));
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).expect("key");
            let network = l1_network();
            let our = l1::address_from_key(&sk, network);
            let prefix = l1_prefix();
            let confirmations: u64 = std::env::var("L2_CONFIRMATIONS").ok().and_then(|s| s.parse().ok()).unwrap_or(12);
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect L1");
                match evm.code_at(&cfg.bridge).await {
                    Ok(0) => { println!("bridge {} tidak punya kode — payout dibatalkan", hex::encode(cfg.bridge)); return; }
                    Ok(n) => println!("bridge {} ok ({n} byte runtime)", hex::encode(cfg.bridge)),
                    Err(e) => { println!("cek kode bridge gagal: {e}"); return; }
                }
                let latest = evm.block_number().await.expect("blockNumber");
                let safe = latest.saturating_sub(confirmations);
                if safe < from_block {
                    println!("belum final: latest {latest}, butuh {confirmations} konfirmasi (batas {safe})");
                    return;
                }
                let logs = evm.logs(from_block, safe, &cfg.bridge, &topic).await.expect("logs");
                println!("exit final s/d blok {safe} dari {latest} ({confirmations} konfirmasi): {} log", logs.len());
                // Kunci state selama baca-ubah-tulis supaya tidak balapan dengan loop service.
                let _state_lock = relayer::lock_state(&cfg.state_path).expect("lock state");
                let mut st = match relayer::State::load(&cfg.state_path) {
                    Ok(s) => s,
                    Err(e) => { println!("state db error: {e}"); return; }
                };
                // X-9: segarkan pemeriksaan reorg L1 untuk SEMUA deposit sebelum payout.
                // State daemon bisa belum memeriksa deposit yang baru orphan; CLI tidak
                // boleh membayar exit berdasarkan daftar orphan yang basi.
                match relayer::reconcile_processed_reorg_all(&l1, &mut st).await {
                    Ok(n) => {
                        if n > 0 {
                            println!("CRITICAL: {n} deposit L1 baru terdeteksi ORPHAN saat cek exit");
                        }
                        if let Err(e) = st.save(&cfg.state_path) {
                            println!("CRITICAL: gagal menyimpan hasil cek reorg: {e} — payout exit ditolak");
                            return;
                        }
                    }
                    Err(e) => {
                        println!("CRITICAL: cek reorg L1 gagal: {e} — payout exit ditolak (fail-closed)");
                        return;
                    }
                }
                // X-9: reorg L1 dalam sudah membuat deposit credited orphan. Jangan bayar
                // exit baru sampai operator merekonsiliasi dampaknya (fail-closed).
                if st.has_unresolved_orphans() {
                    println!(
                        "CRITICAL: {} deposit L1 orphan belum direkonsiliasi — payout exit ditolak (fail-closed)",
                        st.unresolved_orphans().len()
                    );
                    for d in st.unresolved_orphans() {
                        println!("  deposit {} blok {} DAA {}", d.txid, d.block_hash, d.daa_score);
                    }
                    return;
                }
                // Payout pending yang sudah masuk UTXO set L1 dipromosikan ke paid.
                let promoted = relayer::reconcile_pending_exits(&cfg, &l1, &mut st).await;
                if promoted > 0 {
                    println!("{promoted} payout pending terkonfirmasi di L1 -> paid");
                    if let Err(e) = st.save(&cfg.state_path) {
                        println!("CRITICAL: gagal menyimpan promosi pending: {e} — payout exit ditolak");
                        return;
                    }
                }
                for lg in &logs {
                    let data = lg["data"].as_str().unwrap_or("0x").trim_start_matches("0x");
                    let bytes = hex::decode(data).unwrap_or_default();
                    let Some((amount, l1addr, id)) = evm::decode_exit_log(&bytes) else {
                        println!("log tidak ter-decode");
                        continue;
                    };
                    if st.paid_exits.contains(&id) {
                        println!("exit {id}: sudah dibayar, dilewati");
                        continue;
                    }
                    if let Some(p) = st.pending_exits.iter().find(|p| p.id == id) {
                        println!("exit {id}: payout PENDING (txid {}), dilewati — verifikasi di L1 dulu", p.txid);
                        continue;
                    }
                    // Fase C-lite: payout hanya sah bila blok exit tercakup anchor DA yang
                    // sudah dikirim ke L1 DAN hash/stateRoot anchor itu masih cocok dengan
                    // chain L2 canonik. Reorg / belum anchor = tunda (fail-closed).
                    let Some(exit_block) = lg["blockNumber"].as_str().and_then(|s| u64::from_str_radix(s.trim_start_matches("0x"), 16).ok()) else {
                        println!("exit {id}: log tanpa blockNumber, dilewati");
                        continue;
                    };
                    let Some(anchor) = relayer::anchor_for_exit(&st.anchors, exit_block) else {
                        if let Some(cover) = st.anchors.iter().filter(|a| a.number >= exit_block).min_by_key(|a| a.number) {
                            println!("exit {id}: menunggu konfirmasi L1 anchor {} (txid {})", cover.number, cover.l1_txid);
                        } else {
                            println!("exit {id}: menunggu anchor L2 (blok {exit_block} > anchor tercatat {})", st.last_anchor);
                        }
                        continue;
                    };
                    match evm.block_header(anchor.number).await {
                        Ok((n, h, r)) if n == anchor.number && hex::encode(h) == anchor.hash && hex::encode(r) == anchor.state_root => {}
                        Ok(_) => {
                            println!("exit {id}: CRITICAL anchor {} tidak cocok dengan chain L2 (reorg?) — payout ditolak", anchor.number);
                            continue;
                        }
                        Err(e) => {
                            println!("exit {id}: gagal verifikasi anchor {}: {e} — payout ditolak", anchor.number);
                            continue;
                        }
                    }
                    let Some(dest) = l1_dest_from_bytes(&l1addr, prefix) else {
                        println!("exit {id}: alamat L1 tidak valid ({} B)", l1addr.len());
                        continue;
                    };
                    let l2_txid = lg["transactionHash"].as_str()
                        .and_then(|h| hex::decode(h.trim_start_matches("0x")).ok())
                        .and_then(|b| <[u8; 32]>::try_from(b).ok())
                        .unwrap_or([0u8; 32]);

                    // UTXO diambil ulang per payout: satu batch bisa berisi >1 exit.
                    let utxos = l1.utxos(&our).await.expect("utxo");
                    if utxos.is_empty() {
                        println!("exit {id}: amount {amount} -> GAGAL, saldo L1 kosong");
                        continue;
                    }
                    // Kontrak L2 memakai wei; L1 memakai pradha. Tolak amount yang
                    // tidak habis dibagi 1 pradha: jangan memotong dust diam-diam.
                    let amount_pradha = match l1::wei_to_pradha(amount) {
                        Ok(a) if a > 0 => a,
                        Ok(_) => {
                            println!("exit {id}: amount {amount} wei terlalu kecil untuk L1");
                            continue;
                        }
                        Err(e) => {
                            println!("exit {id}: amount tidak valid: {e} — payout ditolak");
                            continue;
                        }
                    };
                    let rec = payload::ExitReceipt { exit_id: id, amount: amount_pradha, l2_txid, l1_address: l1addr.clone() };
                    match l1::L1::build_entry_tx(&utxos, &dest, &our, amount_pradha, 0, rec.encode(), &sk, l1_network()) {
                        Ok((tx, id_tx)) => {
                            println!("exit {id}: amount {amount} -> {dest} | payout txid {id_tx}");
                            if submit {
                                // Write-ahead: catat payout sebagai pending SEBELUM broadcast.
                                // Crash di jendela submit tidak lagi menghilangkan jejak (txid tersimpan),
                                // dan entri pending sengaja TIDAK diulang otomatis (anti dobel bayar).
                                st.pending_exits.retain(|p| p.id != id);
                                st.pending_exits.push(relayer::PendingExit { id, txid: format!("{id_tx}") });
                                if let Err(e) = st.save(&cfg.state_path) {
                                    println!("CRITICAL: gagal menyimpan payout pending: {e} — TIDAK dibroadcast");
                                    continue;
                                }
                                match l1.submit(&tx).await {
                                    Ok(h) => {
                                        // C-3: JANGAN tandai paid di sini. Submit Ok != diterima rantai.
                                        // Entri tetap pending; reconcile_pending_exits memindahkan ke
                                        // paid setelah tx payout terlihat di UTXO set L1.
                                        println!("  terkirim ke L1: {h}; menunggu terlihat di UTXO set L1 sebelum paid");
                                    }
                                    Err(e) => println!(
                                        "  submit GAGAL: {e} — exit {id} tetap PENDING (txid {id_tx}); cek L1 dulu, jangan ulang otomatis"
                                    ),
                                }
                            }
                        }
                        Err(e) => println!("exit {id}: build payout GAGAL: {e}"),
                    }
                }
            });
            0
        }

        "anchors" => {
            // Verifikasi payload DA di L1: anchors [from_hash]
            let cfg = config_from_env().expect("config");
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect L1");
                let from = match args.get(2) {
                    Some(h) => l1::hash_from_str(h).expect("from hash"),
                    None => {
                        let st = match relayer::State::load(&cfg.state_path) {
                            Ok(s) => s,
                            Err(e) => { println!("state db error: {e}"); return; }
                        };
                        l1::hash_from_str(&st.last_sink).expect("last_sink")
                    }
                };
                let info = l1.dag_info().await.expect("dag info");
                println!("L1: {} blok, sink {}", info.block_count, info.sink);
                let (watermark, found) = l1.scan_anchors(from, cfg.depth).await.expect("scan anchor");
                println!("watermark {watermark}; anchor ditemukan: {}", found.len());
                for (txid, a) in found {
                    println!(
                        "  {txid} chain {} blok {} hash 0x{} root 0x{}",
                        a.l2_chain_id,
                        a.number,
                        hex::encode(a.block_hash),
                        hex::encode(a.state_root)
                    );
                }
            });
            0
        }

        "anchor" => {
            // Catat state root + hash blok L2 final ke payload L1 (DA anchor).
            // pakai: anchor [l2_block]
            let cfg = config_from_env().expect("config");
            let evm = evm::EvmRpc::new(&cfg.evm_rpc);
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).expect("key");
            let network = l1_network();
            let our = l1::address_from_key(&sk, network);
            let confirmations: u64 = std::env::var("L2_CONFIRMATIONS").ok().and_then(|s| s.parse().ok()).unwrap_or(12);
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect L1");
                let latest = evm.block_number().await.expect("blockNumber");
                let safe = latest.saturating_sub(confirmations);
                let want: u64 = args.iter().skip(1).find_map(|a| a.parse().ok()).unwrap_or(safe);
                if want > safe {
                    println!("blok {want} belum final (batas {safe})");
                    return;
                }
                let (number, hash, root) = evm.block_header(want).await.expect("header");
                let a = payload::Anchor { l2_chain_id: cfg.l2_chain_id, number, block_hash: hash, state_root: root };
                let utxos = l1.utxos(&our).await.expect("utxo");
                if utxos.is_empty() {
                    println!("saldo L1 kosong untuk anchor");
                    return;
                }
                match l1::L1::build_entry_tx(&utxos, &our, &our, 1, 0, a.encode(), &sk, l1_network()) {
                    Ok((tx, id)) => {
                        println!("anchor blok {number} hash 0x{} root 0x{} | txid {id}", hex::encode(hash), hex::encode(root));
                        match l1.submit(&tx).await {
                            Ok(h) => println!("  terkirim ke L1: {h}"),
                            Err(e) => println!("  submit GAGAL: {e}"),
                        }
                    }
                    Err(e) => println!("build anchor GAGAL: {e}"),
                }
            });
            0
        }

        "orphans" => {
            // Tampilkan deposit orphan (X-9) yang menahan payout/deposit.
            let cfg = config_from_env().expect("config");
            match relayer::State::load(&cfg.state_path) {
                Ok(st) => {
                    let open = st.unresolved_orphans();
                    println!("deposit tercatat: {}; orphan belum direkonsiliasi: {}", st.deposits.len(), open.len());
                    for d in open {
                        println!("  OPEN {} blok {} DAA {}", d.txid, d.block_hash, d.daa_score);
                    }
                    for d in st.deposits.iter().filter(|d| d.orphaned && d.resolved) {
                        println!("  RESOLVED {} blok {}", d.txid, d.block_hash);
                    }
                }
                Err(e) => println!("state db error: {e}"),
            }
            0
        }

        "resolve-orphan" => (|| -> i32 {
            // resolve-orphan <txid> --yes
            // Hanya menandai sudah direkonsiliasi operator; TIDAK mengembalikan kredit L2.
            let txid = args.get(2).expect("txid").clone();
            let yes = args.iter().any(|a| a == "--yes");
            if !yes {
                println!("butuh --yes; rekonsiliasi dulu dampak orphan (cadangan L1/kredit L2) sebelum membuka gerbang");
                return 1;
            }
            let cfg = config_from_env().expect("config");
            let _state_lock = relayer::lock_state(&cfg.state_path).expect("lock state");
            let mut st = relayer::State::load(&cfg.state_path).expect("state");
            let Some(d) = st.deposits.iter_mut().find(|d| d.txid == txid && d.orphaned) else {
                println!("orphan {txid} tidak ditemukan");
                return 1;
            };
            d.resolved = true;
            match st.save(&cfg.state_path) {
                Ok(()) => {
                    println!("orphan {txid} ditandai resolved; sisa open: {}", st.unresolved_orphans().len());
                    0
                }
                Err(e) => {
                    println!("gagal simpan state: {e}");
                    1
                }
            }
        })(),

        "keygen" => {
            // keygen [simnet|testnet|devnet|mainnet]
            let which = args.get(2).map(|s| s.as_str()).unwrap_or("mainnet");
            let net = match which {
                "simnet" => celenium_wrpc_client::prelude::NetworkType::Simnet,
                "testnet" => celenium_wrpc_client::prelude::NetworkType::Testnet,
                "devnet" => celenium_wrpc_client::prelude::NetworkType::Devnet,
                _ => celenium_wrpc_client::prelude::NetworkType::Mainnet,
            };
            let sk = secp256k1::SecretKey::new(&mut secp256k1::rand::thread_rng());
            println!("network {which}");
            println!("secret 0x{}", hex::encode(sk.secret_bytes()));
            println!("addr   {}", l1::address_from_key(&sk, net));
            0
        }

        "split" => {
            // split [mainnet] — pecah UTXO jadi dua bagian sebanding. Payout withdraw butuh
            // >=2 input: storage mass CEN dihitung dari selisih output terhadap input, jadi
            // satu input besar selalu melewati batas 500.000 (terukur 520k-2,1jt).
            let which = args.get(2).map(|s| s.as_str()).unwrap_or("mainnet");
            let net = match which {
                "simnet" => celenium_wrpc_client::prelude::NetworkType::Simnet,
                "testnet" => celenium_wrpc_client::prelude::NetworkType::Testnet,
                "devnet" => celenium_wrpc_client::prelude::NetworkType::Devnet,
                _ => celenium_wrpc_client::prelude::NetworkType::Mainnet,
            };
            let cfg = config_from_env().expect("config");
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).expect("key");
            let our = l1::address_from_key(&sk, net);
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect L1");
                let utxos = l1.utxos(&our).await.expect("utxo");
                let total: u64 = utxos.iter().map(|(_, e)| e.amount).sum();
                if utxos.len() >= 2 {
                    println!("sudah {} utxo ({total} pradha), tidak perlu split", utxos.len());
                    return;
                }
                let half = total / 2;
                match l1::L1::build_entry_tx(&utxos, &our, &our, half, 0, Vec::new(), &sk, net) {
                    Ok((tx, _id)) => {
                        println!("split {total} pradha -> 2 x ~{half}");
                        match l1.submit(&tx).await {
                            Ok(_) => println!("terkirim; tunggu 1 blok lalu exits --submit"),
                            Err(e) => println!("submit gagal: {e}"),
                        }
                    }
                    Err(e) => println!("build gagal: {e}"),
                }
            });
            0
        }
        "covenant-lock" => {
            // covenant-lock <amount_pradha> <alamat_tujuan> [mainnet|devnet] [--submit]
            // Membiayai pool yang skripnya memaksa payout hanya ke <alamat_tujuan> dan
            // kembalian hanya ke kunci operator. Setelah ini, pool tidak bisa disapu
            // siapa pun — termasuk relayer.
            let amount: u64 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(0);
            let dest_str = args.get(3).cloned().unwrap_or_default();
            let which = args.get(4).map(|s| s.as_str()).unwrap_or("mainnet");
            let submit = args.iter().any(|a| a == "--submit");
            let net = match which {
                "simnet" => celenium_wrpc_client::prelude::NetworkType::Simnet,
                "testnet" => celenium_wrpc_client::prelude::NetworkType::Testnet,
                "devnet" => celenium_wrpc_client::prelude::NetworkType::Devnet,
                _ => celenium_wrpc_client::prelude::NetworkType::Mainnet,
            };
            let dest = match celenium_addresses::Address::try_from(dest_str.as_str()) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("alamat tujuan tidak valid: {e}");
                    std::process::exit(1);
                }
            };
            if amount == 0 {
                eprintln!("pakai: covenant-lock <amount_pradha> <alamat_tujuan> [net] [--submit]");
                std::process::exit(1);
            }
            let cfg = config_from_env().expect("config");
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).expect("key");
            let our = l1::address_from_key(&sk, net);
            let dest_spk = celenium_txscript::pay_to_address_script(&dest);
            let operator_spk = celenium_txscript::pay_to_address_script(&our);
            let pool = covenant::pool_spk_rules(&dest_spk);
            let hex: String = pool.script().iter().map(|b| format!("{b:02x}")).collect();
            println!("aturan covenant ({} byte): 0x{hex}", pool.script().len());
            // Output harus berbentuk standar; aturan di atas dibungkus P2SH.
            let pool = celenium_txscript::standard::pay_to_script_hash_script(pool.script());
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect L1");
                let utxos = l1.utxos(&our).await.expect("utxo");
                // Cadangan fee: jangan habiskan UTXO yang dipakai anchor sebagai fee.
                // Kejadian 13 Des: pool didanai dari UTXO fee sehingga anchor macet.
                const RESERVE: u64 = 500_000;
                let total: u64 = utxos.iter().map(|(_, e)| e.amount).sum();
                let allow_fee = args.iter().any(|a| a == "--allow-fee-utxo");
                if total.saturating_sub(amount) < RESERVE && !allow_fee {
                    println!(
                        "ditolak: sisa {} pradha < cadangan fee {}; saldo L1 dipakai anchor. Tambah --allow-fee-utxo hanya bila relayer memang akan dimatikan.",
                        total.saturating_sub(amount), RESERVE
                    );
                    return;
                }
                match l1::L1::build_spk_tx(&utxos, &pool, &our, amount, 0, Vec::new(), &sk, net) {
                    Ok((tx, id)) => {
                        println!("tx {} -> pool {amount} pradha", id);
                        if submit {
                            match l1.submit(&tx).await {
                                Ok(txid) => println!("terkirim {txid}"),
                                Err(e) => println!("submit gagal: {e}"),
                            }
                        } else {
                            println!("belum dikirim (tambah --submit)");
                        }
                    }
                    Err(e) => println!("build gagal: {e}"),
                }
            });
            0
        }
        "covenant-spend" => {
            // covenant-spend <txid_pendanaan> <nilai_pool> <alamat_payout> <alamat_terkunci> [net] [--submit]
            // Input = UTXO pool (tanpa tanda tangan, skripnya tak butuh CHECKSIG);
            // dua output: payout dan kembalian ke operator. Kalau <alamat_payout>
            // berbeda dari <alamat_terkunci>, node harus menolak.
            use celenium_consensus_core::tx::{Transaction, TransactionInput, TransactionOutpoint, TransactionOutput, UtxoEntry};
            let txid_s = args.get(2).cloned().unwrap_or_default();
            let pool_value: u64 = args.get(3).and_then(|a| a.parse().ok()).unwrap_or(0);
            let payout_s = args.get(4).cloned().unwrap_or_default();
            let locked_s = args.get(5).cloned().unwrap_or_default();
            let which = args.get(6).map(|s| s.as_str()).unwrap_or("mainnet");
            let submit = args.iter().any(|a| a == "--submit");
            let net = match which {
                "simnet" => celenium_wrpc_client::prelude::NetworkType::Simnet,
                "testnet" => celenium_wrpc_client::prelude::NetworkType::Testnet,
                _ => celenium_wrpc_client::prelude::NetworkType::Mainnet,
            };
            let payout = match celenium_addresses::Address::try_from(payout_s.as_str()) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("alamat payout tidak valid: {e}");
                    std::process::exit(1);
                }
            };
            let locked = match celenium_addresses::Address::try_from(locked_s.as_str()) {
                Ok(a) => a,
                Err(e) => {
                    eprintln!("alamat terkunci tidak valid: {e}");
                    std::process::exit(1);
                }
            };
            let cfg = config_from_env().expect("config");
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).expect("key");
            let our = l1::address_from_key(&sk, net);
            let operator_spk = celenium_txscript::pay_to_address_script(&our);
            let rules = covenant::pool_spk_rules(&celenium_txscript::pay_to_address_script(&locked));
            let pool = celenium_txscript::standard::pay_to_script_hash_script(rules.script());
            let sig_script = celenium_txscript::standard::pay_to_script_hash_signature_script(rules.script().to_vec(), vec![])
                .expect("redeem script kanonik");
            let fbytes = match hex::decode(txid_s.trim()) {
                Ok(b) if b.len() == 32 => b,
                _ => {
                    eprintln!("txid bukan hex 32 byte");
                    std::process::exit(1);
                }
            };
            let funding = celenium_consensus_core::Hash::from_slice(&fbytes);
            let fee = 1_000u64;
            let payout_amount = pool_value.saturating_sub(fee);
            let tx = Transaction::new(
                0,
                vec![TransactionInput {
                    previous_outpoint: TransactionOutpoint { transaction_id: funding, index: 0 },
                    signature_script: sig_script.clone(),
                    sequence: 0,
                    compute_commit: celenium_consensus_core::mass::units::ComputeBudget(0).into(),
                }],
                vec![TransactionOutput::new(payout_amount, celenium_txscript::pay_to_address_script(&payout))],
                0,
                Default::default(),
                0,
                vec![],
            );
            println!("tx {} payout {} pradha", tx.id(), payout_amount);
            let utxo = UtxoEntry::new(pool_value, pool, 0, false, None);
            let _ = utxo;
            if submit {
                tokio::runtime::Runtime::new().unwrap().block_on(async {
                    let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect L1");
                    match l1.submit(&tx).await {
                        Ok(txid) => println!("DITERIMA node {txid}"),
                        Err(e) => println!("DITOLAK node: {e}"),
                    }
                });
            } else {
                println!("belum dikirim (tambah --submit)");
            }
            0
        }
        "balance" => {
            // balance [simnet|testnet|devnet|mainnet] — UTXO yang bisa dibelanjakan
            let which = args.get(2).map(|s| s.as_str()).unwrap_or("mainnet");
            let net = match which {
                "simnet" => celenium_wrpc_client::prelude::NetworkType::Simnet,
                "testnet" => celenium_wrpc_client::prelude::NetworkType::Testnet,
                "devnet" => celenium_wrpc_client::prelude::NetworkType::Devnet,
                _ => celenium_wrpc_client::prelude::NetworkType::Mainnet,
            };
            let cfg = config_from_env().expect("config");
            let sk = secp256k1::SecretKey::from_slice(&cfg.evm_key).expect("key");
            let our = l1::address_from_key(&sk, net);
            tokio::runtime::Runtime::new().unwrap().block_on(async {
                let l1 = l1::L1::connect(&cfg.wrpc).await.expect("connect L1");
                match l1.utxos(&our).await {
                    Ok(u) => {
                        let total: u64 = u.iter().map(|(_, e)| e.amount).sum();
                        println!("alamat {our}");
                        println!("utxo {} | total {} pradha ({} CEN)", u.len(), total, total as f64 / 1e8);
                    }
                    Err(e) => println!("gagal baca utxo: {e}"),
                }
            });
            0
        }

        _ => {
            eprintln!("pakai: celenium-evm-relayer <demo|exits [from_block]|scan|run|build-tx <amount> <dest> [--submit]>");
            1
        }
    };
    std::process::exit(code);
}
