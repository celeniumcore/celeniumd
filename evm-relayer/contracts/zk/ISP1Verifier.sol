// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/// Interface resmi SP1 v6.1.0 (lihat sp1-verifier/src/ISP1Verifier.sol).
/// `publicValues` adalah 108 byte nilai publik yang sama dengan
/// `zk_core::PublicValues::encode`; verifier memeriksa proof terhadap byte itu
/// (bukan ke hash buatan kontrak), sehingga tidak ada celah encoding.
interface ISP1Verifier {
    function verifyProof(
        bytes32 programVKey,
        bytes calldata publicValues,
        bytes calldata proofBytes
    ) external view;
}

interface ISP1VerifierWithHash is ISP1Verifier {
    function VERIFIER_HASH() external pure returns (bytes32);
}

/// Pengganti untuk tes unit yang tidak menjalankan Groth16. Kontrak ini
/// meniru kontrak resmi: revert bila pasangan publicValues/proof tidak terdaftar.
contract MockSP1Verifier is ISP1Verifier {
    mapping(bytes32 => bytes32) public accepted; // keccak(publicValues) -> keccak(proof)

    function setAccept(bytes32 publicValuesHash, bytes32 proofHash) external {
        accepted[publicValuesHash] = proofHash;
    }

    function verifyProof(bytes32, bytes calldata publicValues, bytes calldata proofBytes)
        external
        view
    {
        bytes32 expected = accepted[keccak256(publicValues)];
        require(expected != bytes32(0) && expected == keccak256(proofBytes), "mock proof");
    }
}
