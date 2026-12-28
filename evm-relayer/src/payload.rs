//! Codec payload jembatan Celenium <-> EVM L2.
//!
//! Pola mengikuti igra-kas-bridge: transaksi UTXO L1 membawa payload khusus
//! (di sini awalan `CELVM`) yang dipindai relayer lalu dieksekusi di L2.

pub const MAGIC: [u8; 5] = *b"CELVM";
pub const VERSION: u8 = 2;
pub const KIND_DEPOSIT: u8 = 1;
pub const KIND_EXIT_RECEIPT: u8 = 2;
pub const KIND_ANCHOR: u8 = 3;

pub const DEPOSIT_LEN: usize = 5 + 1 + 1 + 8 + 8 + 20;
pub const EXIT_MIN_LEN: usize = 55; // tanpa alamat (alamat L1 variabel)

/// Deposit: user mengirim UTXO L1 dengan payload ini; relayer meneruskan ke L2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deposit {
    pub l2_chain_id: u64,
    /// jumlah pradha yang dibungkus (nilai output-0 tx)
    pub amount: u64,
    /// alamat penerima di EVM L2
    pub l2_address: [u8; 20],
}

impl Deposit {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(DEPOSIT_LEN);
        v.extend_from_slice(&MAGIC);
        v.push(VERSION);
        v.push(KIND_DEPOSIT);
        v.extend_from_slice(&self.l2_chain_id.to_le_bytes());
        v.extend_from_slice(&self.amount.to_le_bytes());
        v.extend_from_slice(&self.l2_address);
        v
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() != DEPOSIT_LEN || b[..5] != MAGIC || b[5] != VERSION || b[6] != KIND_DEPOSIT {
            return None;
        }
        let take = |off: usize, n: usize| -> u64 {
            let mut buf = [0u8; 8];
            buf.copy_from_slice(&b[off..off + n]);
            u64::from_le_bytes(buf)
        };
        Some(Self { l2_chain_id: take(7, 8), amount: take(15, 8), l2_address: b[23..43].try_into().ok()? })
    }
}

/// Bukti keluar L2: relayer membayar UTXO L1 dengan payload ini sebagai struk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitReceipt {
    pub exit_id: u64,
    pub amount: u64,
    /// txid (bytes32) di L2 yang memicu keluar
    pub l2_txid: [u8; 32],
    /// alamat L1 penerima (versi + payload 32)
    pub l1_address: Vec<u8>,
}

impl ExitReceipt {
    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(EXIT_MIN_LEN + 33);
        v.extend_from_slice(&MAGIC);
        v.push(VERSION);
        v.push(KIND_EXIT_RECEIPT);
        v.extend_from_slice(&self.exit_id.to_le_bytes());
        v.extend_from_slice(&self.amount.to_le_bytes());
        v.extend_from_slice(&self.l2_txid);
        v.extend_from_slice(&self.l1_address);
        v
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < EXIT_MIN_LEN || b[..5] != MAGIC || b[5] != VERSION || b[6] != KIND_EXIT_RECEIPT {
            return None;
        }
        let take = |off: usize| -> u64 {
            let mut buf = [0u8; 8];
            buf.copy_from_slice(&b[off..off + 8]);
            u64::from_le_bytes(buf)
        };
        Some(Self { exit_id: take(7), amount: take(15), l2_txid: b[23..55].try_into().ok()?, l1_address: b[55..].to_vec() })
    }
}

/// Jangkar DA: state root + hash blok L2 dicatat ke L1 tiap N blok.
/// Tanpa ini L1 tidak punya bukti keadaan L2, jadi bukan jangkar keamanan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Anchor {
    pub l2_chain_id: u64,
    pub number: u64,
    pub block_hash: [u8; 32],
    pub state_root: [u8; 32],
}

impl Anchor {
    pub const LEN: usize = 5 + 1 + 1 + 8 + 8 + 32 + 32;

    pub fn encode(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(Self::LEN);
        v.extend_from_slice(&MAGIC);
        v.push(VERSION);
        v.push(KIND_ANCHOR);
        v.extend_from_slice(&self.l2_chain_id.to_le_bytes());
        v.extend_from_slice(&self.number.to_le_bytes());
        v.extend_from_slice(&self.block_hash);
        v.extend_from_slice(&self.state_root);
        v
    }

    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() != Self::LEN || b[..5] != MAGIC || b[5] != VERSION || b[6] != KIND_ANCHOR {
            return None;
        }
        let take = |off: usize| -> u64 {
            let mut buf = [0u8; 8];
            buf.copy_from_slice(&b[off..off + 8]);
            u64::from_le_bytes(buf)
        };
        Some(Self {
            l2_chain_id: take(7),
            number: take(15),
            block_hash: b[23..55].try_into().ok()?,
            state_root: b[55..87].try_into().ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deposit_roundtrip() {
        let d = Deposit { l2_chain_id: 1337, amount: 123456789, l2_address: [0xAB; 20] };
        let b = d.encode();
        assert_eq!(b.len(), DEPOSIT_LEN);
        assert_eq!(Deposit::decode(&b).unwrap(), d);
    }

    #[test]
    fn deposit_rejects_garbage() {
        assert!(Deposit::decode(&[]).is_none());
        assert!(Deposit::decode(&vec![0u8; DEPOSIT_LEN]).is_none()); // magic salah
        let mut b = Deposit { l2_chain_id: 1, amount: 1, l2_address: [1; 20] }.encode();
        b.truncate(40);
        assert!(Deposit::decode(&b).is_none()); // terpotong
        // kind salah -> bukan deposit
        let mut b2 = Deposit { l2_chain_id: 1, amount: 1, l2_address: [1; 20] }.encode();
        b2[6] = KIND_EXIT_RECEIPT;
        assert!(Deposit::decode(&b2).is_none());
    }

    #[test]
    fn exit_roundtrip() {
        let e = ExitReceipt { exit_id: 7, amount: 999, l2_txid: [0x11; 32], l1_address: [1, 5].to_vec() };
        let b = e.encode();
        assert_eq!(b.len(), EXIT_MIN_LEN + e.l1_address.len());
        assert_eq!(ExitReceipt::decode(&b).unwrap(), e);
    }

    #[test]
    fn exit_rejects_deposit_kind() {
        let mut b = ExitReceipt { exit_id: 1, amount: 1, l2_txid: [0; 32], l1_address: vec![0; 22] }.encode();
        b[6] = KIND_DEPOSIT;
        assert!(ExitReceipt::decode(&b).is_none());
    }

    #[test]
    fn anchor_roundtrip() {
        let a = Anchor { l2_chain_id: 13370, number: 42, block_hash: [0xAA; 32], state_root: [0xBB; 32] };
        let b = a.encode();
        assert_eq!(b.len(), Anchor::LEN);
        assert_eq!(Anchor::decode(&b).unwrap(), a);
        let mut bad = b.clone();
        bad[6] = KIND_DEPOSIT;
        assert!(Anchor::decode(&bad).is_none());
    }
}
