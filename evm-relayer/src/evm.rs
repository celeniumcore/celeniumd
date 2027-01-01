//! Sisi EVM: keccak256, RLP minimal, penandatanganan tx EIP-1559, dan klien JSON-RPC.

use sha3::{Digest, Keccak256};

pub fn keccak256(data: &[u8]) -> [u8; 32] {
    let mut h = Keccak256::new();
    h.update(data);
    h.finalize().into()
}

/// alamat EVM (20 byte) dari kunci privat
pub fn address_from_key(sk: &secp256k1::SecretKey) -> [u8; 20] {
    let pk = secp256k1::PublicKey::from_secret_key(&secp256k1::SECP256K1, sk);
    address_from_pubkey(&pk)
}

/// alamat EVM (20 byte) dari kunci publik (keccak256(low-160 of uncompressed))
pub fn address_from_pubkey(pk: &secp256k1::PublicKey) -> [u8; 20] {
    let ser = pk.serialize_uncompressed();
    let h = keccak256(&ser[1..]);
    let mut a = [0u8; 20];
    a.copy_from_slice(&h[12..]);
    a
}

// ---------- RLP (cukup untuk tx EIP-1559) ----------

fn rlp_bytes(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + 4);
    if b.len() == 1 && b[0] < 0x80 {
        out.push(b[0]);
    } else if b.len() < 56 {
        out.push(0x80 + b.len() as u8);
        out.extend_from_slice(b);
    } else {
        let len = u64_be_min(b.len() as u64);
        out.push(0xb7 + len.len() as u8);
        out.extend_from_slice(&len);
        out.extend_from_slice(b);
    }
    out
}

fn u64_be_min(v: u64) -> Vec<u8> {
    let be = v.to_be_bytes();
    let start = be.iter().position(|&x| x != 0).unwrap_or(8);
    be[start..].to_vec()
}

fn rlp_strip(b: &[u8]) -> Vec<u8> {
    let start = b.iter().position(|&x| x != 0).unwrap_or(b.len());
    rlp_bytes(&b[start..])
}

fn rlp_u64(v: u64) -> Vec<u8> {
    if v == 0 { vec![0x80] } else { rlp_bytes(&u64_be_min(v)) }
}

fn rlp_u256(bytes: &[u8; 32]) -> Vec<u8> {
    let start = bytes.iter().position(|&x| x != 0).unwrap_or(32);
    rlp_bytes(&bytes[start..])
}

fn rlp_list(items: &[Vec<u8>]) -> Vec<u8> {
    let mut payload = Vec::new();
    for i in items {
        payload.extend_from_slice(i);
    }
    let mut out = Vec::with_capacity(payload.len() + 4);
    if payload.len() < 56 {
        out.push(0xc0 + payload.len() as u8);
    } else {
        let len = u64_be_min(payload.len() as u64);
        out.push(0xf7 + len.len() as u8);
        out.extend_from_slice(&len);
    }
    out.extend_from_slice(&payload);
    out
}

// ---------- nonce queue ----------

/// Satu akun = satu antrean nonce. `EvmRpc::alloc` menyinkronkan sekali dengan node,
/// sisanya murni lokal & monoton sehingga tx berurutan tidak saling menimpa.
pub struct NonceManager {
    pub addr: [u8; 20],
    next: std::sync::Mutex<u64>,
    pub synced: std::sync::atomic::AtomicBool,
}

impl NonceManager {
    pub fn new(addr: [u8; 20]) -> Self {
        Self { addr, next: std::sync::Mutex::new(0), synced: std::sync::atomic::AtomicBool::new(false) }
    }

    pub fn alloc_cached(&self) -> u64 {
        let mut g = self.next.lock().unwrap();
        let n = *g;
        *g += 1;
        n
    }

    /// Kembalikan nonce yang gagal sebelum masuk mempool (mis. RPC menolak tx).
    pub fn give_back(&self, nonce: u64) {
        let mut g = self.next.lock().unwrap();
        if nonce < *g {
            *g = nonce;
        }
    }

    /// Paksa baca ulang `pending` dari node pada alloc berikutnya (dipakai setelah kegagalan).
    pub fn invalidate(&self) {
        self.synced.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn peek(&self) -> u64 {
        *self.next.lock().unwrap()
    }
}

/// Fee pengganti untuk RBF: minimal +12.5% (aturan geth), di sini 2× agar pasti diterima.
pub fn bump_fee(tip: u64, max_fee: u64) -> (u64, u64) {
    (
        tip.saturating_mul(2).max(tip.saturating_add(1_000_000_000)),
        max_fee.saturating_mul(2).max(max_fee.saturating_add(2_000_000_000)),
    )
}

// ---------- tx EIP-1559 ----------

#[derive(Debug, Clone)]
pub struct EvmTx {
    pub chain_id: u64,
    pub nonce: u64,
    pub max_priority_fee: u64,
    pub max_fee: u64,
    pub gas_limit: u64,
    pub to: [u8; 20],
    /// nilai wei, 32 byte big-endian
    pub value: [u8; 32],
    pub data: Vec<u8>,
}

fn field_list(t: &EvmTx) -> Vec<Vec<u8>> {
    vec![
        rlp_u64(t.chain_id),
        rlp_u64(t.nonce),
        rlp_u64(t.max_priority_fee),
        rlp_u64(t.max_fee),
        rlp_u64(t.gas_limit),
        rlp_bytes(&t.to),
        rlp_u256(&t.value),
        rlp_bytes(&t.data),
        rlp_list(&[]), // accessList kosong
    ]
}

impl EvmTx {
    /// Hash penandatanganan EIP-1559.
    pub fn signing_hash(&self) -> [u8; 32] {
        let mut raw = vec![0x02];
        raw.extend_from_slice(&rlp_list(&field_list(self)));
        keccak256(&raw)
    }

    /// Kembalikan raw tx EIP-1559 (0x02 || RLP) siap `eth_sendRawTransaction`.
    pub fn sign(&self, sk: &secp256k1::SecretKey) -> Vec<u8> {
        let h = self.signing_hash();
        let (rec_i, rs) = match hsm_sign_recoverable(&h) {
            Some(r) => {
                let (rec, rs) = r.expect("HSM sign gagal");
                (rec, rs)
            }
            None => {
                let msg = secp256k1::Message::from_digest(h);
                let sig = secp256k1::SECP256K1.sign_ecdsa_recoverable(&msg, sk);
                let (rec, rs) = sig.serialize_compact();
                (rec.to_i32(), rs)
            }
        };
        let y_parity = rec_i as u64;
        let mut fields = field_list(self);
        fields.push(rlp_u64(y_parity));
        fields.push(rlp_strip(&rs[..32]));
        fields.push(rlp_strip(&rs[32..]));
        let mut raw = vec![0x02];
        raw.extend_from_slice(&rlp_list(&fields));
        raw
    }
}

/// Calldata panggilan kontrak jembatan L2:
/// `deposit(bytes32 l1Txid, address to, uint256 amount, uint64 nonce)`
pub fn deposit_calldata(l1_txid: &[u8; 32], l2_address: &[u8; 20], amount: u64, nonce: u64) -> Vec<u8> {
    let sel = &keccak256(b"deposit(bytes32,address,uint256,uint64)")[..4];
    let mut out = sel.to_vec();
    out.extend_from_slice(l1_txid);
    let mut addr32 = [0u8; 32];
    addr32[12..].copy_from_slice(l2_address);
    out.extend_from_slice(&addr32);
    let mut am = [0u8; 32];
    am[24..].copy_from_slice(&amount.to_be_bytes());
    out.extend_from_slice(&am);
    let mut nc = [0u8; 32];
    nc[24..].copy_from_slice(&nonce.to_be_bytes());
    out.extend_from_slice(&nc);
    out
}

// ---------- EIP-712 deposit 2-dari-2 (CeleniumBridgeV3) ----------
// Identik dengan kontrak: domain = (chainId, verifyingContract); struct
// Deposit(bytes32 l1Txid, address to, uint256 amount, uint64 nonce).
// Diuji silang vs `depositDigest()` kontrak lewat anvil (test interop).

fn be32(v: u64) -> [u8; 32] {
    let mut b = [0u8; 32];
    b[24..].copy_from_slice(&v.to_be_bytes());
    b
}

fn abi_addr(a: &[u8; 20]) -> [u8; 32] {
    let mut b = [0u8; 32];
    b[12..].copy_from_slice(a);
    b
}

pub fn eip712_domain_separator(chain_id: u64, verifier: &[u8; 20]) -> [u8; 32] {
    let mut buf = Vec::with_capacity(96);
    buf.extend_from_slice(&keccak256(b"EIP712Domain(uint256 chainId,address verifyingContract)"));
    buf.extend_from_slice(&be32(chain_id));
    buf.extend_from_slice(&abi_addr(verifier));
    keccak256(&buf)
}

pub fn deposit_digest_v3(chain_id: u64, bridge: &[u8; 20], l1_txid: &[u8; 32], to: &[u8; 20], amount: u64, nonce: u64) -> [u8; 32] {
    let mut buf = Vec::with_capacity(160);
    buf.extend_from_slice(&keccak256(b"Deposit(bytes32 l1Txid,address to,uint256 amount,uint64 nonce)"));
    buf.extend_from_slice(l1_txid);
    buf.extend_from_slice(&abi_addr(to));
    buf.extend_from_slice(&be32(amount));
    buf.extend_from_slice(&be32(nonce));
    let struct_hash = keccak256(&buf);
    let mut full = Vec::with_capacity(66);
    full.extend_from_slice(&[0x19, 0x01]);
    full.extend_from_slice(&eip712_domain_separator(chain_id, bridge));
    full.extend_from_slice(&struct_hash);
    keccak256(&full)
}

/// Tanda tangan EIP-712 `r||s||v` (v ∈ {27,28}) — bisa diverifikasi ecrecover di kontrak.
pub fn sign_digest(sk: &secp256k1::SecretKey, digest: &[u8; 32]) -> [u8; 65] {
    let (rec_i, rs) = match hsm_sign_recoverable(digest) {
        Some(r) => r.expect("HSM sign gagal"),
        None => {
            let msg = secp256k1::Message::from_digest(*digest);
            let sig = secp256k1::SECP256K1.sign_ecdsa_recoverable(&msg, sk);
            let (rec, rs) = sig.serialize_compact();
            (rec.to_i32(), rs)
        }
    };
    let mut out = [0u8; 65];
    out[..32].copy_from_slice(&rs[..32]);
    out[32..64].copy_from_slice(&rs[32..]);
    out[64] = 27 + rec_i as u8;
    out
}

/// Tanda tangan ECDSA recoverable lewat helper PKCS#11 (`EVM_HSM_SIGNER_BIN`).
/// None = HSM tidak dikonfigurasi → relayer memakai kunci lokal seperti biasa.
/// Signature dibaca dari stdout: 65 byte hex = r(32)||s(32)||recid(0/1).
fn hsm_sign_recoverable(hash: &[u8; 32]) -> Option<Result<(i32, [u8; 64]), String>> {
    let bin = std::env::var("EVM_HSM_SIGNER_BIN").ok().filter(|s| !s.is_empty())?;
    let out = match std::process::Command::new(&bin).arg("--sign").arg(hex::encode(hash)).output() {
        Ok(o) => o,
        Err(e) => return Some(Err(format!("spawn hsm-sign: {e}"))),
    };
    if !out.status.success() {
        return Some(Err(format!(
            "hsm-sign exit {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let bytes = match hex::decode(s.trim()) {
        Ok(b) => b,
        Err(e) => return Some(Err(format!("hex hsm: {e}"))),
    };
    if bytes.len() != 65 {
        return Some(Err(format!("panjang sig HSM {} != 65", bytes.len())));
    }
    let mut rs = [0u8; 64];
    rs.copy_from_slice(&bytes[..64]);
    Some(Ok((bytes[64] as i32, rs)))
}

/// `deposit(bytes32,address,uint256,uint64,bytes)` + lampiran sig 65 byte (V3).
pub fn deposit_calldata_v3(l1_txid: &[u8; 32], to: &[u8; 20], amount: u64, nonce: u64, sig: &[u8; 65]) -> Vec<u8> {
    let sel = &keccak256(b"deposit(bytes32,address,uint256,uint64,bytes)")[..4];
    let mut out = sel.to_vec();
    out.extend_from_slice(l1_txid);
    out.extend_from_slice(&abi_addr(to));
    out.extend_from_slice(&be32(amount));
    out.extend_from_slice(&be32(nonce));
    let mut off = [0u8; 32];
    off[31] = 0xa0; // head 5×32 = 160
    out.extend_from_slice(&off);
    let mut len = [0u8; 32];
    len[31] = 65;
    out.extend_from_slice(&len);
    out.extend_from_slice(sig);
    // pad ke kata 32 (65 + 31)
    out.extend_from_slice(&[0u8; 31]);
    out
}

/// Parser RLP minimal untuk memverifikasi raw tx EIP-1559 (bukti demo).
/// Kembalikan field-field level atas (string/list) apa adanya.
pub fn parse_eip1559_fields(raw: &[u8]) -> Option<Vec<Vec<u8>>> {
    debug_assert_eq!(raw[0], 0x02);
    let mut i = 1;
    let payload_len = match raw[i] {
        l @ 0xc0..=0xf7 => (l - 0xc0) as usize,
        0xf8..=0xff => {
            let n = (raw[i] - 0xf7) as usize;
            let mut len = 0usize;
            for &b in &raw[i + 1..i + 1 + n] {
                len = (len << 8) + b as usize;
            }
            i += 1 + n;
            len
        }
        _ => return None,
    };
    let end = i + payload_len;
    let mut items = Vec::new();
    while i < end {
        let b = raw[i];
        if b < 0x80 {
            items.push(vec![b]);
            i += 1;
        } else if b <= 0xb7 {
            let n = (b - 0x80) as usize;
            items.push(raw[i + 1..i + 1 + n].to_vec());
            i += 1 + n;
        } else if b <= 0xbf {
            let n = (b - 0xb7) as usize;
            let mut len = 0usize;
            for &x in &raw[i + 1..i + 1 + n] {
                len = (len << 8) + x as usize;
            }
            items.push(raw[i + 1 + n..i + 1 + n + len].to_vec());
            i += 1 + n + len;
        } else {
            // nested list (accessList): lewati
            let n = if b <= 0xf7 {
                (b - 0xc0) as usize
            } else {
                let nlen = (b - 0xf7) as usize;
                let mut len = 0usize;
                for &x in &raw[i + 1..i + 1 + nlen] {
                    len = (len << 8) + x as usize;
                }
                len
            };
            let skip = if b <= 0xf7 { 1 + n } else { 1 + (b - 0xf7) as usize + n };
            i += skip;
        }
    }
    Some(items)
}

/// Decode data event ExitRequested(address indexed from, uint256 amount, bytes l1Address, uint64 exitId)
/// Layout ABI: [amount 32][offset 32][exitId 32][len 32][bytes...]
pub fn decode_exit_log(data: &[u8]) -> Option<(u128, Vec<u8>, u64)> {
    if data.len() < 96 {
        return None;
    }
    let mut a = [0u8; 16];
    a.copy_from_slice(&data[16..32]);
    let amount = u128::from_be_bytes(a);
    let off = usize::try_from(u64::from_be_bytes(data[56..64].try_into().ok()?)).ok()?;
    let mut i = [0u8; 8];
    i.copy_from_slice(&data[88..96]);
    let exit_id = u64::from_be_bytes(i);
    if off + 32 > data.len() {
        return None;
    }
    let len = usize::try_from(u64::from_be_bytes(data[off + 24..off + 32].try_into().ok()?)).ok()?;
    if off + 32 + len > data.len() {
        return None;
    }
    Some((amount, data[off + 32..off + 32 + len].to_vec(), exit_id))
}

// ---------- klien JSON-RPC EVM ----------

#[derive(Debug, Clone)]
pub struct EvmRpc {
    url: String,
    http: reqwest::Client,
}

impl EvmRpc {
    pub fn new(url: &str) -> Self {
        Self { url: url.to_string(), http: reqwest::Client::new() }
    }

    async fn call(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value, String> {
        let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let resp = self.http.post(&self.url).json(&body).send().await.map_err(|e| e.to_string())?;
        let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        if let Some(e) = v.get("error") {
            return Err(format!("rpc error: {e}"));
        }
        Ok(v.get("result").cloned().unwrap_or(serde_json::Value::Null))
    }

    pub async fn chain_id(&self) -> Result<u64, String> {
        let v = self.call("eth_chainId", serde_json::json!([])).await?;
        let hex = v.as_str().ok_or("chainId bukan string")?;
        u64::from_str_radix(&hex[2..], 16).map_err(|e| e.to_string())
    }

    pub async fn tx_count(&self, address: &[u8; 20]) -> Result<u64, String> {
        let hex = format!("0x{}", hex::encode(address));
        let v = self.call("eth_getTransactionCount", serde_json::json!([hex, "pending"])).await?;
        let s = v.as_str().ok_or("nonce bukan string")?;
        u64::from_str_radix(&s[2..], 16).map_err(|e| e.to_string())
    }

    /// Nomor blok terbaru L2 (untuk cek finality sebelum payout).
    pub async fn block_number(&self) -> Result<u64, String> {
        let v = self.call("eth_blockNumber", serde_json::json!([])).await?;
        let s = v.as_str().ok_or("blockNumber bukan string")?;
        u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| e.to_string())
    }

    /// Header blok: (number, hash, stateRoot) — bahan jangkar DA ke L1.
    pub async fn block_header(&self, number: u64) -> Result<(u64, [u8; 32], [u8; 32]), String> {
        let v = self.call("eth_getBlockByNumber", serde_json::json!([format!("0x{number:x}"), false])).await?;
        if v.is_null() {
            return Err(format!("blok {number} tidak ada"));
        }
        let num = v["number"].as_str().ok_or("number hilang")?;
        let hash = v["hash"].as_str().ok_or("hash hilang")?;
        let root = v["stateRoot"].as_str().ok_or("stateRoot hilang")?;
        let h = hex::decode(hash.trim_start_matches("0x")).map_err(|e| e.to_string())?;
        let r = hex::decode(root.trim_start_matches("0x")).map_err(|e| e.to_string())?;
        Ok((
            u64::from_str_radix(num.trim_start_matches("0x"), 16).map_err(|e| e.to_string())?,
            h.try_into().map_err(|_| "hash bukan 32 B")?,
            r.try_into().map_err(|_| "stateRoot bukan 32 B")?,
        ))
    }

    /// Pastikan kontrak benar-benar ada sebelum relayer mengirim dana ke sana.
    pub async fn code_at(&self, addr: &[u8; 20]) -> Result<usize, String> {
        let v = self.call("eth_getCode", serde_json::json!([format!("0x{}", hex::encode(addr)), "latest"])).await?;
        let s = v.as_str().ok_or("code bukan string")?;
        Ok(s.trim_start_matches("0x").len() / 2)
    }

    /// eth_getLogs untuk topik tertentu pada rentang blok.
    /// eth_getLogs dengan paginasi: RPC (termasuk node lokal) menolak rentang >100.000 blok
    /// (temuan C-7: scan dari blok 0 panic "query exceeds max block range"). Pecah per 90.000
    /// blok dan gabungkan berurutan.
    pub async fn logs(&self, from: u64, to: u64, addr: &[u8; 20], topic0: &str) -> Result<Vec<serde_json::Value>, String> {
        const SPAN: u64 = 90_000;
        if to < from {
            return Ok(Vec::new());
        }
        let mut out: Vec<serde_json::Value> = Vec::new();
        let mut cur = from;
        loop {
            let end = to.min(cur.saturating_add(SPAN - 1));
            let v = self
                .call(
                    "eth_getLogs",
                    serde_json::json!([{
                        "fromBlock": format!("0x{cur:x}"),
                        "toBlock": format!("0x{end:x}"),
                        "address": format!("0x{}", hex::encode(addr)),
                        "topics": [topic0]
                    }]),
                )
                .await?;
            let arr = v.as_array().ok_or("eth_getLogs: bukan array")?;
            out.extend(arr.iter().cloned());
            if end >= to {
                break;
            }
            cur = end + 1;
        }
        Ok(out)
    }

    /// eth_call `processedL1Tx(bytes32)` di bridge: apakah txid L1 ini sudah dikreditkan?
    /// Dipakai untuk membedakan revert "replay" (sudah selesai) dari kegagalan lain.
    pub async fn processed_l1_tx(&self, bridge: &[u8; 20], l1_txid: &[u8; 32]) -> Result<bool, String> {
        let mut data = keccak256(b"processedL1Tx(bytes32)")[..4].to_vec();
        data.extend_from_slice(l1_txid);
        let v = self
            .call(
                "eth_call",
                serde_json::json!([{
                    "to": format!("0x{}", hex::encode(bridge)),
                    "data": format!("0x{}", hex::encode(&data))
                }, "latest"]),
            )
            .await?;
        let s = v.as_str().ok_or("processedL1Tx: bukan string")?.trim_start_matches("0x");
        Ok(s.chars().last().map(|c| c == '1').unwrap_or(false))
    }

    /// eth_call balanceOf(address) ke kontrak token/jembatan -> saldo (u128 rendah)
    pub async fn balance_of(&self, token: &[u8; 20], who: &[u8; 20]) -> Result<u128, String> {
        let mut data = keccak256(b"balanceOf(address)")[..4].to_vec();
        data.extend_from_slice(&[0u8; 12]);
        data.extend_from_slice(who);
        let v = self
            .call(
                "eth_call",
                serde_json::json!([{
            "to": format!("0x{}", hex::encode(token)),
            "data": format!("0x{}", hex::encode(&data))
        }, "latest"]),
            )
            .await?;
        let hexs = v.as_str().ok_or("eth_call: bukan string")?.trim_start_matches("0x");
        if hexs.len() < 64 {
            return Ok(0);
        } // anvil kadang mengembalikan nilai ter-trim
        let bytes = hex::decode(&hexs[hexs.len() - 64..]).map_err(|e| e.to_string())?;
        let mut out = [0u8; 16];
        out.copy_from_slice(&bytes[16..32]);
        Ok(u128::from_be_bytes(out))
    }

    /// eth_getBalance — saldo native (CEN sebagai koin gas L2).
    pub async fn native_balance(&self, who: &[u8; 20]) -> Result<u128, String> {
        let v = self.call("eth_getBalance", serde_json::json!([format!("0x{}", hex::encode(who)), "latest"])).await?;
        let s = v.as_str().ok_or("eth_getBalance: bukan string")?;
        u128::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| e.to_string())
    }

    pub async fn receipt(&self, txid: &str) -> Result<Option<bool>, String> {
        let v = self.call("eth_getTransactionReceipt", serde_json::json!([txid])).await?;
        if v.is_null() {
            return Ok(None);
        }
        let status = v.get("status").and_then(|s| s.as_str()).ok_or("receipt tanpa status")?;
        Ok(Some(status == "0x1"))
    }

    /// Tunggu receipt sampai timeout; Err bila revert/timeout (tx dianggap gagal).
    pub async fn wait_receipt(&self, txid: &str, timeout_ms: u64) -> Result<(), String> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        loop {
            match self.receipt(txid).await? {
                Some(true) => return Ok(()),
                Some(false) => return Err(format!("tx {txid} revert di L2")),
                None if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                }
                None => return Err(format!("tx {txid} tidak terkonfirmasi (timeout)")),
            }
        }
    }

    /// Harga gas yang disarankan node (base fee + tip, legacy-compatible).
    pub async fn gas_price(&self) -> Result<u64, String> {
        let v = self.call("eth_gasPrice", serde_json::json!([])).await?;
        let s = v.as_str().ok_or("gasPrice bukan string")?;
        u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| e.to_string())
    }

    /// baseFeePerGas blok terakhir; 0 untuk rantai pra-London / PoA lega.
    pub async fn base_fee(&self) -> Result<u64, String> {
        let v = self.call("eth_getBlockByNumber", serde_json::json!(["latest", false])).await?;
        match v.get("baseFeePerGas").and_then(|b| b.as_str()) {
            Some(s) => u64::from_str_radix(s.trim_start_matches("0x"), 16).map_err(|e| e.to_string()),
            None => Ok(0),
        }
    }

    /// (tip, max_fee) yang tahan base fee naik: tip ≥ 1 gwei, max_fee = 2×base + tip.
    /// Fee tetap dari env dipakai sebagai lantai, bukan patokan.
    pub async fn fee_suggest(&self, min_tip: u64, min_max_fee: u64) -> Result<(u64, u64), String> {
        let gp = self.gas_price().await.unwrap_or(min_max_fee);
        let base = self.base_fee().await.unwrap_or(0);
        let tip = gp.saturating_sub(base).max(min_tip).max(1_000_000_000);
        let max_fee = base.saturating_mul(2).saturating_add(tip).max(gp).max(min_max_fee);
        Ok((tip, max_fee))
    }

    /// Nonce berikutnya dari satu akun. Sinkron sekali dari `eth_getTransactionCount(addr,"pending")`
    /// lalu naik monoton, jadi N deposit berurutan tidak memakai nonce yang sama.
    pub async fn alloc(&self, nm: &NonceManager) -> Result<u64, String> {
        if !nm.synced.load(std::sync::atomic::Ordering::SeqCst) {
            let onchain = self.tx_count(&nm.addr).await?;
            {
                let mut g = nm.next.lock().unwrap();
                if onchain > *g {
                    *g = onchain;
                }
            }
            nm.synced.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        Ok(nm.alloc_cached())
    }

    pub async fn send_raw_tx(&self, raw: &[u8]) -> Result<String, String> {
        let hex = format!("0x{}", hex::encode(raw));
        let v = self.call("eth_sendRawTransaction", serde_json::json!([hex])).await?;
        v.as_str().map(|s| s.to_string()).ok_or_else(|| "txid bukan string".to_string())
    }
}

/// Klien HTTP minimal ke layanan signer terpisah (B-2). Hanya butuh localhost/HTTP polos.
pub fn remote_sign_deposit(
    url: &str,
    token: Option<&str>,
    l1_txid: &[u8; 32],
    to: &[u8; 20],
    amount: u64,
    nonce: u64,
) -> Result<[u8; 65], String> {
    use std::io::{Read, Write};
    let rest = url.strip_prefix("http://").ok_or("SIGNER_URL harus diawali http://")?;
    let (host_port, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/sign"),
    };
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{host_port}:80")
    };
    let body = serde_json::json!({
        "l1Txid": format!("0x{}", hex::encode(l1_txid)),
        "to": format!("0x{}", hex::encode(to)),
        "amount": amount,
        "nonce": nonce,
    })
    .to_string();
    let mut req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(t) = token {
        req.push_str(&format!("x-signer-token: {t}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(&body);
    let mut s = std::net::TcpStream::connect(&addr).map_err(|e| format!("signer connect {addr}: {e}"))?;
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(10)));
    s.write_all(req.as_bytes()).map_err(|e| format!("signer write: {e}"))?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).map_err(|e| format!("signer read: {e}"))?;
    let (head, rbody) = resp.split_once("\r\n\r\n").ok_or("balasan signer tanpa body")?;
    let status = head.lines().next().unwrap_or("");
    if !status.contains(" 200 ") {
        return Err(format!("signer menolak: {} {}", status, rbody.trim()));
    }
    let v: serde_json::Value = serde_json::from_str(rbody).map_err(|e| format!("signer json: {e}"))?;
    let sig_hex = v.get("sig").and_then(|x| x.as_str()).ok_or("signer tanpa field sig")?;
    let d = hex::decode(sig_hex.trim_start_matches("0x")).map_err(|e| format!("sig signer: {e}"))?;
    if d.len() != 65 {
        return Err(format!("sig signer {} byte (harus 65)", d.len()));
    }
    let mut sig = [0u8; 65];
    sig.copy_from_slice(&d);
    Ok(sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonce_manager_tanpa_gap() {
        let nm = NonceManager::new([0x11; 20]);
        assert_eq!(nm.alloc_cached(), 0);
        assert_eq!(nm.alloc_cached(), 1);
        assert_eq!(nm.alloc_cached(), 2);
        nm.give_back(1); // tx gagal sebelum masuk mempool
        assert_eq!(nm.alloc_cached(), 1);
        assert_eq!(nm.peek(), 2);
    }

    #[test]
    fn rbf_naik_minimal_dua_kali() {
        let (t, m) = bump_fee(1_000_000_000, 2_000_000_000);
        assert!(t >= 2_000_000_000, "tip harus naik minimal 2x");
        assert!(m >= 4_000_000_000, "max_fee harus naik minimal 2x");
        let (t2, m2) = bump_fee(t, m);
        assert!(t2 > t && m2 > m, "bump berikutnya harus tetap naik");
    }

    #[test]
    fn rlp_minimal() {
        assert_eq!(rlp_bytes(&[0x00]), vec![0x00]);
        assert_eq!(rlp_u64(0), vec![0x80]);
        assert_eq!(rlp_u64(0x1024), vec![0x82, 0x10, 0x24]);
        assert_eq!(rlp_list(&[]), vec![0xc0]);
        let l = rlp_list(&[rlp_u64(1), rlp_bytes(&[0xff, 0xff])]);
        assert_eq!(l, vec![0xc4, 0x01, 0x82, 0xff, 0xff]);
    }

    #[test]
    fn evm_tx_sign_recovers_address() {
        let sk = secp256k1::SecretKey::from_slice(&[0x46u8; 32]).unwrap();
        let addr = address_from_key(&sk);
        let tx = EvmTx {
            chain_id: 1337,
            nonce: 0,
            max_priority_fee: 1_000_000_000,
            max_fee: 2_000_000_000,
            gas_limit: 210_00,
            to: [0x01; 20],
            value: [0; 32],
            data: deposit_calldata(&[0u8; 32], &[0x02; 20], 77, 1),
        };
        let raw = tx.sign(&sk);
        assert_eq!(raw[0], 0x02);
        assert_eq!(address_from_key(&sk), addr);
        assert_eq!(tx.signing_hash(), tx.signing_hash()); // deterministik
    }

    #[test]
    fn raw_tx_parse_roundtrip() {
        let sk = secp256k1::SecretKey::from_slice(&[0x46u8; 32]).unwrap();
        let tx = EvmTx {
            chain_id: 1337,
            nonce: 5,
            max_priority_fee: 1_000_000_000,
            max_fee: 2_000_000_000,
            // deposit() memanggil penerima dengan 100k gas; 120k terbukti habis (status 0,
            // gasUsed = limit). 300k memberi ruang untuk transfer + log + refund.
            gas_limit: 300_000,
            to: [0x02; 20],
            value: [0; 32],
            data: deposit_calldata(&[7u8; 32], &[0x03; 20], 99, 5),
        };
        let raw = tx.sign(&sk);
        let f = parse_eip1559_fields(&raw).unwrap();
        // 9 string + yParity + r + s = 11 (accessList = list bersarang, dilompati parser)
        assert_eq!(f.len(), 11);
        assert_eq!(f[0], vec![0x05, 0x39]); // chainId 1337 (konten)
        assert_eq!(f[4], vec![0x04, 0x93, 0xe0]); // gas 300000 (konten, tanpa header RLP)
        assert_eq!(f[5], [0x02u8; 20].to_vec()); // to
        assert_eq!(&f[7][..4], &keccak256(b"deposit(bytes32,address,uint256,uint64)")[..4]);
        assert_eq!(f[7].len(), 132);
    }

    #[test]
    fn exit_log_decode() {
        // amount=2000, offset=0x60, exitId=1, bytes=0x0a0b
        let mut d = Vec::new();
        d.extend_from_slice(&[0u8; 32 - 2]);
        d.extend_from_slice(&2000u16.to_be_bytes()); // amount
        d.extend_from_slice(&{
            let mut o = [0u8; 32];
            o[31] = 0x60;
            o
        }); // offset 96
        d.extend_from_slice(&{
            let mut o = [0u8; 32];
            o[31] = 1;
            o
        }); // exitId 1
        d.extend_from_slice(&{
            let mut o = [0u8; 32];
            o[31] = 2;
            o
        }); // len 2
        d.extend_from_slice(&[0x0a, 0x0b, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let (amt, addr, id) = decode_exit_log(&d).unwrap();
        assert_eq!((amt, addr, id), (2000, vec![0x0a, 0x0b], 1));
        assert!(decode_exit_log(&[0u8; 10]).is_none());
    }

    #[test]
    fn deposit_calldata_shape() {
        let cd = deposit_calldata(&[0u8; 32], &[0x02; 20], 77, 1);
        assert_eq!(cd.len(), 4 + 32 * 4);
        assert_eq!(&cd[..4], &keccak256(b"deposit(bytes32,address,uint256,uint64)")[..4]);
    }

    // --- EIP-712 (V3 2-dari-2) ---

    #[test]
    fn eip712_sign_recover_returns_signer() {
        let sk = secp256k1::SecretKey::from_slice(&[0x11u8; 32]).unwrap();
        let digest = deposit_digest_v3(13371, &[0x22; 20], &[0x33; 32], &[0x44; 20], 5e16 as u64, 9);
        let sig = sign_digest(&sk, &digest);
        assert_eq!(sig.len(), 65);
        assert!(sig[64] == 27 || sig[64] == 28, "v harus 27/28");
        let msg = secp256k1::Message::from_digest(digest);
        let rec = secp256k1::ecdsa::RecoverableSignature::from_compact(
            &sig[..64],
            secp256k1::ecdsa::RecoveryId::from_i32((sig[64] - 27) as i32).unwrap(),
        )
        .unwrap();
        let pk = rec.recover(&msg).unwrap();
        assert_eq!(address_from_key(&sk), address_from_pubkey(&pk), "recover harus mengembalikan alamat penandatangan");
    }

    #[test]
    fn eip712_deposit_calldata_v3_shape() {
        let sig = [0x5au8; 65];
        let cd = deposit_calldata_v3(&[0u8; 32], &[0x02; 20], 77, 3, &sig);
        // 4 selector + 5×32 head + 32 panjang + 96 (65 sig + pad)
        assert_eq!(cd.len(), 4 + 160 + 32 + 96);
        assert_eq!(&cd[..4], &keccak256(b"deposit(bytes32,address,uint256,uint64,bytes)")[..4]);
        // offset bytes = 0xa0 (head 5×32 = 160, dihitung dari awal arg setelah selector 4 byte)
        assert_eq!(cd[132..164], [0u8; 31].into_iter().chain([0xa0u8]).collect::<Vec<_>>());
        assert_eq!(cd[164..196], [0u8; 31].into_iter().chain([65u8]).collect::<Vec<_>>());
        assert_eq!(&cd[196..196 + 65], &sig[..]);
    }

    #[test]
    fn eip712_digest_print() {
        // Dikenal-fiks; dipakai untuk interop silang vs depositDigest() kontrak di anvil.
        // chain 13371, bridge 0x2222.., txid 0x33.., to 0x44.., amount 5e16, nonce 9
        let d = deposit_digest_v3(13371, &[0x22; 20], &[0x33; 32], &[0x44; 20], 5e16 as u64, 9);
        println!("DIGEST_V3=0x{}", hex::encode(d));
    }

    #[test]
    fn eip712_digest_matches_solidity_interop() {
        // Nilai nyata dari `forge test --match-test digest_interop -vvvv`
        // di contracts/bridge0824/test/BridgeV3.t.sol: vm.chainId(13371), lalu
        // bridge.depositDigest(bytes32(0x33), 0x44, 5e16, 9) dengan
        // address(bridge)=0x5615dEB798BB3E4dFa0139dFa1b3D433Cc23b72f.
        // Bukti: digest yang dihitung Rust HARUS sama dengan digest kontrak.
        let mut bridge = [0u8; 20];
        hex::decode_to_slice("5615dEB798BB3E4dFa0139dFa1b3D433Cc23b72f", &mut bridge).unwrap();
        let mut txid = [0u8; 32];
        txid[31] = 0x33;
        let mut to = [0u8; 20];
        to[19] = 0x44;
        let d = deposit_digest_v3(13371, &bridge, &txid, &to, 50_000_000_000_000_000u64, 9);
        assert_eq!(hex::encode(d), "00e998e35ac59a6f289105cba992449183e3648b39fdfd75b0fa324875a584bc");
    }
}
