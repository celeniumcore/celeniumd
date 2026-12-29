//! Layanan penanda tangan (signer) EIP-712 terpisah (B-2): proses, user, dan
//! credstore sendiri sehingga relayer tidak memegang kunci signer.
//!
//! Kebijakan: hanya menandatangani `depositDigest` untuk `(chain_id, bridge)`
//! yang dikonfigurasi, dengan batas `amount` — tidak ada penandatanganan digest
//! sembarang. Autentikasi opsional lewat header `x-signer-token`.

use crate::evm::{deposit_digest_v3, sign_digest};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

pub struct SignerCtx {
    pub chain_id: u64,
    pub bridge: [u8; 20],
    pub max_amount_wei: u64,
    pub sk: secp256k1::SecretKey,
    pub token: Option<String>,
}

fn hex_fixed<const N: usize>(v: &serde_json::Value, field: &str) -> Result<[u8; N], String> {
    let s = v
        .get(field)
        .and_then(|x| x.as_str())
        .ok_or_else(|| format!("field {field} tidak ada"))?;
    let d = hex::decode(s.trim_start_matches("0x")).map_err(|e| format!("{field}: {e}"))?;
    if d.len() != N {
        return Err(format!("{field}: harus {N} byte"));
    }
    let mut out = [0u8; N];
    out.copy_from_slice(&d);
    Ok(out)
}

fn num_u64(v: &serde_json::Value, field: &str) -> Result<u64, String> {
    match v.get(field) {
        Some(serde_json::Value::Number(n)) => n.as_u64().ok_or_else(|| format!("{field} bukan u64")),
        Some(serde_json::Value::String(s)) => s.parse().map_err(|e| format!("{field}: {e}")),
        _ => Err(format!("field {field} tidak ada")),
    }
}

/// Inti kebijakan: validasi input → digest EIP-712 → tanda tangan.
pub fn sign_deposit_body(ctx: &SignerCtx, body: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("json: {e}"))?;
    let txid: [u8; 32] = hex_fixed(&v, "l1Txid")?;
    let to: [u8; 20] = hex_fixed(&v, "to")?;
    let amount = num_u64(&v, "amount")?;
    let nonce = num_u64(&v, "nonce")?;
    if to == [0u8; 20] {
        return Err("to alamat nol".into());
    }
    if amount == 0 || amount > ctx.max_amount_wei {
        return Err(format!(
            "amount {amount} di luar batas signer (max {})",
            ctx.max_amount_wei
        ));
    }
    let digest = deposit_digest_v3(ctx.chain_id, &ctx.bridge, &txid, &to, amount, nonce);
    let sig = sign_digest(&ctx.sk, &digest);
    Ok(serde_json::json!({
        "sig": format!("0x{}", hex::encode(sig)),
        "digest": format!("0x{}", hex::encode(digest)),
    })
    .to_string())
}

fn read_http(stream: &mut TcpStream) -> Result<(String, String, Vec<(String, String)>, String), String> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("koneksi ditutup sebelum header lengkap".into());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 16 * 1024 {
            return Err("header terlalu besar".into());
        }
    }
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
    }
    let clen: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    if clen > 64 * 1024 {
        return Err("body terlalu besar".into());
    }
    let mut body = buf[header_end..].to_vec();
    while body.len() < clen {
        let n = stream.read(&mut tmp).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(clen);
    Ok((method, path, headers, String::from_utf8_lossy(&body).to_string()))
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

/// Layani satu koneksi HTTP (dipanggil per-connection; juga dipakai test).
pub fn handle_conn(ctx: &SignerCtx, stream: &mut TcpStream) {
    let (method, path, headers, body) = match read_http(stream) {
        Ok(x) => x,
        Err(e) => {
            respond(stream, "400 Bad Request", &format!("{{\"error\":\"{e}\"}}"));
            return;
        }
    };
    match (method.as_str(), path.as_str()) {
        ("GET", "/health") => {
            respond(
                stream,
                "200 OK",
                &serde_json::json!({"ok": true, "chainId": ctx.chain_id}).to_string(),
            );
        }
        ("POST", "/sign") => {
            if let Some(expected) = ctx.token.as_deref() {
                let got = headers
                    .iter()
                    .find(|(k, _)| k == "x-signer-token")
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("");
                if got != expected {
                    respond(stream, "401 Unauthorized", "{\"error\":\"token salah\"}");
                    return;
                }
            }
            match sign_deposit_body(ctx, &body) {
                Ok(out) => respond(stream, "200 OK", &out),
                Err(e) => {
                    let esc = e.replace('"', "'");
                    respond(stream, "400 Bad Request", &format!("{{\"error\":\"{esc}\"}}"));
                }
            }
        }
        _ => respond(stream, "404 Not Found", "{\"error\":\"route tidak ada\"}"),
    }
}

/// Jalankan server signer (blocking). Env: SIGNER_EVM_KEY, BRIDGE_ADDRESS,
/// L2_CHAIN_ID, SIGNER_MAX_DEPOSIT_WEI, SIGNER_TOKEN (opsional), SIGNER_BIND.
pub fn serve() -> Result<(), String> {
    let key_hex = std::env::var("SIGNER_EVM_KEY").map_err(|_| "SIGNER_EVM_KEY wajib ada".to_string())?;
    let kd = hex::decode(key_hex.trim().trim_start_matches("0x")).map_err(|e| format!("SIGNER_EVM_KEY: {e}"))?;
    if kd.len() != 32 {
        return Err("SIGNER_EVM_KEY harus 32 byte".into());
    }
    let sk = secp256k1::SecretKey::from_slice(&kd).map_err(|e| e.to_string())?;
    let bridge_hex = std::env::var("BRIDGE_ADDRESS").map_err(|_| "BRIDGE_ADDRESS wajib ada".to_string())?;
    let bd = hex::decode(&bridge_hex.trim().trim_start_matches("0x")).map_err(|e| format!("BRIDGE_ADDRESS: {e}"))?;
    if bd.len() != 20 {
        return Err("BRIDGE_ADDRESS harus 20 byte".into());
    }
    let mut bridge = [0u8; 20];
    bridge.copy_from_slice(&bd);
    let chain_id: u64 = std::env::var("L2_CHAIN_ID").ok().and_then(|s| s.parse().ok()).unwrap_or(13371);
    let max_amount_wei: u64 = std::env::var("SIGNER_MAX_DEPOSIT_WEI")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(100_000_000_000_000_000);
    let token = std::env::var("SIGNER_TOKEN").ok().filter(|t| !t.is_empty());
    let bind = std::env::var("SIGNER_BIND").unwrap_or_else(|_| "127.0.0.1:18555".into());
    let ctx = std::sync::Arc::new(SignerCtx { chain_id, bridge, max_amount_wei, sk, token });
    let listener = TcpListener::bind(&bind).map_err(|e| format!("bind {bind}: {e}"))?;
    let pk_bytes = secp256k1::PublicKey::from_secret_key(&secp256k1::SECP256K1, &ctx.sk).serialize_uncompressed();
    println!(
        "signer jalan: {} | chain {} | bridge 0x{} | max {} wei | bind {}",
        hex::encode(&pk_bytes[1..]),
        ctx.chain_id,
        hex::encode(ctx.bridge),
        ctx.max_amount_wei,
        bind
    );
    for conn in listener.incoming() {
        match conn {
            Ok(mut s) => {
                let ctx = std::sync::Arc::clone(&ctx);
                std::thread::spawn(move || handle_conn(&ctx, &mut s));
            }
            Err(e) => eprintln!("signer accept: {e}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evm::remote_sign_deposit;

    fn ctx() -> SignerCtx {
        let sk = secp256k1::SecretKey::from_slice(&[0x55u8; 32]).unwrap();
        SignerCtx { chain_id: 13371, bridge: [0x22u8; 20], max_amount_wei: 1_000_000, sk, token: Some("tok".into()) }
    }

    #[test]
    fn policy_rejects_zero_to_and_over_cap() {
        let c = ctx();
        let bad_to = r#"{"l1Txid":"0x0000000000000000000000000000000000000000000000000000000000000001","to":"0x0000000000000000000000000000000000000000","amount":5,"nonce":1}"#;
        assert!(sign_deposit_body(&c, bad_to).is_err());
        let big = r#"{"l1Txid":"0x0000000000000000000000000000000000000000000000000000000000000001","to":"0x1111111111111111111111111111111111111111","amount":1000001,"nonce":1}"#;
        let e = sign_deposit_body(&c, big).unwrap_err();
        assert!(e.contains("batas"), "{e}");
    }

    #[test]
    fn roundtrip_client_server_matches_local_sig() {
        let c = ctx();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let c = SignerCtx {
                chain_id: 13371,
                bridge: [0x22u8; 20],
                max_amount_wei: 1_000_000,
                sk: secp256k1::SecretKey::from_slice(&[0x55u8; 32]).unwrap(),
                token: Some("tok".into()),
            };
            match listener.accept() {
                Ok((mut s, _)) => handle_conn(&c, &mut s),
                Err(_) => {}
            }
        });
        let txid = [0x33u8; 32];
        let to = [0x44u8; 20];
        let url = format!("http://{addr}/sign");
        let got = remote_sign_deposit(&url, Some("tok"), &txid, &to, 1234, 9).unwrap();
        handle.join().unwrap();
        let digest = deposit_digest_v3(13371, &[0x22u8; 20], &txid, &to, 1234, 9);
        let want = sign_digest(&c.sk, &digest);
        assert_eq!(got, want);
        // token salah harus ditolak
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let c = SignerCtx {
                    chain_id: 13371,
                    bridge: [0x22u8; 20],
                    max_amount_wei: 1_000_000,
                    sk: secp256k1::SecretKey::from_slice(&[0x55u8; 32]).unwrap(),
                    token: Some("tok".into()),
                };
                handle_conn(&c, &mut s);
            }
        });
        let e = remote_sign_deposit(&format!("http://{addr}/sign"), Some("salah"), &txid, &to, 1, 1).unwrap_err();
        assert!(e.contains("401") || e.contains("token"), "{e}");
    }
}
