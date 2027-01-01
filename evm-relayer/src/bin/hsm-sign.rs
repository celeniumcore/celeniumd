//! PKCS#11 SoftHSM signer helper untuk kunci EVM relayer (secp256k1).
//!
//! Dipanggil relayer lewat env `EVM_HSM_SIGNER_BIN`:
//!   hsm-sign --pub                    -> alamat EVM 0x… (dari CKA_EC_POINT kunci)
//!   hsm-sign --sign <digest32_hex>    -> 65 byte hex: r(32)||s(32)||recid(0/1)
//!   hsm-sign --selftest               -> tanda tangan + recovery cocok dengan pubkey
//!
//! Env:
//!   EVM_HSM_MODULE        default /usr/lib/softhsm/libsofthsm2.so
//!   EVM_HSM_TOKEN_LABEL   label token SoftHSM (kosong = slot pertama ber-token)
//!   EVM_HSM_PIN           PIN user token
//!   EVM_HSM_KEY_LABEL     default "relayer-evm"
use cryptoki::context::{CInitializeArgs, CInitializeFlags, Pkcs11};
use cryptoki::mechanism::Mechanism;
use cryptoki::object::{Attribute, AttributeType, ObjectClass};
use cryptoki::session::{Session, UserType};
use cryptoki::types::AuthPin;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|s| !s.is_empty())
}

fn parse_ec_point(raw: &[u8]) -> Option<Vec<u8>> {
    // Umum: DER OCTET STRING (0x04 len) membungkus titik 65 byte 0x04||X||Y.
    if raw.len() == 65 && raw[0] == 0x04 {
        return Some(raw.to_vec());
    }
    if raw.len() > 2 && raw[0] == 0x04 {
        let l = raw[1] as usize;
        if l + 2 <= raw.len() {
            let inner = &raw[2..2 + l];
            if inner.len() == 65 {
                return Some(inner.to_vec());
            }
        }
    }
    raw.windows(65).find(|w| w[0] == 0x04).map(|w| w.to_vec())
}

fn parse_sig(raw: &[u8]) -> Option<[u8; 64]> {
    if raw.len() == 64 {
        let mut rs = [0u8; 64];
        rs.copy_from_slice(raw);
        return Some(rs);
    }
    // ASN.1 DER SEQUENCE { INTEGER r, INTEGER s }
    if raw.len() >= 8 && raw[0] == 0x30 {
        let mut i = 2usize;
        if raw[1] & 0x80 != 0 {
            i = 2 + (raw[1] & 0x7f) as usize;
        }
        fn rd(raw: &[u8], i: &mut usize) -> Option<Vec<u8>> {
            if raw.get(*i) != Some(&0x02) {
                return None;
            }
            let l = *raw.get(*i + 1)? as usize;
            let start = *i + 2;
            let v = raw.get(start..start + l)?.to_vec();
            *i = start + l;
            Some(v)
        }
        fn strip(v: &[u8]) -> Vec<u8> {
            let mut x = v.to_vec();
            while x.len() > 32 && x[0] == 0 {
                x.remove(0);
            }
            x
        }
        let r = strip(&rd(raw, &mut i)?);
        let s = strip(&rd(raw, &mut i)?);
        if r.len() > 32 || s.len() > 32 {
            return None;
        }
        let mut rs = [0u8; 64];
        rs[32 - r.len()..32].copy_from_slice(&r);
        rs[64 - s.len()..64].copy_from_slice(&s);
        return Some(rs);
    }
    None
}

struct Hsm {
    session: Session,
    key: cryptoki::object::ObjectHandle,
    pubkey: Vec<u8>, // 65 byte uncompressed 0x04||X||Y
}

fn open_hsm() -> Result<Hsm, String> {
    let module = env("EVM_HSM_MODULE").unwrap_or_else(|| "/usr/lib/softhsm/libsofthsm2.so".into());
    let label = env("EVM_HSM_TOKEN_LABEL").unwrap_or_default();
    let pin = env("EVM_HSM_PIN").ok_or("EVM_HSM_PIN kosong")?;
    let key_label = env("EVM_HSM_KEY_LABEL").unwrap_or_else(|| "relayer-evm".into());

    let pkcs11 = Pkcs11::new(module).map_err(|e| format!("buka modul PKCS#11: {e}"))?;
    pkcs11.initialize(CInitializeArgs::new(CInitializeFlags::OS_LOCKING_OK)).map_err(|e| format!("C_Initialize: {e}"))?;
    let slots = pkcs11.get_slots_with_token().map_err(|e| format!("slot: {e}"))?;
    let mut slot = None;
    for s in slots {
        let info = pkcs11.get_token_info(s).map_err(|e| format!("token info: {e}"))?;
        let lab = info.label().trim_end_matches('\0').to_string();
        if label.is_empty() || lab == label {
            slot = Some(s);
            break;
        }
    }
    let slot = slot.ok_or_else(|| format!("token '{label}' tidak ditemukan"))?;
    let session = pkcs11.open_ro_session(slot).map_err(|e| format!("open session: {e}"))?;
    session
        .login(UserType::User, Some(&AuthPin::new(pin.into())))
        .map_err(|e| format!("login: {e}"))?;

    let tmpl = [Attribute::Class(ObjectClass::PRIVATE_KEY), Attribute::Label(key_label.clone().into_bytes())];
    let keys = session.find_objects(&tmpl).map_err(|e| format!("find key: {e}"))?;
    let key = *keys.first().ok_or_else(|| format!("private key '{key_label}' tidak ditemukan"))?;

    // CKA_EC_POINT ada di objek PUBLIC_KEY berlabel sama (SoftHSM tidak
    // mengeksposnya dari objek PRIVATE_KEY).
    let pub_tmpl = [Attribute::Class(ObjectClass::PUBLIC_KEY), Attribute::Label(key_label.clone().into_bytes())];
    let pubs = session.find_objects(&pub_tmpl).map_err(|e| format!("find pubkey: {e}"))?;
    let pub_handle = *pubs.first().ok_or_else(|| format!("public key '{key_label}' tidak ditemukan"))?;
    let attrs = session
        .get_attributes(pub_handle, &[AttributeType::EcPoint])
        .map_err(|e| format!("get EC point: {e}"))?;
    let ec = attrs
        .into_iter()
        .find_map(|a| match a {
            Attribute::EcPoint(b) => Some(b),
            _ => None,
        })
        .ok_or("CKA_EC_POINT tidak ada")?;
    let pubkey = parse_ec_point(&ec).ok_or("EC point tidak bisa ditafsirkan")?;
    Ok(Hsm { session, key, pubkey })
}

fn sign_digest(h: &Hsm, digest: &[u8; 32]) -> Result<([u8; 64], u8), String> {
    let raw = h.session.sign(&Mechanism::Ecdsa, h.key, digest).map_err(|e| format!("C_Sign: {e}"))?;
    let rs = parse_sig(&raw).ok_or_else(|| format!("bentuk signature tidak dikenal ({} byte)", raw.len()))?;
    let pk_expected = secp256k1::PublicKey::from_slice(&h.pubkey).map_err(|e| format!("pubkey: {e}"))?;
    let msg = secp256k1::Message::from_digest(*digest);
    for rec in 0..4u8 {
        let rid = match secp256k1::ecdsa::RecoveryId::from_i32(rec as i32) {
            Ok(r) => r,
            Err(_) => continue,
        };
        let recsig = match secp256k1::ecdsa::RecoverableSignature::from_compact(&rs, rid) {
            Ok(x) => x,
            Err(_) => continue,
        };
        if let Ok(pk) = recsig.recover(&msg) {
            if pk == pk_expected {
                // Ethereum (EIP-2) wajib low-S: bila s > N/2 → s' = N - s dan recid ^= 1.
                const N: [u8; 32] = [
                    0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xfe,
                    0xba, 0xae, 0xdc, 0xe6, 0xaf, 0x48, 0xa0, 0x3b, 0xbf, 0xd2, 0x5e, 0x8c, 0xd0, 0x36, 0x41, 0x41,
                ];
                const HALF: [u8; 32] = [
                    0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
                    0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46, 0x68, 0x1b, 0x20, 0xa0,
                ];
                let mut rs_out = rs;
                let mut rec_out = rec;
                if rs_out[32..] > HALF[..] {
                    // s' = N - s (big-endian 32 byte, tanpa borrow)
                    let mut out = [0u8; 32];
                    let mut borrow = 0i16;
                    for i in (0..32).rev() {
                        let d = N[i] as i16 - rs_out[32 + i] as i16 - borrow;
                        if d < 0 {
                            out[i] = (d + 256) as u8;
                            borrow = 1;
                        } else {
                            out[i] = d as u8;
                            borrow = 0;
                        }
                    }
                    rs_out[32..].copy_from_slice(&out);
                    rec_out ^= 1;
                }
                return Ok((rs_out, rec_out));
            }
        }
    }
    Err("recovery id tidak ditemukan untuk signature".into())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(|s| s.as_str()).unwrap_or("");
    let res: Result<String, String> = (|| match mode {
        "--pub" => {
            let h = open_hsm()?;
            let pk = secp256k1::PublicKey::from_slice(&h.pubkey).map_err(|e| format!("pubkey: {e}"))?;
            let addr = celenium_evm_relayer::evm::address_from_pubkey(&pk);
            Ok(format!("0x{}", hex::encode(addr)))
        }
        "--sign" => {
            let hexd = args.get(1).ok_or("pakai: hsm-sign --sign <digest_hex>")?;
            let d = hex::decode(hexd.trim_start_matches("0x")).map_err(|e| format!("hex: {e}"))?;
            if d.len() != 32 {
                return Err(format!("digest harus 32 byte, dapat {}", d.len()));
            }
            let mut digest = [0u8; 32];
            digest.copy_from_slice(&d);
            let h = open_hsm()?;
            let (rs, rec) = sign_digest(&h, &digest)?;
            let mut out = [0u8; 65];
            out[..64].copy_from_slice(&rs);
            out[64] = rec;
            Ok(hex::encode(out))
        }
        "--selftest" => {
            let h = open_hsm()?;
            let digest = [0x42u8; 32];
            let (rs, rec) = sign_digest(&h, &digest)?;
            let pk = secp256k1::PublicKey::from_slice(&h.pubkey).map_err(|e| format!("pubkey: {e}"))?;
            let addr = celenium_evm_relayer::evm::address_from_pubkey(&pk);
            Ok(format!("OK addr=0x{} recid={} rs={}..{}", hex::encode(addr), rec, hex::encode(&rs[..4]), hex::encode(&rs[60..])))
        }
        _ => Err("pakai: hsm-sign --pub | --sign <digest_hex> | --selftest".into()),
    })();
    match res {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("hsm-sign: {e}");
            std::process::exit(1);
        }
    }
}
