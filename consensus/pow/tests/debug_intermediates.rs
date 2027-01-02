// Test debug: cetak nilai antara rafflesiaHash untuk validasi implementasi JS/WGSL
use celenium_hashes::{Hash, RafflesiaHash, PowHash};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

#[test]
fn debug_intermediates() {
    let pre_hex = "c3a2b7e8f1a4d5c6b9e0f3a2d5c8b1e4f7a0d3c6b9e2f5a8d1c4b7e0a3d6c9f2";
    let mut pre = [0u8; 32];
    for i in 0..32 {
        pre[i] = u8::from_str_radix(&pre_hex[2 * i..2 * i + 2], 16).unwrap();
    }
    let ts: u64 = 1796847785424;
    let nonce: u64 = 51791395714760704;

    let pow_hash = PowHash::new(Hash::from_slice(&pre), ts).finalize_with_nonce(nonce);
    println!("pow_hash={}", hex(&pow_hash.as_bytes()));

    let matrix = celenium_pow::matrix::Matrix::generate(Hash::from_slice(&pre));
    let flat = matrix.as_flat();
    println!("matrix_row0={:?}", &flat[0..16]);
    println!("matrix_row63={:?}", &flat[63 * 64..63 * 64 + 16]);

    let hv = matrix.heavy_hash(pow_hash);
    println!("heavy={}", hex(&hv.as_bytes()));

    let out = RafflesiaHash::hash(hv);
    println!("final={}", hex(&out.as_bytes()));
}
