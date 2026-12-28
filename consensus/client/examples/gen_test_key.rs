//! Throwaway keypair for end-to-end send tests. Prints a mainnet PubKey address
//! plus its secret so the caller can sign a test transfer.
use celenium_addresses::{Address, Prefix, Version};
use secp256k1::{Keypair, Secp256k1, rand::rngs::OsRng};

fn main() {
    let secp = Secp256k1::new();
    let keypair = Keypair::new(&secp, &mut OsRng);
    let secret = keypair.secret_bytes();
    let (xonly, _parity) = keypair.x_only_public_key();
    let addr = Address::new(Prefix::Mainnet, Version::PubKey, &xonly.serialize());
    println!("ADDRESS={}", addr);
    println!("SECRET={}", hex(&secret));
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}
