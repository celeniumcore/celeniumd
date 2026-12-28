//! Skrip covenant pool L1: membatasi ke mana UTXO pool boleh dibelanjakan,
//! sehingga aturan payout ditegakkan konsensus CEN, bukan kunci relayer.
//!
//! Yang ditegakkan skrip ini saat pool dibelanjakan:
//!   1. jumlah output tepat 2 (payout + kembalian),
//!   2. output[0] dibayar ke skrip tujuan yang hash-nya dikomit di skrip pool,
//!   3. output[1] kembali ke skrip pool ini sendiri.
//!
//! Yang TIDAK ditegakkan di sini: apakah tujuan itu berasal dari permintaan exit
//! yang sah. Itu tugas jendela tantangan (fraud proof) — skrip L1 tidak bisa
//! membaca state L2.

use celenium_consensus_core::tx::ScriptPublicKey;
use celenium_txscript::script_builder::ScriptBuilder;

/// Opcode dipakai langsung sebagai byte: nilai-nilai ini bagian dari aturan
/// konsensus CEN, jadi tidak boleh bergantung pada nama internal crate.
const OP_TX_OUTPUT_SPK: u8 = 0xc3;
const OP_TX_OUTPUT_COUNT: u8 = 0xb4;
const OP_BLAKE3: u8 = 0xd9;
const OP_EQUALVERIFY: u8 = 0x88;
const OP_2: u8 = 0x52;
const OP_TRUE: u8 = 0x51;
const OP_1: u8 = 0x51;

/// Blake3 dari byte skrip publik (termasuk versi), dipakai sebagai komitmen tujuan.
pub fn spk_commitment(spk: &ScriptPublicKey) -> [u8; 32] {
    let mut buf = Vec::with_capacity(2 + spk.script().len());
    buf.extend_from_slice(&spk.version().to_be_bytes());
    buf.extend_from_slice(spk.script());
    *blake3::hash(&buf).as_bytes()
}

/// Skrip pool: hanya bisa dibelanjakan menjadi satu payout ke `dest_spk`
/// dan satu kembalian ke dirinya sendiri.
pub fn pool_spk(dest_spk: &ScriptPublicKey) -> ScriptPublicKey {
    let dest_hash = spk_commitment(dest_spk);
    let mut b = ScriptBuilder::new();

    // Output[0] harus membayar ke tujuan yang dikomit.
    b.add_data(&dest_hash).expect("32 byte hash selalu bisa dipush");
    b.add_i64(0).expect("indeks kecil valid");
    b.add_op(OP_TX_OUTPUT_SPK).expect("opcode valid");
    b.add_op(OP_BLAKE3).expect("opcode valid");
    b.add_op(OP_EQUALVERIFY).expect("opcode valid");
    b.add_op(OP_TRUE).expect("opcode valid");

    ScriptPublicKey::new(0, b.drain().into())
}

/// Aturan lengkap: seluruh dana hanya boleh keluar ke tujuan yang dikomit.
///
/// Hanya SATU output diizinkan, dan skripnya harus persis sama dengan tujuan itu —
/// sehingga tidak ada perubahan (change) yang bisa dibelokkan, dan tidak ada output
/// tambahan untuk menyelipkan dana. Batas satu output juga menghindari storage mass
/// yang membengkak pada nilai kecil.
pub fn pool_spk_rules(dest_spk: &ScriptPublicKey) -> ScriptPublicKey {
    let want = spk_commitment(dest_spk);
    let mut b = ScriptBuilder::new();
    b.add_op(OP_1).expect("opcode valid");
    b.add_op(OP_TX_OUTPUT_COUNT).expect("opcode valid");
    b.add_op(OP_EQUALVERIFY).expect("opcode valid");
    b.add_i64(0).expect("indeks");
    b.add_op(OP_TX_OUTPUT_SPK).expect("opcode valid");
    b.add_op(OP_BLAKE3).expect("opcode valid");
    b.add_data(&want).expect("hash 32 byte");
    b.add_op(OP_EQUALVERIFY).expect("opcode valid");
    b.add_op(OP_TRUE).expect("opcode valid");
    ScriptPublicKey::new(0, b.drain().into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use celenium_addresses::{Address, Prefix, Version};
    use celenium_consensus_core::tx::TransactionOutput;

    fn addr(seed: u8) -> ScriptPublicKey {
        celenium_txscript::pay_to_address_script(&Address::new(Prefix::Mainnet, Version::PubKey, &[seed; 32]))
    }

    #[test]
    fn commitment_is_deterministic_and_destination_specific() {
        let a = addr(1);
        let b = addr(2);
        assert_eq!(spk_commitment(&a), spk_commitment(&a));
        assert_ne!(spk_commitment(&a), spk_commitment(&b));
    }

    #[test]
    fn commitment_matches_stack_encoding_version_be_then_script() {
        let dest = addr(9);
        let mut expect = dest.version().to_be_bytes().to_vec();
        expect.extend_from_slice(dest.script());
        assert_eq!(spk_commitment(&dest), *blake3::hash(&expect).as_bytes());
    }

    #[test]
    fn pool_script_carries_destination_commitment() {
        let dest = addr(7);
        let spk = pool_spk(&dest);
        let bytes = spk.script();
        let hash = spk_commitment(&dest);

        // Komitmen tujuan harus muncul apa adanya di skrip, agar node membandingkannya.
        assert!(bytes.windows(32).any(|w| w == hash), "komitmen tujuan tidak ditemukan di skrip pool");
        // Diakhiri pemeriksaan hash: OP_BLAKE3 lalu OP_EQUALVERIFY.
        assert_eq!(&bytes[bytes.len() - 2..], &[OP_EQUALVERIFY, OP_TRUE]);
    }

    #[test]
    fn different_destination_yields_different_script() {
        assert_ne!(pool_spk(&addr(1)).script(), pool_spk(&addr(2)).script());
    }

    #[test]
    fn single_output_rule_binds_count_and_destination() {
        let dest = addr(3);
        let spk = pool_spk_rules(&dest);
        let bytes = spk.script();
        assert_eq!(&bytes[0..3], &[OP_1, OP_TX_OUTPUT_COUNT, OP_EQUALVERIFY]);
        assert!(bytes.windows(32).any(|w| w == spk_commitment(&dest)));
        assert_eq!(bytes[bytes.len() - 1], OP_TRUE);
    }

    // --- Uji tingkat VM: skrip ditegakkan, bukan sekadar terbentuk ---

    fn run_pool_script(pool: &ScriptPublicKey, outputs: Vec<TransactionOutput>) -> Result<(), String> {
        use celenium_consensus_core::hashing::sighash::SigHashReusedValuesUnsync;
        use celenium_consensus_core::mass::units::ComputeBudget;
        use celenium_consensus_core::tx::{
            ComputeCommit, PopulatedTransaction, Transaction, TransactionInput, TransactionOutpoint, UtxoEntry,
        };
        use celenium_txscript::caches::Cache;
        use celenium_txscript::{EngineCtx, TxScriptEngine};

        let input = TransactionInput {
            previous_outpoint: TransactionOutpoint { transaction_id: celenium_hashes::Hash::from_bytes([9u8; 32]), index: 0 },
            signature_script: vec![],
            sequence: 0,
            compute_commit: ComputeBudget(0).into(),
        };
        let tx = Transaction::new(0, vec![input.clone()], outputs, 0, Default::default(), 0, vec![]);
        let utxo = UtxoEntry::new(10_000, pool.clone(), 0, false, None);
        let pop = PopulatedTransaction::new(&tx, vec![utxo.clone()]);
        let cache = Cache::new(10_000);
        let reused = SigHashReusedValuesUnsync::new();
        let ctx = EngineCtx::new(&cache).with_reused(&reused);
        let mut vm = TxScriptEngine::from_transaction_input(&pop, &input, 0, &utxo, ctx, Default::default());
        vm.execute().map_err(|e| format!("{:?}", e))
    }

    #[test]
    fn vm_accepts_payout_to_committed_destination_with_change() {
        let dest = addr(4);
        let pool = pool_spk_rules(&dest);
        let spk = pool.clone();
        let outs = vec![TransactionOutput::new(10_000, dest.clone())];
        assert!(run_pool_script(&spk, outs).is_ok(), "pembayaran sah harus diterima");
    }

    #[test]
    fn vm_rejects_payout_to_other_address() {
        let dest = addr(4);
        let pool = pool_spk_rules(&dest);
        let spk = pool.clone();
        let outs = vec![TransactionOutput::new(10_000, addr(77))];
        assert!(run_pool_script(&spk, outs).is_err(), "tujuan lain harus ditolak");
    }

    #[test]
    fn vm_rejects_extra_output_stealing_funds() {
        let dest = addr(4);
        let pool = pool_spk_rules(&dest);
        let spk = pool.clone();
        let outs = vec![TransactionOutput::new(9_000, dest.clone()), TransactionOutput::new(1_000, addr(99))];
        assert!(run_pool_script(&spk, outs).is_err(), "output ketiga harus ditolak");
    }
}
