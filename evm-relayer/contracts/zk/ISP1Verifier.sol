// SPDX-License-Identifier: MIT
pragma solidity ^0.9.0;

/// Verifier bukti ZK untuk deposit tanpa relayer.
///
/// `publicValuesHash` adalah keccak256 dari 108 byte nilai publik:
///   chainId(8) | amount(8) | l2_address(20) | l1_txid(32) | l1_block_hash(32) | confirmations(8)
/// Urutan ini sama dengan `zk_core::PublicValues::encode`, jadi satu sumber kebenaran.
interface ISP1Verifier {
    function verify(bytes32 vk, bytes32 publicValuesHash, bytes calldata proof)
        external
        view
        returns (bool);
}

/// Pengganti untuk tes Foundry dan untuk deploy awal sebelum VK SP1 asli tersedia.
/// Kedua fungsi sengaja `view`: verifier sungguhan tidak boleh punya efek samping.
contract MockSP1Verifier is ISP1Verifier {
    mapping(bytes32 => bytes32) public accepted; // hash publicValues -> proof hash yang sah

    function setAccept(bytes32 publicValuesHash, bytes32 proofHash) external {
        accepted[publicValuesHash] = proofHash;
    }

    function verify(bytes32, bytes32 publicValuesHash, bytes calldata proof) external view returns (bool) {
        bytes32 expected = accepted[publicValuesHash];
        return expected != bytes32(0) && expected == keccak256(proof);
    }
}
